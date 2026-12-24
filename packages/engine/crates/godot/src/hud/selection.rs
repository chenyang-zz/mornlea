//! Only subsequent inputs may see pending targets. Rendering always reads
//! the last published inventory. No processing is needed while awaiting it.
use domain::items::HOTBAR_SLOTS;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Selection {
    remainder: f32,
    pending: VecDeque<usize>,
    last_event: u64,
}

impl Selection {
    pub fn step(&mut self, delta: f32) -> Option<i32> {
        if !delta.is_finite() || delta == 0. {
            return None;
        }
        if self.remainder.signum() != delta.signum() {
            self.remainder = 0.;
        }
        let whole = self.remainder + delta;
        self.remainder = whole.fract();
        (whole.abs() >= 1.).then_some(whole.signum() as i32)
    }

    pub fn target(&mut self, confirmed: usize, now: u64) -> usize {
        // A dropped request cannot anchor a later, unrelated wheel gesture.
        if now.saturating_sub(self.last_event) > 1000 {
            self.pending.clear();
        }
        self.pending.back().copied().unwrap_or(confirmed)
    }

    pub fn request(&mut self, target: usize, now: u64) {
        if self.pending.len() == 32 {
            self.pending.pop_front();
        }
        self.pending.push_back(target);
        self.last_event = now;
    }

    pub fn reject(&mut self, slot: usize) {
        if let Some(i) = self.pending.iter().rposition(|v| *v == slot) {
            self.pending.remove(i);
        }
    }

    pub fn confirm(&mut self, slot: usize, changed: bool) {
        if let Some(i) = self.pending.iter().position(|v| *v == slot) {
            self.pending.drain(..=i);
        } else if changed {
            self.pending.clear();
        }
    }

    pub fn next(current: usize, step: i32) -> usize {
        (current as i32 + step).rem_euclid(HOTBAR_SLOTS as i32) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_step_per_event_and_fractional_direction_changes() {
        let mut s = Selection::default();
        for (input, step) in [
            (0.75, None),
            (-0.5, None),
            (-0.5, Some(-1)),
            (2., Some(1)),
            (f32::NAN, None),
        ] {
            assert_eq!(s.step(input), step);
        }
        assert_eq!(Selection::next(0, -1), 8);
        assert_eq!(Selection::next(8, 1), 0);
    }
    #[test]
    fn asynchronous_acknowledgements_and_rejections_never_move_the_view() {
        let mut s = Selection::default();
        for (event, slot) in [(2., 5), (1., 6), (1., 7)] {
            let from = s.target(4, 100);
            let step = s.step(event).unwrap();
            assert_eq!(Selection::next(from, step), slot);
            s.request(slot, 100);
        }
        s.confirm(5, true);
        assert_eq!(s.target(5, 130), 7);
        s.reject(7);
        assert_eq!(s.target(5, 135), 6);
        s.confirm(6, true);
        assert!(s.pending.is_empty());
        s.request(2, 450);
        assert_eq!(s.target(6, 1600), 6);
    }
    #[test]
    fn reject_removes_newest_matching_pending_slot() {
        let mut s = Selection::default();
        s.request(5, 100);
        s.request(6, 110);
        s.request(5, 120);
        s.reject(5);
        assert_eq!(s.target(4, 130), 6);
        s.confirm(5, true);
        assert_eq!(s.target(5, 140), 6);
        s.confirm(6, true);
        assert!(s.pending.is_empty());
    }
}
