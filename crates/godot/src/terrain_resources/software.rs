mod far;
mod raster;
mod resize;
mod viewport;

pub(crate) use far::{SoftwareFarQuad, SoftwareFarTile};
pub(super) use resize::sanitize_daylight;

use super::{FarTileId, TerrainAtmosphere};
use crate::bridge::ATLAS_LAYER_BYTES;
use crate::quad_decode::{CULL_FACE_NONE, ExpandedVertex};
use far::{FarSurface, PlacedFarTile};
use godot::classes::rendering_server::ShadowCastingSetting;
use godot::classes::{
    Image, ImageTexture, QuadMesh, RenderingServer, Shader, ShaderMaterial, Viewport, image::Format,
};
use godot::prelude::*;
use raster::{Camera, Quad, Surface};
use resize::{ResizeGuard, quantize_atmosphere};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use viewport::{SoftwareViewportScale, camera_from_viewport};

#[cfg(test)]
use resize::{ResizePlan, viewport_dimensions};
#[cfg(test)]
use viewport::bounded_software_size;

const FAR_TILE_BLOCKS: f32 = 64.0;
const MIN_HORIZON_FOG_START: f32 = 112.0;
const MIN_HORIZON_FOG_END: f32 = 184.0;
const SHADER_WARMUP_FRAMES: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DrawStatus {
    Visible,
    Empty,
    Failed,
}

struct SurfaceQuads {
    quads: Vec<Quad>,
    min: [f32; 3],
    max: [f32; 3],
}

impl Default for SurfaceQuads {
    fn default() -> Self {
        Self {
            quads: Vec::new(),
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }
}

impl SurfaceQuads {
    fn extend(&mut self, vertices: &[ExpandedVertex], cull_faces: &[u8]) {
        for (index, chunk) in vertices.as_chunks::<4>().0.iter().enumerate() {
            let cull_face = cull_faces.get(index).copied().unwrap_or(CULL_FACE_NONE);
            let quad = Quad::from_vertices(chunk, cull_face);
            for corner in &quad.corners {
                for axis in 0..3 {
                    self.min[axis] = self.min[axis].min(corner.position[axis]);
                    self.max[axis] = self.max[axis].max(corner.position[axis]);
                }
            }
            self.quads.push(quad);
        }
    }
}

#[derive(Default)]
struct SectionQuads {
    opaque: SurfaceQuads,
    cutout: SurfaceQuads,
}

struct PlacedSection {
    origin: [f32; 3],
    quads: SectionQuads,
}

#[derive(Default)]
pub(super) struct Scene {
    staged: BTreeMap<Rid, SectionQuads>,
    placed: BTreeMap<Rid, PlacedSection>,
    far_tiles: BTreeMap<FarTileId, PlacedFarTile>,
    rendered: Option<(Camera, bool)>,
}

impl Scene {
    pub(super) fn stage(
        &mut self,
        mesh: Rid,
        vertices: &[ExpandedVertex],
        cull_faces: &[u8],
        cutout: bool,
    ) -> bool {
        if !vertices.len().is_multiple_of(4) {
            return false;
        }
        let section = self.staged.entry(mesh).or_default();
        let dest = if cutout {
            &mut section.cutout
        } else {
            &mut section.opaque
        };
        dest.extend(vertices, cull_faces);
        true
    }

    pub(super) fn place(&mut self, mesh: Rid, origin: [f32; 3]) {
        if let Some(quads) = self.staged.remove(&mesh) {
            self.placed.insert(mesh, PlacedSection { origin, quads });
            self.rendered = None;
        }
    }

    pub(super) fn remove(&mut self, rid: Rid) {
        self.staged.remove(&rid);
        if self.placed.remove(&rid).is_some() {
            self.rendered = None;
        }
    }

