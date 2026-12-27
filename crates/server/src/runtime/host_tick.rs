//! Host-layer tick pacing at 20 TPS.
//!
//! Carries over at most one missed tick, drops further missed ticks, and
//! advances world time only on executed ticks.

use std::time::{Duration, Instant};

/// Tick interval for 20 TPS.
pub const TICK_PERIOD: Duration = Duration::from_millis(50);

/// Host-layer clock. Tests inject a manual clock; production uses wall time.
pub trait HostClock {
    fn now(&self) -> Instant;
}

#[derive(Debug, Default)]
pub struct WallClock;

impl HostClock for WallClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Manually advanced [`HostClock`] for deterministic tests.
#[derive(Debug)]
pub struct ManualClock {
    now: Instant,
}

impl ManualClock {
    pub fn new(start: Instant) -> Self {
        Self { now: start }
    }

    pub fn advance(&mut self, by: Duration) {
        self.now += by;
    }
}

impl HostClock for ManualClock {
    fn now(&self) -> Instant {
        self.now
    }
}

/// Cumulative overload and tick-duration counters tracked by [`HostTickScheduler`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HostTickMetrics {
    pub dropped_ticks: u64,
    pub max_tick_duration: Duration,
}

/// Decides how many production ticks to run for the current host instant.
#[derive(Debug)]
pub struct HostTickScheduler<C> {
    clock: C,
    next_due: Instant,
    dropped_ticks: u64,
    max_tick_duration: Duration,
}

impl<C: HostClock> HostTickScheduler<C> {
    /// Arms the first tick one [`TICK_PERIOD`] after `clock.now()`.
    pub fn new(clock: C) -> Self {
        let next_due = clock.now() + TICK_PERIOD;
        Self {
            clock,
            next_due,
            dropped_ticks: 0,
            max_tick_duration: Duration::ZERO,
        }
    }

    pub fn clock(&self) -> &C {
        &self.clock
    }

    pub fn clock_mut(&mut self) -> &mut C {
        &mut self.clock
    }

    pub fn dropped_ticks(&self) -> u64 {
        self.dropped_ticks
    }

    pub fn max_tick_duration(&self) -> Duration {
        self.max_tick_duration
    }

    pub fn record_tick_duration(&mut self, duration: Duration) {
        if duration > self.max_tick_duration {
            self.max_tick_duration = duration;
        }
    }

    pub fn metrics(&self) -> HostTickMetrics {
        HostTickMetrics {
            dropped_ticks: self.dropped_ticks,
            max_tick_duration: self.max_tick_duration,
        }
    }

    /// How many ticks to execute now (0, 1, or 2). Updates the schedule.
    ///
    /// Policy: on time -> 1; one period late -> 2 (due + one catch-up);
    /// further lateness drops extra periods by snapping `next_due` forward
    /// without running them and increments `dropped_ticks`.
    pub fn poll(&mut self) -> u8 {
        let now = self.clock.now();
        if now < self.next_due {
            return 0;
        }
        let late = now.duration_since(self.next_due);
        let period_nanos = TICK_PERIOD.as_nanos();
        let periods_overdue = u64::try_from(late.as_nanos() / period_nanos).unwrap_or(u64::MAX);
        let remainder_nanos = late.as_nanos() % period_nanos;
        let to_run: u8 = if periods_overdue >= 1 { 2 } else { 1 };
        self.dropped_ticks = self
            .dropped_ticks
            .saturating_add(periods_overdue.saturating_sub(1));
        let until_next = TICK_PERIOD - Duration::from_nanos(remainder_nanos as u64);
        self.next_due = now + until_next;
        to_run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin() -> Instant {
        Instant::now()
    }

    #[test]
    fn quiet_until_first_period_then_one_tick() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        assert_eq!(sched.poll(), 0);
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        assert_eq!(sched.poll(), 0, "same instant does not double-fire");
        assert_eq!(sched.dropped_ticks(), 0);
    }

