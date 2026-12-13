pub(super) const PERIOD_US: i64 = 16_667;
const HALF_US: i64 = PERIOD_US / 2;
const PHASE_US: i64 = 7_000;

#[derive(Default)]
pub(super) struct Schedule {
    deadline_us: i64,
    tracking: bool,
}

impl Schedule {
    pub(super) fn after_draw(
        &mut self,
        start: i64,
        refresh: Option<i64>,
        mut sleep_until_wake: impl FnMut(i32) -> i64,
    ) {
        if self.deadline_us == 0 || self.tracking != refresh.is_some() {
            self.deadline_us = start;
        }
        self.tracking = refresh.is_some();
        self.deadline_us += PERIOD_US;
        if let Some(refresh) = refresh {
            self.deadline_us = nearest_refresh_slot(self.deadline_us, refresh);
        }

        let mut now = start;
        for attempt in 0..4 {
            let remaining = self.deadline_us - now;
            if remaining <= 0 {
                break;
            }
            let delay = if attempt < 3 && remaining >= 150 {
                remaining * 64 / 100
            } else {
                remaining
            };
            now = sleep_until_wake(delay as i32);
        }
        if start >= self.deadline_us || now - self.deadline_us > HALF_US {
            self.deadline_us = now;
        }
    }
}

fn nearest_refresh_slot(deadline: i64, refresh: i64) -> i64 {
    let offset = refresh + PHASE_US - deadline;
    deadline + (offset + HALF_US).rem_euclid(PERIOD_US) - HALF_US
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_the_nearest_phase_in_four_bounded_sleeps() {
        let mut wake = 10_000;
        let mut waits = Vec::new();
        Schedule::default().after_draw(wake, Some(16_667), |us| {
            waits.push(us);
            wake += i64::from(us);
            wake
        });
        assert_eq!(wake, 23_667);
        assert_eq!(waits, [8746, 3149, 1134, 638]);
    }

    #[test]
    fn aligns_then_rebases_on_clock_loss_and_recovery() {
        let mut schedule = Schedule::default();
        for (start, refresh, target) in [
            (100_000, Some(110_000), 117_000),
            (121_000, None, 137_667),
            (140_000, Some(148_000), 155_000),
        ] {
            let mut wake = start;
            let mut calls = 0;
            schedule.after_draw(start, refresh, |us| {
                calls += 1;
                wake += i64::from(us);
                wake
            });
            assert_eq!(wake, target);
            assert!(calls <= 4);
        }
    }

    #[test]
    fn limits_retries_even_when_the_clock_does_not_advance() {
        let mut waits = Vec::new();
        Schedule::default().after_draw(100_000, None, |us| {
            waits.push(us);
            100_000
        });
        assert_eq!(waits, [10_666, 10_666, 10_666, 16_667]);
    }

    #[test]
    fn small_oversleep_does_not_drift_and_a_miss_never_rushes_the_next_frame() {
        let mut schedule = Schedule::default();
        for (start, oversleep, target) in [
            (100_000, 500, 117_167),
            (121_000, 0, 133_334),
            (138_000, 9_000, 159_001),
            (161_000, 0, 175_668),
            (200_000, 0, 200_000),
            (202_000, 0, 216_667),
        ] {
            let mut wake = start;
            let mut calls = 0;
            schedule.after_draw(start, None, |us| {
                calls += 1;
                wake += i64::from(us);
                if calls == 4 {
                    wake += oversleep;
                }
                wake
            });
            assert_eq!(wake, target);
        }
    }
}
