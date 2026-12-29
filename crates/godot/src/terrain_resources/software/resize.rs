use std::time::{Duration, Instant};

use super::super::TerrainAtmosphere;

const RESIZE_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ResizePlan {
    pub(super) size: (usize, usize),
    pub(super) reallocate: bool,
}

#[derive(Default)]
pub(super) struct ResizeGuard {
    tex_size: (usize, usize),
    pending: Option<((usize, usize), Instant)>,
}

impl ResizeGuard {
    pub(super) fn plan(&mut self, requested: (usize, usize), now: Instant) -> ResizePlan {
        if self.tex_size == (0, 0) {
            self.pending = None;
            return ResizePlan {
                size: requested,
                reallocate: true,
            };
        }
        if requested == self.tex_size {
            self.pending = None;
            return ResizePlan {
                size: self.tex_size,
                reallocate: false,
            };
        }
        match self.pending {
            Some((pending_size, since)) if pending_size == requested => {
                if now.saturating_duration_since(since) >= RESIZE_DEBOUNCE {
                    ResizePlan {
                        size: requested,
                        reallocate: true,
                    }
                } else {
                    ResizePlan {
                        size: self.tex_size,
                        reallocate: false,
                    }
                }
            }
            _ => {
                self.pending = Some((requested, now));
                ResizePlan {
                    size: self.tex_size,
                    reallocate: false,
                }
            }
        }
    }

    pub(super) fn mark_allocated(&mut self, size: (usize, usize)) {
        self.tex_size = size;
        if self
            .pending
            .is_some_and(|(pending_size, _)| pending_size == size)
        {
            self.pending = None;
        }
    }
}

pub(super) fn viewport_dimensions(width: f32, height: f32) -> Option<(usize, usize)> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    Some((width as usize, height as usize))
}

pub(in crate::terrain_resources) fn sanitize_daylight(level: f32) -> f32 {
    if level.is_finite() {
        level.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(super) fn quantize_atmosphere(atmo: TerrainAtmosphere) -> TerrainAtmosphere {
    let clean = atmo.sanitized();
    let quantize_u8 = |value: f32| f32::from((value * 255.0).round() as u8) / 255.0;
    let density_steps = (clean.fog_density * 10_000.0)
        .round()
        .clamp(0.0, f32::from(u16::MAX)) as u16;
    TerrainAtmosphere {
        daylight: quantize_u8(clean.daylight),
        fog_color: clean.fog_color.map(quantize_u8),
        fog_density: f32::from(density_steps) / 10_000.0,
    }
}