    pub(super) fn upsert_far_tile(&mut self, key: FarTileId, tile: SoftwareFarTile) {
        match PlacedFarTile::from_tile(tile) {
            Some(placed) => {
                self.far_tiles.insert(key, placed);
                self.rendered = None;
            }
            None => {
                if self.far_tiles.remove(&key).is_some() {
                    self.rendered = None;
                }
            }
        }
    }

    pub(super) fn remove_far_tile(&mut self, key: FarTileId) {
        if self.far_tiles.remove(&key).is_some() {
            self.rendered = None;
        }
    }

    pub(super) fn clear_far_tiles(&mut self) {
        if !self.far_tiles.is_empty() {
            self.far_tiles.clear();
            self.rendered = None;
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.rendered = None;
    }

    fn horizon_fog_range(&self, fog_density: f32) -> (f32, f32) {
        if fog_density <= 0.0 || self.far_tiles.is_empty() {
            return (0.0, 0.0);
        }
        let (mut min_x, mut max_x) = (i32::MAX, i32::MIN);
        let (mut min_z, mut max_z) = (i32::MAX, i32::MIN);
        for key in self.far_tiles.keys() {
            min_x = min_x.min(key.x);
            max_x = max_x.max(key.x);
            min_z = min_z.min(key.z);
            max_z = max_z.max(key.z);
        }
        let span_tiles = (max_x - min_x).max(max_z - min_z).max(0);
        let half_span = (span_tiles / 2) as f32;
        let horizon = half_span * FAR_TILE_BLOCKS;
        (
            (horizon * 0.85).max(MIN_HORIZON_FOG_START),
            (horizon * 1.40).max(MIN_HORIZON_FOG_END),
        )
    }

    fn draw(
        &mut self,
        camera: Option<Camera>,
        update: impl FnOnce(&Camera, &[Surface<'_>], &[FarSurface<'_>]) -> DrawStatus,
    ) -> bool {
        let has_geometry = !self.placed.is_empty() || !self.far_tiles.is_empty();
        let Some(camera) = camera.filter(|_| has_geometry) else {
            self.rendered = None;
            return false;
        };
        if let Some((cached, visible)) = self.rendered.as_ref()
            && cached == &camera
        {
            return *visible;
        }
        let surfaces = self.surfaces();
        let far_surfaces = self.far_surfaces();
        if surfaces.is_empty() && far_surfaces.is_empty() {
            self.rendered = None;
            return false;
        }
        match update(&camera, &surfaces, &far_surfaces) {
            DrawStatus::Visible => {
                self.rendered = Some((camera, true));
                true
            }
            DrawStatus::Empty => {
                self.rendered = Some((camera, false));
                false
            }
            DrawStatus::Failed => {
                self.rendered = None;
                false
            }
        }
    }

    fn surfaces(&self) -> Vec<Surface<'_>> {
        let mut surfaces = Vec::with_capacity(self.placed.len() * 2);
        for section in self.placed.values() {
            for (group, cutout) in [
                (&section.quads.opaque, false),
                (&section.quads.cutout, true),
            ] {
                if !group.quads.is_empty() {
                    surfaces.push(Surface {
                        origin: section.origin,
                        bounds: Some((group.min, group.max)),
                        quads: &group.quads,
                        cutout,
                    });
                }
            }
        }
        surfaces
    }

    fn far_surfaces(&self) -> Vec<FarSurface<'_>> {
        self.far_tiles
            .values()
            .map(PlacedFarTile::as_surface)
            .collect()
    }
}

pub(super) struct TerrainPass {
    pub(super) scene: Rc<RefCell<Scene>>,
    atmosphere: Rc<Cell<TerrainAtmosphere>>,
    viewport_scale: Rc<RefCell<Option<SoftwareViewportScale>>>,
    callback: Callable,
    instance: Rid,
    _mesh: Gd<QuadMesh>,
}

