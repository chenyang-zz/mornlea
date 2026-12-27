use super::*;

const SEASON_PINS: [(u64, u32, Season, u8); 17] = [
    (0, 0, Season::Spring, 0),
    (281, 0, Season::Spring, 0),
    (282, 0, Season::Spring, 1),
    (71_999, 0, Season::Spring, 255),
    (72_000, 0, Season::Summer, 0),
    (143_999, 0, Season::Summer, 255),
    (144_000, 0, Season::Autumn, 0),
    (216_000, 0, Season::Winter, 0),
    (287_999, 0, Season::Winter, 255),
    (288_000, 0, Season::Spring, 0),
    (0, 14_818, Season::Spring, 52),
    (88, 14_818, Season::Spring, 52),
    (89, 14_818, Season::Spring, 53),
    (0, 287_999, Season::Winter, 255),
    (1, 287_999, Season::Spring, 0),
    (u64::MAX, 0, Season::Summer, 140),
    (u64::MAX, u32::MAX, Season::Summer, 223),
];

#[test]
fn season_derivation_matches_go_pins() {
    for (world_time, offset, season, progress) in SEASON_PINS {
        assert_eq!(
            (
                season_at(world_time, offset),
                season_progress_at(world_time, offset)
            ),
            (season, progress),
            "world_time={world_time} season_offset={offset}"
        );
    }
}