    #[test]
    fn average_rate_does_not_exceed_twenty_per_second() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        let mut executed = 0u64;
        for _ in 0..1000 {
            sched.clock_mut().advance(Duration::from_millis(1));
            executed += u64::from(sched.poll());
        }
        assert!(
            executed <= 20,
            "executed {executed} ticks in 1s, exceeds 20 TPS"
        );
        assert!(
            executed >= 19,
            "executed {executed} ticks in 1s, expected ~20"
        );
        assert_eq!(sched.dropped_ticks(), 0);
    }

    #[test]
    fn one_missed_tick_is_carried_over_further_are_dropped() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        assert_eq!(sched.dropped_ticks(), 0);
        sched.clock_mut().advance(TICK_PERIOD * 5);
        assert_eq!(sched.poll(), 2, "at most one catch-up plus the due tick");
        assert_eq!(sched.dropped_ticks(), 3);
        assert_eq!(sched.poll(), 0);
    }

    #[test]
    fn dropped_ticks_are_not_caught_up_later() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        sched.clock_mut().advance(TICK_PERIOD * 10);
        assert_eq!(sched.poll(), 2);
        assert_eq!(sched.dropped_ticks(), 8);
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1, "no backlog remains after the drop");
        assert_eq!(sched.dropped_ticks(), 8);
    }

    #[test]
    fn long_pause_preserves_the_original_tick_phase() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        sched
            .clock_mut()
            .advance(TICK_PERIOD * u32::MAX + TICK_PERIOD + Duration::from_millis(7));
        assert_eq!(sched.poll(), 2);
        assert_eq!(sched.dropped_ticks(), u64::from(u32::MAX) - 1);
        assert_eq!(sched.poll(), 0);
        sched.clock_mut().advance(Duration::from_millis(42));
        assert_eq!(sched.poll(), 0);
        sched.clock_mut().advance(Duration::from_millis(1));
        assert_eq!(sched.poll(), 1);
    }

    #[test]
    fn exact_due_instant_and_sub_millisecond_jitter_keep_phase_without_drops() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        // Exact now == next_due boundary fires once without drops.
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        assert_eq!(sched.poll(), 0);
        assert_eq!(sched.dropped_ticks(), 0);

        // Sub-millisecond early poll stays quiet; crossing by 250us fires once and keeps phase.
        sched
            .clock_mut()
            .advance(TICK_PERIOD - Duration::from_micros(250));
        assert_eq!(sched.poll(), 0);
        sched.clock_mut().advance(Duration::from_micros(500));
        assert_eq!(sched.poll(), 1);
        assert_eq!(sched.dropped_ticks(), 0);

        // Next due is 49.75ms away, preserving the original 50ms phase grid.
        sched
            .clock_mut()
            .advance(TICK_PERIOD - Duration::from_micros(251));
        assert_eq!(sched.poll(), 0);
        sched.clock_mut().advance(Duration::from_micros(1));
        assert_eq!(sched.poll(), 1);
        assert_eq!(sched.dropped_ticks(), 0);
    }

    #[test]
    fn sustained_over_50ms_overload_tracks_dropped_ticks_and_max_duration() {
        let mut sched = HostTickScheduler::new(ManualClock::new(origin()));
        sched.clock_mut().advance(TICK_PERIOD);
        assert_eq!(sched.poll(), 1);
        sched.record_tick_duration(Duration::from_millis(65));

        // First tick at t=50ms advances next_due to t=100ms.
        // 160ms elapsed -> t=210ms (late=110ms, 2 periods overdue -> 2 due, 1 dropped, next_due=250ms).
        sched.clock_mut().advance(Duration::from_millis(160));
        assert_eq!(sched.poll(), 2);
        assert_eq!(sched.dropped_ticks(), 1);
        sched.record_tick_duration(Duration::from_millis(160));
        sched.record_tick_duration(Duration::from_millis(80));

        // 240ms elapsed -> t=450ms (late=200ms, 4 periods overdue -> 2 due, 3 dropped).
        // Total 9 periods in 450ms: 5 executed + 4 dropped = 9.
        sched.clock_mut().advance(Duration::from_millis(240));
        assert_eq!(sched.poll(), 2);
        sched.record_tick_duration(Duration::from_millis(110));

        assert_eq!(
            sched.metrics(),
            HostTickMetrics {
                dropped_ticks: 4,
                max_tick_duration: Duration::from_millis(160),
            }
        );
    }
}