impl TerrainPass {
    pub(super) fn new(
        viewport: Gd<Viewport>,
        scenario: Rid,
        atlas: Rc<RefCell<(u64, PackedByteArray)>>,
    ) -> Result<Self, &'static str> {
        let (scale, initial_size) = SoftwareViewportScale::new(viewport)?;
        let viewport_scale = Rc::new(RefCell::new(Some(scale)));

        let mut shader = Shader::new_gd();
        shader.set_code(include_str!("software/composite.gdshader"));
        let mut material = ShaderMaterial::new_gd();
        material.set_shader(&shader);
        let mut mesh = QuadMesh::new_gd();
        mesh.set_size(Vector2::splat(2.0));
        mesh.set_material(&material);

        let mut server = RenderingServer::singleton();
        let instance = server.instance_create();
        if instance.is_invalid() {
            viewport_scale.borrow_mut().take();
            return Err("could not allocate the software terrain instance");
        }
        server.instance_set_base(instance, mesh.get_rid());
        server.instance_set_ignore_culling(instance, true);
        server.instance_geometry_set_cast_shadows_setting(instance, ShadowCastingSetting::OFF);
        server.instance_set_visible(instance, false);
        server.instance_set_scenario(instance, scenario);

        let scene = Rc::new(RefCell::new(Scene::default()));
        let atmosphere = Rc::new(Cell::new(TerrainAtmosphere::default()));
        let contents = Rc::clone(&scene);
        let atmosphere_cell = Rc::clone(&atmosphere);
        let scale_cell = Rc::clone(&viewport_scale);
        let initial_atlas = atlas.borrow();
        let mut last_gen = initial_atlas.0;
        let mut atlas_layers = raster::atlas_layers_arc(initial_atlas.1.as_slice());
        drop(initial_atlas);
        let mut target = Target {
            bytes: PackedByteArray::new(),
            scratch: raster::Scratch::default(),
            texture: ImageTexture::new_gd(),
            material,
            resize: ResizeGuard::default(),
            last_rect: None,
        };
        let mut warmup_frames = if target.preallocate(initial_size) {
            SHADER_WARMUP_FRAMES
        } else {
            0
        };
        let callback = Callable::from_fn("draw_software_terrain", move |_| {
            let mut scale_guard = scale_cell.borrow_mut();
            let Some(scale) = scale_guard.as_mut() else {
                return;
            };
            let atlas_guard = atlas.borrow();
            let mut scene = contents.borrow_mut();
            if atlas_guard.0 != last_gen {
                last_gen = atlas_guard.0;
                atlas_layers = raster::atlas_layers_arc(atlas_guard.1.as_slice());
                scene.invalidate();
            }
            drop(atlas_guard);
            let quantized = quantize_atmosphere(atmosphere_cell.get());
            let (fog_start, fog_end) = scene.horizon_fog_range(quantized.fog_density);
            if let Some(requested) = scale.requested_bounded_size() {
                let resize_plan = target.resize.plan(requested, Instant::now());
                if resize_plan.reallocate {
                    scale.apply_target_size(resize_plan.size);
                    target.resize.mark_allocated(resize_plan.size);
                }
            }
            let active = scale.active_camera_and_size();
            let cam = active.as_ref().and_then(|(camera, size)| {
                camera_from_viewport(camera, *size, quantized, fog_start, fog_end)
            });
            let drawn = scene.draw(cam, |view, surfaces, far_surfaces| {
                let status = target.update(view, surfaces, far_surfaces, &atlas_layers);
                if status == DrawStatus::Failed {
                    godot_error!("could not update the software terrain texture");
                }
                status
            });
            let visible = if drawn {
                warmup_frames = 0;
                true
            } else if warmup_frames > 0 && active.is_some() {
                warmup_frames -= 1;
                true
            } else {
                false
            };
            RenderingServer::singleton().instance_set_visible(instance, visible);
        });
        if server.connect("frame_pre_draw", &callback) != godot::global::Error::OK {
            server.free_rid(instance);
            viewport_scale.borrow_mut().take();
            return Err("could not connect the software terrain draw pass");
        }
        Ok(Self {
            scene,
            atmosphere,
            viewport_scale,
            callback,
            instance,
            _mesh: mesh,
        })
    }

    pub(super) fn set_daylight(&self, level: f32) {
        let mut next = self.atmosphere.get();
        next.daylight = sanitize_daylight(level);
        self.atmosphere.set(next);
    }

    pub(super) fn set_atmosphere(&self, next: TerrainAtmosphere) {
        self.atmosphere.set(next.sanitized());
    }
}

