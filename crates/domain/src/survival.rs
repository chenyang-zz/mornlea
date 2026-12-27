pub const MAX_HEALTH: f32 = 20.0;
pub const MAX_HUNGER: u8 = 20;
pub const INITIAL_SATURATION: f32 = 5.0;
pub const MAX_EXHAUSTION: f32 = 40.0;
pub const MAX_AIR_SUPPLY: i16 = 300;
pub const FREEZING_TEMPERATURE_C: i8 = -10;
pub const MAX_FREEZE_TICKS: u16 = 140;
pub const FREEZE_DAMAGE_INTERVAL_TICKS: u64 = 40;

pub fn advance_fall_distance(
    fall_distance: f32,
    dy: f32,
    on_ground: bool,
    in_water: bool,
) -> (f32, Option<f32>) {
    if in_water {
        return (0.0, None);
    }
    let mut next = if fall_distance.is_finite() {
        fall_distance.max(0.0)
    } else {
        0.0
    };
    if dy.is_finite() && dy < 0.0 {
        let updated = next - dy;
        next = if updated.is_finite() {
            updated
        } else {
            f32::MAX
        };
    }
    if on_ground {
        (0.0, (next > 0.0).then_some(next))
    } else {
        (next, None)
    }
}

pub fn health_to_wire(health: f32) -> u8 {
    if !health.is_finite() || health <= 0.0 {
        0
    } else {
        health.ceil().min(MAX_HEALTH) as u8
    }
}

pub fn resolve_health(body_health: f32, wire_health: u8) -> f32 {
    if health_to_wire(body_health) == wire_health {
        body_health
    } else {
        f32::from(wire_health)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fall_distance_and_health_projections_preserve_invariants() {
        let (d, land) = advance_fall_distance(0.0, -2.0, false, false);
        assert_eq!((d, land), (2.0, None));
        let (d, land) = advance_fall_distance(d, 0.5, false, false);
        assert_eq!((d, land), (2.0, None));
        let (d, land) = advance_fall_distance(d, -2.0, true, false);
        assert_eq!((d, land), (0.0, Some(4.0)));
        assert_eq!(advance_fall_distance(5.0, -1.0, false, true), (0.0, None));

        assert_eq!(health_to_wire(0.1), 1);
        assert_eq!(health_to_wire(0.0), 0);
        assert_eq!(health_to_wire(19.2), 20);
        assert_eq!(resolve_health(19.2, 20), 19.2);
        assert_eq!(resolve_health(19.2, 10), 10.0);
        assert_eq!(resolve_health(0.0, 20), 20.0);
    }
}
