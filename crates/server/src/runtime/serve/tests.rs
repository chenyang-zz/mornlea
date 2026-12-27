use super::*;
use crate::runtime::host_tick::{ManualClock, TICK_PERIOD};
use crate::runtime::source_check::production_source;
use std::time::Instant;

fn empty_authority() -> AuthorityState {
    AuthorityState::try_new(
        ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

#[test]
fn paced_loop_advances_world_time_only_on_executed_ticks() {
    let mut authority = empty_authority();
    let mut sched = HostTickScheduler::new(ManualClock::new(Instant::now()));
    let before = authority.next_tick();
    sched.clock_mut().advance(TICK_PERIOD);
    assert_eq!(sched.poll(), 1);
    authority.advance_tick_full().unwrap();
    assert_eq!(authority.next_tick(), before + 1);
    sched.clock_mut().advance(TICK_PERIOD * 5);
    let due = sched.poll();
    assert_eq!(due, 2);
    for _ in 0..due {
        authority.advance_tick_full().unwrap();
    }
    assert_eq!(
        authority.next_tick(),
        before + 3,
        "five late periods execute two ticks; dropped periods skip world time"
    );
}

#[test]
fn run_paced_loop_executes_two_on_time_ticks() {
    use std::cell::Cell;
    let ticks = Cell::new(0u8);
    let periods = Cell::new(0u8);
    run_paced_loop(
        HostTickScheduler::new(ManualClock::new(Instant::now())),
        |sched| {
            if ticks.get() >= 2 {
                return true;
            }
            periods.set(periods.get() + 1);
            sched.clock_mut().advance(TICK_PERIOD);
            false
        },
        || ticks.set(ticks.get() + 1),
        None,
    );
    assert_eq!(ticks.get(), 2);
    assert!(periods.get() >= 2);
}

#[test]
fn stop_after_the_due_tick_skips_the_catch_up_tick() {
    let mut scheduler = HostTickScheduler::new(ManualClock::new(Instant::now()));
    scheduler.clock_mut().advance(TICK_PERIOD * 4);
    let ticks = std::cell::Cell::new(0);
    run_paced_loop(
        scheduler,
        |_| ticks.get() >= 1,
        || ticks.set(ticks.get() + 1),
        None,
    );
    assert_eq!(ticks.get(), 1);
}

#[test]
fn wall_period_constant_is_fifty_ms() {
    assert_eq!(TICK_PERIOD, Duration::from_millis(50));
}

#[test]
fn production_serve_source_does_not_call_advance_tick_full() {
    let production = [include_str!("../serve.rs"), include_str!("run.rs")]
        .map(production_source)
        .join("\n");
    assert!(
        !production.contains("advance_tick_full"),
        "production serve must drive ServerTick::step, not advance_tick_full"
    );
    assert!(
        production.contains("tick.step(") || production.contains("ServerTick"),
        "production serve must call ServerTick::step"
    );
    assert!(
        production.contains("set_trusted_observer_enabled"),
        "production serve must enable the trusted observer flag"
    );
}

#[derive(Clone)]
struct SharedClock(std::rc::Rc<std::cell::Cell<Instant>>);

impl SharedClock {
    fn new(start: Instant) -> Self {
        Self(std::rc::Rc::new(std::cell::Cell::new(start)))
    }

    fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

impl HostClock for SharedClock {
    fn now(&self) -> Instant {
        self.0.get()
    }
}

#[test]
fn sustained_overload_tracks_dropped_ticks_and_max_tick_duration() {
    let clock = SharedClock::new(Instant::now());
    let ticks = std::cell::Cell::new(0u64);
    let durations = [
        Duration::from_millis(75),
        Duration::from_millis(180),
        Duration::from_millis(75),
        Duration::from_millis(60),
    ];
    // Arm scheduler first, then advance to the first due instant.
    let scheduler = HostTickScheduler::new(clock.clone());
    clock.advance(TICK_PERIOD);
    let metrics = run_paced_loop(
        scheduler,
        |_| ticks.get() >= durations.len() as u64,
        || {
            let index = ticks.get() as usize;
            clock.advance(durations[index]);
            ticks.set(ticks.get() + 1);
        },
        None,
    );
    assert_eq!(ticks.get(), durations.len() as u64);
    assert!(
        metrics.dropped_ticks > 0,
        "sustained >50ms ticks must drop periods"
    );
    assert_eq!(metrics.max_tick_duration, Duration::from_millis(180));
}

#[test]
fn max_ticks_boundary_stops_before_catch_up_when_due_is_two() {
    let scheduler = HostTickScheduler::new(ManualClock::new(Instant::now()));
    let ticks = std::cell::Cell::new(0u64);
    let cap = 3u64;
    let phase = std::cell::Cell::new(0u8);
    let metrics = run_paced_loop(
        scheduler,
        |sched| {
            if ticks.get() >= cap {
                return true;
            }
            match phase.get() {
                0 => sched.clock_mut().advance(TICK_PERIOD),
                1 => sched.clock_mut().advance(TICK_PERIOD),
                // Third tick arrives 4 periods late (due == 2), hitting cap after due tick.
                2 => sched.clock_mut().advance(TICK_PERIOD * 4),
                _ => {}
            }
            phase.set(phase.get().saturating_add(1));
            false
        },
        || ticks.set(ticks.get() + 1),
        None,
    );
    assert_eq!(
        ticks.get(),
        cap,
        "max_ticks cap must stop after the due tick without running the catch-up tick"
    );
    assert_eq!(metrics.dropped_ticks, 2);
}
