const TELEPORT_DISTANCE_SQ: f32 = 4.0;
const INTERP_WINDOW_SECONDS: f32 = 0.05;
const POSITION_EPSILON_SQ: f32 = 1e-10;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CameraSmoother {
    glide_start_feet: [f32; 3],
    target_feet: [f32; 3],
    elapsed: f32,
    initialized: bool,
}

impl CameraSmoother {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn current(&self) -> [f32; 3] {
        if !self.initialized {
            return [0.0; 3];
        }
        let t = (self.elapsed / INTERP_WINDOW_SECONDS).clamp(0.0, 1.0);
        std::array::from_fn(|i| {
            self.glide_start_feet[i] + (self.target_feet[i] - self.glide_start_feet[i]) * t
        })
    }

    pub(crate) fn observe(&mut self, feet: [f32; 3]) {
        if !feet.iter().all(|v| v.is_finite()) {
            return;
        }
        if !self.initialized {
            self.glide_start_feet = feet;
            self.target_feet = feet;
            self.elapsed = INTERP_WINDOW_SECONDS;
            self.initialized = true;
            return;
        }
        let dx = feet[0] - self.target_feet[0];
        let dy = feet[1] - self.target_feet[1];
        let dz = feet[2] - self.target_feet[2];
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if dist_sq > TELEPORT_DISTANCE_SQ {
            self.glide_start_feet = feet;
            self.target_feet = feet;
            self.elapsed = INTERP_WINDOW_SECONDS;
        } else if dist_sq > POSITION_EPSILON_SQ {
            self.glide_start_feet = self.current();
            self.target_feet = feet;
            self.elapsed = 0.0;
        }
    }

    pub(crate) fn advance(&mut self, delta: f32) -> [f32; 3] {
        if self.initialized && delta.is_finite() && delta > 0.0 {
            self.elapsed = (self.elapsed + delta).min(INTERP_WINDOW_SECONDS);
        }
        self.current()
    }
}
