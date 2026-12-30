use std::time::{Duration, Instant};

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
