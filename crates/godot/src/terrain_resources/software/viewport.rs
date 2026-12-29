use godot::classes::window::{ContentScaleAspect, ContentScaleMode};
use godot::classes::{Camera3D, Viewport, Window};
use godot::prelude::*;

use super::super::TerrainAtmosphere;
use super::raster::Camera;
use super::resize::viewport_dimensions;

pub(super) const MAX_SOFTWARE_WIDTH: usize = 800;
pub(super) const MAX_SOFTWARE_HEIGHT: usize = 450;
pub(super) const MAX_SOFTWARE_PIXELS: usize = MAX_SOFTWARE_WIDTH * MAX_SOFTWARE_HEIGHT;
pub(super) const DEFAULT_SOFTWARE_SIZE: (usize, usize) = (MAX_SOFTWARE_WIDTH, MAX_SOFTWARE_HEIGHT);

pub(super) fn bounded_software_size(requested: (usize, usize)) -> (usize, usize) {
    let (width, height) = requested;
    if width
        .checked_mul(height)
        .is_some_and(|area| area <= MAX_SOFTWARE_PIXELS)
    {
        return (width, height);
    }
    let scale = (MAX_SOFTWARE_PIXELS as f64 / ((width as f64) * (height as f64))).sqrt();
    let snap = |extent: usize| ((extent as f64 * scale).round() as usize & !1).max(2);
    (snap(width), snap(height))
}

fn to_viewport_size(size: (usize, usize)) -> Vector2i {
    Vector2i::new(
        i32::try_from(size.0)
            .unwrap_or(MAX_SOFTWARE_WIDTH as i32)
            .max(2),
        i32::try_from(size.1)
            .unwrap_or(MAX_SOFTWARE_HEIGHT as i32)
            .max(2),
    )
}

fn positive_window_size(size: Vector2i) -> Option<(usize, usize)> {
    if size.x < 1 || size.y < 1 {
        return None;
    }
    Some((size.x as usize, size.y as usize))
}

/// Caps the root `Window` internal framebuffer area using `CONTENT_SCALE_MODE_VIEWPORT`
/// so software renderers (`Apple Software Renderer`, `llvmpipe`) keep a stable
/// internal FBO and stretch to the window via fixed-function `glBlitFramebuffer`
/// instead of triggering cold per-resize fragment shader recompiles.
pub(super) struct SoftwareViewportScale {
    viewport: Gd<Viewport>,
    window: Option<Gd<Window>>,
    saved: Option<(ContentScaleMode, ContentScaleAspect, Vector2i)>,
}

impl SoftwareViewportScale {
    pub(super) fn new(viewport: Gd<Viewport>) -> Result<(Self, (usize, usize)), &'static str> {
        if !viewport.is_instance_valid() {
            return Err("the software terrain viewport is invalid");
        }
        let mut window = viewport.clone().try_cast::<Window>().ok();
        let initial_size = window
            .as_ref()
            .and_then(|win| positive_window_size(win.get_size()))
            .or_else(|| {
                let size = viewport.get_visible_rect().size;
                viewport_dimensions(size.x, size.y)
            })
            .map(bounded_software_size)
            .unwrap_or(DEFAULT_SOFTWARE_SIZE);

        let saved = window.as_mut().map(|win| {
            let previous = (
                win.get_content_scale_mode(),
                win.get_content_scale_aspect(),
                win.get_content_scale_size(),
            );
            win.set_content_scale_size(to_viewport_size(initial_size));
            win.set_content_scale_aspect(ContentScaleAspect::IGNORE);
            win.set_content_scale_mode(ContentScaleMode::VIEWPORT);
            previous
        });

        Ok((
            Self {
                viewport,
                window,
                saved,
            },
            initial_size,
        ))
    }

    pub(super) fn requested_bounded_size(&self) -> Option<(usize, usize)> {
        if let Some(win) = self.window.as_ref() {
            if !win.is_instance_valid() {
                return None;
            }
            return positive_window_size(win.get_size()).map(bounded_software_size);
        }
        if !self.viewport.is_instance_valid() {
            return None;
        }
        let size = self.viewport.get_visible_rect().size;
        viewport_dimensions(size.x, size.y).map(bounded_software_size)
    }

    pub(super) fn apply_target_size(&mut self, size: (usize, usize)) {
        let Some(win) = self.window.as_mut() else {
            return;
        };
        if !win.is_instance_valid() {
            return;
        }
        let target = to_viewport_size(size);
        if win.get_content_scale_size() != target {
            win.set_content_scale_size(target);
        }
    }

    pub(super) fn active_camera_and_size(&self) -> Option<(Gd<Camera3D>, (usize, usize))> {
        if !self.viewport.is_instance_valid() {
            return None;
        }
        let camera = self.viewport.get_camera_3d()?;
        let rect = self.viewport.get_visible_rect().size;
        let size = viewport_dimensions(rect.x, rect.y)?;
        Some((camera, size))
    }
}

pub(super) fn camera_from_viewport(
    camera: &Gd<Camera3D>,
    size: (usize, usize),
    atmosphere: TerrainAtmosphere,
    fog_start: f32,
    fog_end: f32,
) -> Option<Camera> {
    if !atmosphere.daylight.is_finite() {
        return None;
    }
    let (width, height) = size;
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
        daylight: atmosphere.daylight,
        fog_color: atmosphere.fog_color,
        fog_density: atmosphere.fog_density,
        fog_start,
        fog_end,
    })
}

impl Drop for SoftwareViewportScale {
    fn drop(&mut self) {
        if !godot::init::is_main_thread() {
            godot_error!("[mornlea-terrain] refusing off-main-thread software viewport teardown");
            return;
        }
        if let (Some(win), Some((mode, aspect, size))) = (self.window.as_mut(), self.saved.take())
            && win.is_instance_valid()
        {
            win.set_content_scale_mode(mode);
            win.set_content_scale_aspect(aspect);
            win.set_content_scale_size(size);
        }
    }
}