impl Drop for TerrainPass {
    fn drop(&mut self) {
        if !godot::init::is_main_thread() {
            godot_error!("[mornlea-terrain] refusing off-main-thread software pass teardown");
            return;
        }
        let mut server = RenderingServer::singleton();
        if server.is_connected("frame_pre_draw", &self.callback) {
            server.disconnect("frame_pre_draw", &self.callback);
        }
        server.free_rid(self.instance);
        self.viewport_scale.borrow_mut().take();
    }
}

struct Target {
    bytes: PackedByteArray,
    scratch: raster::Scratch,
    texture: Gd<ImageTexture>,
    material: Gd<ShaderMaterial>,
    resize: ResizeGuard,
    last_rect: Option<[f32; 4]>,
}

impl Target {
    fn ensure_byte_buffer(&mut self, width: usize, height: usize) -> bool {
        let Some(byte_len) = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(size_of::<[f32; 4]>()))
        else {
            return false;
        };
        if byte_len > i32::MAX as usize {
            return false;
        }
        self.bytes.resize(byte_len);
        true
    }

    fn preallocate(&mut self, size: (usize, usize)) -> bool {
        let (width, height) = size;
        if !self.ensure_byte_buffer(width, height) {
            return false;
        }
        self.bytes.as_mut_slice().fill(0);
        let Some(image) = Image::create_from_data(
            width as i32,
            height as i32,
            false,
            Format::RGBAF,
            &self.bytes,
        ) else {
            return false;
        };
        self.texture.set_image(&image);
        self.material
            .set_shader_parameter("terrain", &self.texture.to_variant());
        self.resize.mark_allocated(size);
        true
    }

    fn update(
        &mut self,
        camera: &Camera,
        surfaces: &[Surface<'_>],
        far_surfaces: &[FarSurface<'_>],
        atlas_layers: &Arc<[[u8; ATLAS_LAYER_BYTES]]>,
    ) -> DrawStatus {
        let (width, height) = (camera.width, camera.height);
        if !self.ensure_byte_buffer(width, height) {
            return DrawStatus::Failed;
        }
        let Some(ndc_rect) = raster::render_to_bytes_with_scratch(
            camera,
            surfaces,
            far_surfaces,
            atlas_layers,
            self.bytes.as_mut_slice(),
            &mut self.scratch,
        ) else {
            return DrawStatus::Empty;
        };
        let Some(image) = Image::create_from_data(
            width as i32,
            height as i32,
            false,
            Format::RGBAF,
            &self.bytes,
        ) else {
            return DrawStatus::Failed;
        };
        if self.texture.get_width() == width as i32 && self.texture.get_height() == height as i32 {
            self.texture.update(&image);
        } else {
            self.texture.set_image(&image);
            self.material
                .set_shader_parameter("terrain", &self.texture.to_variant());
        }
        self.resize.mark_allocated((width, height));
        if self.last_rect != Some(ndc_rect) {
            self.material.set_shader_parameter(
                "terrain_rect",
                &Vector4::new(ndc_rect[0], ndc_rect[1], ndc_rect[2], ndc_rect[3]).to_variant(),
            );
            self.last_rect = Some(ndc_rect);
        }
        DrawStatus::Visible
    }
}

#[cfg(test)]
mod tests;
