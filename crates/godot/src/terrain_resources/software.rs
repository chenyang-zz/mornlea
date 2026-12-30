pub(super) mod backdrop;
mod far;
mod pool;
mod raster;
mod resize;
mod viewport;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use godot::classes::{RenderingServer, Viewport};
use godot::prelude::*;

use crate::features::environment::sky::SkyAtmosphere;
use crate::quad_decode::{ExpandedVertex, Face};
use crate::terrain_lod::FarTileKey;
use crate::terrain_lod::decode::FarQuad;
use backdrop::Backdrop;
use far::FarTileBuffer;
pub(super) use raster::SurfaceKind;
use raster::{Camera, Quad, QuantizedAtmosphere, Surface};
use resize::{ResizeGuard, viewport_dimensions};
use viewport::SoftwareViewportScale;

#[cfg(test)]
use resize::ResizePlan;
#[cfg(test)]
use viewport::bounded_software_size;

#[derive(Default)]
struct SurfaceQuads {
    quads: Vec<Quad>,
    min: [f32; 3],
    max: [f32; 3],
}

impl SurfaceQuads {
    fn new() -> Self {
        Self {
            quads: Vec::new(),
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    fn extend(&mut self, vertices: &[ExpandedVertex], faces: &[Face], kind: SurfaceKind) {
        let double_sided = kind == SurfaceKind::Water;
        let is_cutout = kind == SurfaceKind::Cutout;
        for (idx, chunk) in vertices.as_chunks::<4>().0.iter().enumerate() {
            let face = faces.get(idx).copied();
            let quad = Quad::from_vertices(chunk, face, double_sided);
            if is_cutout && face.is_some_and(Face::plant) && self.quads.last() == Some(&quad) {
                continue;
            }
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

struct SectionQuads {
    opaque: SurfaceQuads,
    cutout: SurfaceQuads,
    water: SurfaceQuads,
}

impl Default for SectionQuads {
    fn default() -> Self {
        Self {
            opaque: SurfaceQuads::new(),
            cutout: SurfaceQuads::new(),
            water: SurfaceQuads::new(),
        }
    }
}

struct PlacedSection {
    origin: [f32; 3],
    quads: SectionQuads,
}

#[derive(Default)]
pub(super) struct Scene {
    staged: BTreeMap<Rid, SectionQuads>,
    placed: BTreeMap<Rid, PlacedSection>,
    far_tiles: BTreeMap<FarTileKey, FarTileBuffer>,
    rendered: Option<Camera>,
}

impl Scene {
    pub(super) fn stage(
        &mut self,
        mesh: Rid,
        vertices: &[ExpandedVertex],
        faces: &[Face],
        kind: SurfaceKind,
    ) -> bool {
        if !vertices.len().is_multiple_of(4) {
            return false;
        }
        let section = self.staged.entry(mesh).or_default();
        let dest = match kind {
            SurfaceKind::Opaque => &mut section.opaque,
            SurfaceKind::Cutout => &mut section.cutout,
            SurfaceKind::Water => &mut section.water,
        };
        dest.extend(vertices, faces, kind);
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

    pub(super) fn upsert_far(&mut self, key: FarTileKey, origin: [f32; 3], quads: &[FarQuad]) {
        let buffer = FarTileBuffer::from_quads(origin, quads);
        if buffer.quads.is_empty() {
            if self.far_tiles.remove(&key).is_some() {
                self.rendered = None;
            }
            return;
        }
        self.far_tiles.insert(key, buffer);
        self.rendered = None;
    }

    pub(super) fn remove_far(&mut self, key: FarTileKey) {
        if self.far_tiles.remove(&key).is_some() {
            self.rendered = None;
        }
    }

    pub(super) fn clear_far(&mut self) {
        if !self.far_tiles.is_empty() {
            self.far_tiles.clear();
            self.rendered = None;
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.rendered = None;
    }

    fn has_geometry(&self) -> bool {
        !self.placed.is_empty() || !self.far_tiles.is_empty()
    }

    fn draw(
        &mut self,
        camera: Option<Camera>,
        update: impl FnOnce(&Camera, &[Surface<'_>], &[&FarTileBuffer]) -> bool,
    ) -> bool {
        let Some(camera) = camera.filter(|_| self.has_geometry()) else {
            self.rendered = None;
            return false;
        };
        if self.rendered.as_ref() == Some(&camera) {
            return true;
        }
        let surfaces = self.surfaces();
        let far_tiles: Vec<&FarTileBuffer> = self.far_tiles.values().collect();
        let drawn = (!surfaces.is_empty() || !far_tiles.is_empty())
            && update(&camera, &surfaces, &far_tiles);
        self.rendered = drawn.then_some(camera);
        drawn
    }

    fn surfaces(&self) -> Vec<Surface<'_>> {
        let mut surfaces = Vec::with_capacity(self.placed.len() * 3);
        for section in self.placed.values() {
            for (group, kind) in [
                (&section.quads.opaque, SurfaceKind::Opaque),
                (&section.quads.cutout, SurfaceKind::Cutout),
                (&section.quads.water, SurfaceKind::Water),
            ] {
                if !group.quads.is_empty() {
                    surfaces.push(Surface {
                        origin: section.origin,
                        bounds: Some((group.min, group.max)),
                        quads: &group.quads,
                        kind,
                    });
                }
            }
        }
        surfaces
    }
}

pub(super) struct TerrainPass {
    pub(super) scene: Rc<RefCell<Scene>>,
    atmosphere: Rc<RefCell<QuantizedAtmosphere>>,
    viewport_scale: Rc<RefCell<Option<SoftwareViewportScale>>>,
    callback: Callable,
}

impl TerrainPass {
    pub(super) fn new(
        viewport: Gd<Viewport>,
        parent: &Gd<Node>,
        atlas: Rc<RefCell<(u64, PackedByteArray)>>,
    ) -> Result<Self, &'static str> {
        let (scale, initial_size) = SoftwareViewportScale::new(viewport.clone())?;
        let viewport_scale = Rc::new(RefCell::new(Some(scale)));
        let backdrop = match Backdrop::new(parent) {
            Ok(backdrop) => backdrop,
            Err(err) => {
                viewport_scale.borrow_mut().take();
                return Err(err);
            }
        };

        let scene = Rc::new(RefCell::new(Scene::default()));
        let default_atmo = QuantizedAtmosphere::default();
        backdrop::set_active_fog(default_atmo);
        let atmosphere = Rc::new(RefCell::new(default_atmo));
        let contents = Rc::clone(&scene);
        let atmo_cell = Rc::clone(&atmosphere);
        let scale_cell = Rc::clone(&viewport_scale);
        let (init_gen, init_atlas) = {
            let guard = atlas.borrow();
            (guard.0, Arc::new(guard.1.as_slice().to_vec()))
        };
        let mut last_gen = init_gen;
        let mut resize = ResizeGuard::default();
        resize.mark_allocated(initial_size);
        let mut target = Target {
            color_bytes: PackedByteArray::new(),
            depth_bytes: PackedByteArray::new(),
            water_bytes: PackedByteArray::new(),
            atlas_bytes: init_atlas,
            scratch: raster::Scratch::default(),
            backdrop,
        };
        let callback = Callable::from_fn("draw_software_terrain", move |_| {
            let outcome = crate::abi::boundary::guard_native(godot::init::is_main_thread(), || {
                if let Some(scale) = scale_cell.borrow_mut().as_mut()
                    && let Some(requested) = scale.requested_bounded_size()
                {
                    let plan = resize.plan(requested, Instant::now());
                    if plan.reallocate {
                        scale.apply_target_size(plan.size);
                        resize.mark_allocated(plan.size);
                    }
                }
                let (atlas_gen, maybe_atlas) = {
                    let guard = atlas.borrow();
                    if guard.0 != last_gen {
                        (guard.0, Some(Arc::new(guard.1.as_slice().to_vec())))
                    } else {
                        (guard.0, None)
                    }
                };
                let mut scene = contents.borrow_mut();
                if let Some(new_atlas) = maybe_atlas {
                    last_gen = atlas_gen;
                    target.atlas_bytes = new_atlas;
                    scene.invalidate();
                }
                let atmo = *atmo_cell.borrow();
                let drawn = scene.draw(camera(&viewport, atmo), |view, surfaces, far_tiles| {
                    let updated = target.update(view, surfaces, far_tiles);
                    if !updated {
                        godot_error!("could not update the software terrain buffers");
                    }
                    updated
                });
                target.backdrop.set_visible(drawn);
                Ok(())
            });
            if let Err(status) = outcome {
                godot_error!("software terrain draw pass failed: status={status:?}");
            }
        });
        if RenderingServer::singleton().connect("frame_pre_draw", &callback)
            != godot::global::Error::OK
        {
            viewport_scale.borrow_mut().take();
            return Err("could not connect the software terrain draw pass");
        }
        Ok(Self {
            scene,
            atmosphere,
            viewport_scale,
            callback,
        })
    }

    pub(super) fn set_daylight(&self, level: f32) {
        self.atmosphere.borrow_mut().set_daylight(level);
    }

    pub(super) fn set_atmosphere(&self, sky: SkyAtmosphere) {
        let next = QuantizedAtmosphere::from_raw(
            sky.daylight,
            sky.sky_light_floor,
            sky.sky_color,
            sky.fog_color,
            sky.fog_density,
            sky.fog_type == domain::FogType::Enclosed,
        );
        *self.atmosphere.borrow_mut() = next;
        backdrop::set_active_fog(next);
    }

    pub(super) fn set_sky_light_floor(&self, level: f32) {
        self.atmosphere.borrow_mut().set_sky_light_floor(level);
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
        self.viewport_scale.borrow_mut().take();
    }
}

pub(super) fn sanitize_daylight(level: f32) -> f32 {
    if level.is_finite() {
        level.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn camera(viewport: &Gd<Viewport>, atmosphere: QuantizedAtmosphere) -> Option<Camera> {
    if !viewport.is_instance_valid() {
        return None;
    }
    let camera = viewport.get_camera_3d()?;
    let size = viewport.get_visible_rect().size;
    let (width, height) = viewport_dimensions(size.x, size.y)?;
    let xform = camera.get_camera_transform();
    let eye = xform.origin.to_array();
    let view = xform.affine_inverse();
    let projection = camera.get_camera_projection();
    Some(Camera {
        width,
        height,
        eye,
        view: std::array::from_fn(|i| {
            let [x, y, z] = view.basis.rows[i].to_array();
            [x, y, z, view.origin.to_array()[i]]
        }),
        projection: std::array::from_fn(|i| {
            std::array::from_fn(|j| projection.cols[j].to_array()[i])
        }),
        atmosphere,
    })
}

struct Target {
    color_bytes: PackedByteArray,
    depth_bytes: PackedByteArray,
    water_bytes: PackedByteArray,
    atlas_bytes: Arc<Vec<u8>>,
    scratch: raster::Scratch,
    backdrop: Backdrop,
}

impl Target {
    fn update(
        &mut self,
        camera: &Camera,
        surfaces: &[Surface<'_>],
        far_tiles: &[&FarTileBuffer],
    ) -> bool {
        let (width, height) = (camera.width, camera.height);
        let Some(pixels) = width.checked_mul(height) else {
            return false;
        };
        let Some(rgba_len) = pixels.checked_mul(4) else {
            return false;
        };
        if rgba_len > i32::MAX as usize {
            return false;
        }
        self.color_bytes.resize(rgba_len);
        self.depth_bytes.resize(rgba_len);
        self.water_bytes.resize(rgba_len);
        let has_water = raster::render_scene(
            camera,
            surfaces,
            far_tiles,
            Arc::clone(&self.atlas_bytes),
            self.color_bytes.as_mut_slice(),
            self.depth_bytes.as_mut_slice(),
            self.water_bytes.as_mut_slice(),
            &mut self.scratch,
        );
        self.backdrop.update(
            width,
            height,
            &self.color_bytes,
            &self.depth_bytes,
            has_water.then_some(&self.water_bytes),
        )
    }
}

#[cfg(test)]
mod tests;
