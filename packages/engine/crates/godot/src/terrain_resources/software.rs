//! Opaque terrain on Apple's software OpenGL driver. Godot still draws
//! transparent water, actors and the mining overlay against the same depth.
mod raster;

use crate::quad_decode::ExpandedVertex;
use godot::classes::rendering_server::ShadowCastingSetting;
use godot::classes::{
    Image, ImageTexture, QuadMesh, RenderingServer, Shader, ShaderMaterial, Viewport, image::Format,
};
use godot::prelude::*;
use raster::{Camera, Surface};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Default)]
struct Section {
    origin: Option<[f32; 3]>,
    opaque: Vec<ExpandedVertex>,
    cutout: Vec<ExpandedVertex>,
}

#[derive(Default)]
pub(super) struct Scene {
    sections: BTreeMap<Rid, Section>,
    rendered: Option<Camera>,
}

impl Scene {
    pub(super) fn stage(&mut self, mesh: Rid, vertices: &[ExpandedVertex], cutout: bool) {
        let section = self.sections.entry(mesh).or_default();
        let dest = if cutout {
            &mut section.cutout
        } else {
            &mut section.opaque
        };
        dest.extend_from_slice(vertices);
    }

    pub(super) fn place(&mut self, mesh: Rid, origin: [f32; 3]) {
        if let Some(section) = self.sections.get_mut(&mesh) {
            section.origin = Some(origin);
            self.rendered = None;
        }
    }

    pub(super) fn remove(&mut self, rid: Rid) {
        if self.sections.remove(&rid).and_then(|s| s.origin).is_some() {
            self.rendered = None;
        }
    }

    fn draw(
        &mut self,
        camera: Option<Camera>,
        update: impl FnOnce(&Camera, &[Surface<'_>]) -> bool,
    ) -> bool {
        let Some(camera) = camera.filter(|_| !self.sections.is_empty()) else {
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
        let mut surfaces = Vec::with_capacity(self.sections.len() * 2);
        for section in self.sections.values() {
            // The mesh is private until the table registers its instance.
            let Some(origin) = section.origin else {
                continue;
            };
            for (vertices, cutout) in [(&section.opaque, false), (&section.cutout, true)] {
                if !vertices.is_empty() {
                    surfaces.push(Surface {
                        origin,
                        vertices,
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
    callback: Callable,
    instance: Rid,
    _mesh: Gd<QuadMesh>,
}

impl TerrainPass {
    pub(super) fn new(
        viewport: Gd<Viewport>,
        scenario: Rid,
        opaque: &Gd<ShaderMaterial>,
        atlas: &PackedByteArray,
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
        let contents = Rc::clone(&scene);
        let opaque = opaque.clone();
        let atlas = atlas.clone();
        let mut target = Target {
            pixels: PackedFloat32Array::new(),
            texture: ImageTexture::new_gd(),
            material,
        };
        // Read the active camera after the host has applied this frame's pose.
        let callback = Callable::from_fn("draw_software_terrain", move |_| {
            let drawn = contents
                .borrow_mut()
                .draw(camera(&viewport, &opaque), |view, surfaces| {
                    let updated = target.update(view, surfaces, atlas.as_slice());
                    if !updated {
                        godot_error!("could not update the software terrain texture");
                    }
                    updated
                });
            RenderingServer::singleton().instance_set_visible(instance, drawn);
        });
        if server.connect("frame_pre_draw", &callback) != godot::global::Error::OK {
            server.free_rid(instance);
            return Err("could not connect the software terrain draw pass");
        }
        Ok(Self {
            scene,
            callback,
            instance,
            _mesh: mesh,
        })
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

fn parse_daylight(value: Variant) -> Option<f32> {
    let daylight = if value.is_nil() {
        1.0
    } else if let Ok(level) = value.try_to::<f32>() {
        level
    } else if let Ok(level) = value.try_to::<i64>() {
        level as f32
    } else {
        return None;
    };
    daylight.is_finite().then_some(daylight)
}

fn camera(viewport: &Gd<Viewport>, opaque: &Gd<ShaderMaterial>) -> Option<Camera> {
    if !viewport.is_instance_valid() {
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
        daylight: parse_daylight(opaque.get_shader_parameter("daylight"))?,
    })
}

struct Target {
    pixels: PackedFloat32Array,
    texture: Gd<ImageTexture>,
    material: Gd<ShaderMaterial>,
}

impl Target {
    fn update(&mut self, camera: &Camera, surfaces: &[Surface<'_>], atlas: &[u8]) -> bool {
        let (width, height) = (camera.width, camera.height);
        let Some(count) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
            return false;
        };
        if count > i32::MAX as usize / size_of::<f32>() {
            return false;
        }
        self.pixels.resize(count);
        raster::render(
            camera,
            surfaces,
            atlas,
            self.pixels.as_mut_slice().as_chunks_mut::<4>().0,
        );
        let Some(image) = Image::create_from_data(
            width as i32,
            height as i32,
            false,
            Format::RGBAF,
            &self.pixels.to_byte_array(),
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
