use super::*;

fn survival() -> Survival {
    Survival {
        health: 20,
        hunger: 20,
        oxygen: 300,
        armor: 0,
        saturation_zero: false,
    }
}

#[test]
fn damage_blinks_previous_health_and_settles_without_a_new_patch() {
    let healthy = survival();
    let hurt = Survival {
        health: 17,
        ..healthy
    };
    let weak = Survival {
        health: 9,
        ..healthy
    };
    let mut pulse = Pulse::default();
    pulse.transition(None, Some(healthy), Vitals::default(), false);
    assert!(!pulse.active());
    pulse.transition(Some(healthy), Some(hurt), Vitals::default(), false);
    assert_eq!(pulse.frame().previous_health, None);
    assert!(pulse.tick(0.16));
    assert_eq!(pulse.frame().previous_health, Some(20));
    pulse.transition(Some(hurt), Some(weak), Vitals::default(), false);
    assert!(pulse.tick(0.15));
    assert_eq!(pulse.frame().previous_health, Some(20));
    assert!(pulse.tick(1.));
    assert_eq!(pulse.frame().previous_health, None);
    assert!(!pulse.active());

    pulse.transition(Some(weak), Some(hurt), Vitals::default(), false);
    assert_eq!(pulse.frame().previous_health, Some(9));
    assert!(pulse.tick(0.51));
    assert_eq!(pulse.frame().previous_health, None);
}

#[test]
fn low_health_and_food_motion_run_on_game_ticks_and_stop_when_hidden() {
    let mut pulse = Pulse::default();
    let tired = Survival {
        health: 4,
        hunger: 3,
        saturation_zero: true,
        ..survival()
    };
    let mut vitals = Vitals::default();
    pulse.transition(None, Some(tired), vitals, false);
    assert_eq!(pulse.frame().hearts, Some(0));
    assert_eq!(pulse.frame().food, Some(0));
    assert!(!pulse.tick(0.02));
    assert!(pulse.tick(0.031));
    assert_eq!(pulse.frame().hearts, Some(1));
    assert_eq!(pulse.frame().food, None);
    assert!(pulse.tick(0.45));
    assert_eq!(pulse.frame().food, Some(10));

    vitals.absorption = 1;
    vitals.mount = Some(Mount {
        health: 21,
        max_health: 40,
    });
    pulse.transition(Some(tired), Some(tired), vitals, false);
    assert_eq!(pulse.frame().hearts, None);
    assert_eq!(pulse.frame().food, None);
    assert!(!pulse.active());
}

#[test]
fn regeneration_raises_one_heart_with_a_pause_between_cycles() {
    let mut pulse = Pulse::default();
    let mut vitals = Vitals::default();
    vitals.regeneration = true;
    pulse.transition(None, Some(survival()), vitals, false);
    assert_eq!(pulse.frame().raised_heart, Some(0));
    assert!(pulse.tick(0.051));
    assert_eq!(pulse.frame().raised_heart, Some(1));
    assert!(pulse.tick(0.45));
    assert_eq!(pulse.frame().raised_heart, None);
    assert!(!pulse.tick(0.70));
    assert!(pulse.tick(0.051));
    assert_eq!(pulse.frame().raised_heart, Some(0));
}

#[test]
fn odd_health_and_absorption_each_reserve_a_slot_before_armor() {
    let rows = HeartRows::new(19, 1);
    assert_eq!(rows.normal, 10);
    assert_eq!(rows.total, 11);
    assert_eq!(rows.y(9), -17.);
    assert_eq!(rows.y(10), -27.);
    assert_eq!(rows.armor_y(), -37.);

    let largest = HeartRows::new(60, 60);
    assert_eq!(largest.total, 60);
    assert_eq!(largest.armor_y(), -57.);
    assert_eq!(
        Mount {
            health: 21,
            max_health: 60
        }
        .hearts(),
        30
    );
}

#[test]
fn air_cell_passes_through_burst_and_recovers_without_popping_above_water() {
    assert!(Bubbles::new(300, 300, false).is_none());
    let full = Bubbles::new(300, 300, true).unwrap();
    assert_eq!(full.at(10), Some(Bubble::Full));
    let burst = Bubbles::new(272, 300, true).unwrap();
    assert_eq!(burst.at(9), Some(Bubble::Full));
    assert_eq!(burst.at(10), Some(Bubble::Burst));
    let gap = Bubbles::new(270, 300, true).unwrap();
    assert_eq!(gap.at(10), None);
    let empty = Bubbles::new(269, 300, true).unwrap();
    assert_eq!(empty.at(10), Some(Bubble::Empty));
    let filling = Bubbles::new(272, 300, false).unwrap();
    assert_eq!(filling.at(10), None);
}

#[test]
fn bubbles_pop_once_per_slot_and_wobble_when_air_runs_out() {
    let full = survival();
    let low = Survival { oxygen: 32, ..full };
    let empty = Survival { oxygen: 0, ..full };
    let mut pulse = Pulse::default();
    let vitals = Vitals::default();
    let pop = pulse
        .transition(Some(full), Some(low), vitals, true)
        .unwrap();
    assert!((pop.volume - 1.1).abs() < 0.0001);
    assert!((pop.pitch - 1.4).abs() < 0.0001);
    assert_eq!(pulse.transition(Some(low), Some(low), vitals, true), None);
    assert_eq!(pulse.transition(Some(low), Some(empty), vitals, true), None);
    assert!(pulse.active());
    assert_eq!(pulse.frame().air, Some(0));
    assert!(pulse.tick(0.051));
    assert_eq!(pulse.frame().air, None);
    assert!(pulse.tick(0.051));
    assert_eq!(pulse.frame().air, Some(2));
    pulse.transition(Some(empty), Some(low), vitals, false);
    assert!(!pulse.active());
    assert_eq!(
        pulse.transition(Some(low), Some(low), vitals, true),
        Some(pop)
    );
}
