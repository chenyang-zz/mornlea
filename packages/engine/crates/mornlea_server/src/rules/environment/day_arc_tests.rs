use super::*;

/// `(year_phase, day_arc)` pins taken from the Go `core.DayArcTicks`
/// arithmetic in `packages/shared/core/day_phase.go`: the solstice and
/// equinox anchors, the quarter-year points, and the wrap past one full
/// year (including a negative phase) that the sinusoid folds back.
const DAY_ARC_PINS: [(f64, u16); 13] = [
    (0.0, 12_000),
    (0.125, 14_546),
    (0.25, 15_600),
    (0.375, 14_546),
    (0.5, 12_000),
    (0.625, 9_454),
    (0.75, 8_400),
    (0.875, 9_454),
    (1.0, 12_000),
    (-0.25, 8_400),
    (1.25, 15_600),
    (0.1, 14_116),
    (1.0 / 3.0, 15_118),
];

/// `(world_time, offset, day_arc, phase)` pins taken from the Go
/// `core.EffectiveDayPhase` arithmetic: the equinox identity (including
/// the day wrap and the `u64` extreme), the summer and winter branch
/// edges on either side of the arc, the extreme legal arcs, and every
/// illegal arc shape returning zero.
const EFFECTIVE_PHASE_PINS: [(u64, u16, u16, u16); 38] = [
    (0, 0, 12_000, 0),
    (1, 0, 12_000, 1),
    (12_999, 0, 12_000, 12_999),
    (13_000, 0, 12_000, 13_000),
    (23_999, 0, 12_000, 23_999),
    (24_000, 0, 12_000, 0),
    (u64::MAX, 0, 12_000, 15_615),
    (u64::MAX, 23_999, 12_000, 15_614),
    (23_999, 1, 12_000, 0),
    (0, 23_999, 12_000, 23_999),
    (0, 0, 15_600, 0),
    (7_800, 0, 15_600, 6_000),
    (15_599, 0, 15_600, 11_999),
    (15_600, 0, 15_600, 12_000),
    (15_601, 0, 15_600, 12_001),
    (19_800, 0, 15_600, 18_000),
    (23_999, 0, 15_600, 23_998),
    (0, 0, 8_400, 0),
    (4_200, 0, 8_400, 6_000),
    (8_399, 0, 8_400, 11_998),
    (8_400, 0, 8_400, 12_000),
    (8_401, 0, 8_400, 12_000),
    (12_000, 0, 8_400, 14_769),
    (23_999, 0, 8_400, 23_999),
    (0, 0, 2, 0),
    (1, 0, 2, 6_000),
    (2, 0, 2, 12_000),
    (23_999, 0, 2, 23_999),
    (0, 0, 24_000, 0),
    (12_000, 0, 24_000, 6_000),
    (23_999, 0, 24_000, 11_999),
    (0, 0, 23_998, 0),
    (23_997, 0, 23_998, 11_999),
    (23_998, 0, 23_998, 12_000),
    (23_999, 0, 23_998, 18_000),
    (12_345, 6_000, 0, 0),
    (12_345, 6_000, 1, 0),
    (12_345, 6_000, 12_001, 0),
];

/// Illegal day arcs beyond the table above share the zero contract.
const ILLEGAL_ARCS: [u16; 4] = [3, 23_999, 24_001, u16::MAX];

/// `(world_time, offset, season_offset, phase)` pins taken from the Go
/// `core.EffectiveDayPhaseAt` arithmetic: the summer and winter solstice
/// anchors, the equinox identity at the year wrap, a seed-offset point
/// whose arc moves between adjacent ticks, and the `u64`/`u32` extremes.
const EFFECTIVE_PHASE_AT_PINS: [(u64, u16, u32, u16); 19] = [
    (0, 0, 0, 0),
    (72_000, 0, 0, 0),
    (72_000, 7_800, 0, 6_000),
    (72_000, 13_000, 0, 10_000),
    (72_000, 15_600, 0, 12_000),
    (72_000, 23_999, 0, 23_998),
    (216_000, 0, 0, 0),
    (216_000, 4_200, 0, 6_000),
    (216_000, 8_399, 0, 11_998),
    (216_000, 8_400, 0, 12_000),
    (216_000, 23_999, 0, 23_999),
    (0, 0, 14_818, 0),
    (89, 0, 14_818, 81),
    (0, 23_999, 0, 23_999),
    (24_000, 0, 0, 0),
    (u64::MAX, 0, 0, 13_588),
    (u64::MAX, 23_999, u32::MAX, 15_088),
    (1, 0, 287_999, 1),
    (288_000, 6_000, 0, 6_000),
];

#[test]
fn day_arc_derivation_matches_go_pins() {
    for (year_phase, day_arc) in DAY_ARC_PINS {
        assert_eq!(
            day_arc_ticks(year_phase),
            day_arc,
            "day_arc_ticks({year_phase})"
        );
    }
    for (world_time, offset, day_arc, phase) in EFFECTIVE_PHASE_PINS {
        assert_eq!(
            effective_day_phase(world_time, offset, day_arc),
            phase,
            "effective_day_phase({world_time}, {offset}, {day_arc})"
        );
    }
    for day_arc in ILLEGAL_ARCS {
        assert_eq!(
            effective_day_phase(12_345, 6_000, day_arc),
            0,
            "effective_day_phase(12345, 6000, {day_arc})"
        );
    }
    for (world_time, offset, season_offset, phase) in EFFECTIVE_PHASE_AT_PINS {
        assert_eq!(
            effective_day_phase_at(world_time, offset, season_offset),
            phase,
            "effective_day_phase_at({world_time}, {offset}, {season_offset})"
        );
    }
    // The extra combined pin below exercises a winter arc reached
    // through a season offset rather than a solstice world time.
    assert_eq!(effective_day_phase_at(144_000, 12_000, 72_000), 14_769);
}
