mod raster;

use crate::quad_decode::ExpandedVertex;
use godot::classes::rendering_server::ShadowCastingSetting;
use godot::classes::{
    Image, ImageTexture, QuadMesh, RenderingServer, Shader, ShaderMaterial, Viewport, image::Format,
};
use godot::prelude::*;
use raster::{Camera, Quad, Surface};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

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
    fn extend(&mut self, vertices: &[ExpandedVertex]) {
        for chunk in vertices.as_chunks::<4>().0 {
            let quad = Quad::from_vertices(chunk);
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
    rendered: Option<Camera>,
}

impl Scene {
    pub(super) fn stage(&mut self, mesh: Rid, vertices: &[ExpandedVertex], cutout: bool) -> bool {
        if !vertices.len().is_multiple_of(4) {
            return false;
        }
        let section = self.staged.entry(mesh).or_default();
        let dest = if cutout {
            &mut section.cutout
        } else {
            &mut section.opaque
        };
        dest.extend(vertices);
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

    pub(super) fn invalidate(&mut self) {
        self.rendered = None;
    }

    fn draw(
        &mut self,
        camera: Option<Camera>,
        update: impl FnOnce(&Camera, &[Surface<'_>]) -> bool,
    ) -> bool {
        let Some(camera) = camera.filter(|_| !self.placed.is_empty()) else {
            self.rendered = None;
            return false;
        };
        if self.rendered.as_ref() == Some(&camera) {
            return true;
        }
        let surfaces = self.surfaces();
        let drawn = !surfaces.is_empty() && update(&camera, &surfaces);
        self.rendered = drawn.then_some(camera);
        drawn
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
}

pub(super) struct TerrainPass {
    pub(super) scene: Rc<RefCell<Scene>>,
    daylight: Rc<Cell<f32>>,
    sky_light_floor: Rc<Cell<f32>>,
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
            return Err("could not allocate the software terrain instance");
        }
        server.instance_set_base(instance, mesh.get_rid());
        server.instance_set_ignore_culling(instance, true);
        server.instance_geometry_set_cast_shadows_setting(instance, ShadowCastingSetting::OFF);
        server.instance_set_visible(instance, false);
        server.instance_set_scenario(instance, scenario);

        let scene = Rc::new(RefCell::new(Scene::default()));
        let daylight = Rc::new(Cell::new(1.0));
        let sky_light_floor = Rc::new(Cell::new(0.0));
        let contents = Rc::clone(&scene);
        let daylight_cell = Rc::clone(&daylight);
        let sky_light_floor_cell = Rc::clone(&sky_light_floor);
        let mut last_gen = atlas.borrow().0;
        let mut target = Target {
            bytes: PackedByteArray::new(),
            scratch: raster::Scratch::default(),
            texture: ImageTexture::new_gd(),
            material,
        };
        let callback = Callable::from_fn("draw_software_terrain", move |_| {
            let atlas_guard = atlas.borrow();
            let mut scene = contents.borrow_mut();
            if atlas_guard.0 != last_gen {
                last_gen = atlas_guard.0;
                scene.invalidate();
            }
            let drawn = scene.draw(
                camera(&viewport, daylight_cell.get(), sky_light_floor_cell.get()),
                |view, surfaces| {
                    let updated = target.update(view, surfaces, atlas_guard.1.as_slice());
                    if !updated {
                        godot_error!("could not update the software terrain texture");
                    }
                    updated
                },
            );
            RenderingServer::singleton().instance_set_visible(instance, drawn);
        });
        if server.connect("frame_pre_draw", &callback) != godot::global::Error::OK {
            server.free_rid(instance);
            return Err("could not connect the software terrain draw pass");
        }
        Ok(Self {
            scene,
            daylight,
            sky_light_floor,
            callback,
            instance,
            _mesh: mesh,
        })
    }

    pub(super) fn set_daylight(&self, level: f32) {
        self.daylight.set(sanitize_daylight(level));
    }

    pub(super) fn set_sky_light_floor(&self, level: f32) {
        self.sky_light_floor.set(sanitize_daylight(level));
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
    }
}

fn viewport_dimensions(width: f32, height: f32) -> Option<(usize, usize)> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    Some((width as usize, height as usize))
}

pub(super) fn sanitize_daylight(level: f32) -> f32 {
    if level.is_finite() {
        level.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn camera(viewport: &Gd<Viewport>, daylight: f32, sky_light_floor: f32) -> Option<Camera> {
    if !viewport.is_instance_valid() || !daylight.is_finite() {
        return None;
    }
    let camera = viewport.get_camera_3d()?;
    let size = viewport.get_visible_rect().size;
    let (width, height) = viewport_dimensions(size.x, size.y)?;
    let view = camera.get_camera_transform().affine_inverse();
    let projection = camera.get_camera_projection();
    Some(Camera {
        width,
        height,
        view: std::array::from_fn(|i| {
            let [x, y, z] = view.basis.rows[i].to_array();
            [x, y, z, view.origin.to_array()[i]]
        }),
        projection: std::array::from_fn(|i| {
            std::array::from_fn(|j| projection.cols[j].to_array()[i])
        }),
        daylight,
        sky_light_floor: sanitize_daylight(sky_light_floor),
    })
}

struct Target {
    bytes: PackedByteArray,
    scratch: raster::Scratch,
    texture: Gd<ImageTexture>,
    material: Gd<ShaderMaterial>,
}

impl Target {
    fn update(&mut self, camera: &Camera, surfaces: &[Surface<'_>], atlas: &[u8]) -> bool {
        let (width, height) = (camera.width, camera.height);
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
        raster::render_to_bytes_with_scratch(
            camera,
            surfaces,
            atlas,
            self.bytes.as_mut_slice(),
            &mut self.scratch,
        );
        let Some(image) = Image::create_from_data(
            width as i32,
            height as i32,
            false,
            Format::RGBAF,
            &self.bytes,
        ) else {
            return false;
        };
        if self.texture.get_width() == width as i32 && self.texture.get_height() == height as i32 {
            self.texture.update(&image);
        } else {
            self.texture.set_image(&image);
            self.material
                .set_shader_parameter("terrain", &self.texture.to_variant());
        }
        true
    }
}

#[cfg(test)]
mod tests;
