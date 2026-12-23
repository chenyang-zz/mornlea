//! Face sturdiness, attachment support, and random-tick classification for registered blocks.

use domain::blocks::{
    AIR, BARRIER, BED_FOOT_SOUTH, BED_HEAD_EAST, BLOCK_ID_MAX, CARROT_FIRST, CARROT_MATURE, DIRT,
    DOOR_LOWER_FIRST, DOOR_LOWER_LAST, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, GLASS, GRASS,
    GRAVEL, LEAVES, OAK_LOG, POTATO_FIRST, POTATO_MATURE, SAND, SAPLING, SHORT_GRASS, SNOW_BLOCK,
    SNOW_LAYER_1, SNOW_LAYER_4, STONE, TORCH_STANDING, TORCH_WALL_NEG_X, TORCH_WALL_NEG_Z,
    TORCH_WALL_POS_X, TORCH_WALL_POS_Z, WATER_FALLING, WATER_LEVEL_7, WATER_SOURCE, WHEAT_FIRST,
    WHEAT_MATURE,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportFace {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

impl SupportFace {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Self::Down => (0, -1, 0),
            Self::Up => (0, 1, 0),
            Self::North => (0, 0, -1),
            Self::South => (0, 0, 1),
            Self::West => (-1, 0, 0),
            Self::East => (1, 0, 0),
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupportType {
    Full,
    Center,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnowSupport {
    Ground,
    Canopy,
}

/// Outer face occupied by a lower door's 3/16 slab, matching `ray_shapes::door_lower_box`.
const fn door_lower_sturdy_face(block: u16) -> SupportFace {
    let index = block - DOOR_LOWER_FIRST;
    match (index / 2, index % 2 == 1) {
        (0, false) | (1, true) => SupportFace::South,
        (1, false) | (2, true) => SupportFace::West,
        (2, false) | (3, true) => SupportFace::North,
        _ => SupportFace::East,
    }
}

/// Reports whether `block` provides `kind` support on `face`.
/// `below` is queried lazily only for `DOOR_UPPER`.
pub fn is_face_sturdy(
    block: u16,
    below: impl FnOnce() -> Option<u16>,
    face: SupportFace,
    kind: SupportType,
) -> bool {
    let _ = kind;
    if block >= BLOCK_ID_MAX {
        return false;
    }
    match block {
        AIR
        | LEAVES
        | WATER_SOURCE..=WATER_LEVEL_7
        | WHEAT_FIRST..=WHEAT_MATURE
        | POTATO_FIRST..=POTATO_MATURE
        | CARROT_FIRST..=CARROT_MATURE
        | TORCH_STANDING..=TORCH_WALL_NEG_Z
        | SHORT_GRASS
        | SNOW_LAYER_1..=SNOW_LAYER_4
        | SAPLING => false,
        FARMLAND_DRY..=FARMLAND_WET | BED_FOOT_SOUTH..=BED_HEAD_EAST => {
            matches!(face, SupportFace::Down)
        }
        DOOR_LOWER_FIRST..=DOOR_LOWER_LAST => door_lower_sturdy_face(block) == face,
        DOOR_UPPER => match below() {
            Some(lower) if (DOOR_LOWER_FIRST..=DOOR_LOWER_LAST).contains(&lower) => {
                door_lower_sturdy_face(lower) == face
            }
            _ => false,
        },
        _ => true,
    }
}

/// Returns `(support_offset, required_support_face, support_type)` for a torch block.
pub const fn torch_attachment(block: u16) -> Option<((i32, i32, i32), SupportFace, SupportType)> {
    match block {
        TORCH_STANDING => Some(((0, -1, 0), SupportFace::Up, SupportType::Center)),
        TORCH_WALL_POS_X => Some(((-1, 0, 0), SupportFace::East, SupportType::Full)),
        TORCH_WALL_NEG_X => Some(((1, 0, 0), SupportFace::West, SupportType::Full)),
        TORCH_WALL_POS_Z => Some(((0, 0, -1), SupportFace::South, SupportType::Full)),
        TORCH_WALL_NEG_Z => Some(((0, 0, 1), SupportFace::North, SupportType::Full)),
        _ => None,
    }
}

pub const fn snow_support(block: u16) -> Option<SnowSupport> {
    match block {
        GRASS | DIRT | STONE | SAND | GRAVEL | SNOW_BLOCK => Some(SnowSupport::Ground),
        OAK_LOG | LEAVES => Some(SnowSupport::Canopy),
        _ => None,
    }
}

pub const fn is_snow_ground_block(block: u16) -> bool {
    matches!(snow_support(block), Some(SnowSupport::Ground))
}

pub const fn is_snow_canopy_block(block: u16) -> bool {
    matches!(snow_support(block), Some(SnowSupport::Canopy))
}

pub const fn supports_crop(below: u16) -> bool {
    matches!(below, FARMLAND_DRY | FARMLAND_WET)
}

pub const fn supports_sapling(below: u16) -> bool {
    matches!(below, DIRT | GRASS)
}

pub const fn supports_short_grass(below: u16) -> bool {
    below == GRASS
}

/// Reports whether farmland survives with `above` directly overhead.
pub const fn farmland_survives_under(above: u16) -> bool {
    matches!(
        above,
        AIR | WATER_SOURCE..=WATER_LEVEL_7
            | WHEAT_FIRST..=WHEAT_MATURE
            | POTATO_FIRST..=POTATO_MATURE
            | CARROT_FIRST..=CARROT_MATURE
            | TORCH_STANDING..=TORCH_WALL_NEG_Z
            | SHORT_GRASS
            | SNOW_LAYER_1..=SNOW_LAYER_4
            | SAPLING
    )
}

/// Reports whether a grass block can stay alive beneath `above`.
pub const fn grass_survives_under(above: u16) -> bool {
    matches!(
        above,
        AIR | BARRIER
            | LEAVES
            | GLASS
            | WATER_FALLING..=WATER_LEVEL_7
            | FARMLAND_DRY..=FARMLAND_WET
            | WHEAT_FIRST..=WHEAT_MATURE
            | POTATO_FIRST..=POTATO_MATURE
            | CARROT_FIRST..=CARROT_MATURE
            | DOOR_LOWER_FIRST..=DOOR_UPPER
            | TORCH_STANDING..=TORCH_WALL_NEG_Z
            | BED_FOOT_SOUTH..=BED_HEAD_EAST
            | SHORT_GRASS
            | SNOW_LAYER_1..=SNOW_LAYER_4
            | SAPLING
    )
}

/// Reports whether `block` participates in core random block ticks.
pub const fn is_core_random_tick_block(block: u16) -> bool {
    matches!(
        block,
        GRASS
            | FARMLAND_DRY..=FARMLAND_WET
            | WHEAT_FIRST..=WHEAT_MATURE
            | POTATO_FIRST..=POTATO_MATURE
            | CARROT_FIRST..=CARROT_MATURE
            | SAPLING
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ray_shapes::door_lower_box;
    use domain::blocks::WORKBENCH;
    use std::cell::Cell;

    #[test]
    fn support_face_offsets_and_opposites_are_involutions() {
        for face in SupportFace::ALL {
            let opp = face.opposite();
            assert_eq!(opp.opposite(), face);
            let (x, y, z) = face.offset();
            let (ox, oy, oz) = opp.offset();
            assert_eq!((x + ox, y + oy, z + oz), (0, 0, 0));
        }
    }

    #[test]
    fn face_sturdiness_covers_all_registered_blocks_and_unregistered_sentinel() {
        let called = Cell::new(false);
        for id in 0..=BLOCK_ID_MAX {
            for face in SupportFace::ALL {
                for kind in [SupportType::Full, SupportType::Center] {
                    called.set(false);
                    let sturdy = is_face_sturdy(
                        id,
                        || {
                            called.set(true);
                            Some(DOOR_LOWER_FIRST)
                        },
                        face,
                        kind,
                    );
                    if id != DOOR_UPPER {
                        assert!(!called.get(), "unexpected below query for block {id}");
                    }
                    let expected = match id {
                        BLOCK_ID_MAX => false,
                        AIR
                        | LEAVES
                        | WATER_SOURCE..=WATER_LEVEL_7
                        | WHEAT_FIRST..=WHEAT_MATURE
                        | POTATO_FIRST..=POTATO_MATURE
                        | CARROT_FIRST..=CARROT_MATURE
                        | TORCH_STANDING..=TORCH_WALL_NEG_Z
                        | SHORT_GRASS
                        | SNOW_LAYER_1..=SNOW_LAYER_4
                        | SAPLING => false,
                        FARMLAND_DRY..=FARMLAND_WET | BED_FOOT_SOUTH..=BED_HEAD_EAST => {
                            face == SupportFace::Down
                        }
                        DOOR_LOWER_FIRST..=DOOR_LOWER_LAST => {
                            let expected_face = match id {
                                62 | 65 => SupportFace::South,
                                64 | 67 => SupportFace::West,
                                66 | 69 => SupportFace::North,
                                68 | 63 => SupportFace::East,
                                _ => unreachable!(),
                            };
                            face == expected_face
                        }
                        DOOR_UPPER => face == SupportFace::South,
                        _ => true,
                    };
                    assert_eq!(sturdy, expected, "block {id} face {face:?} kind {kind:?}");
                }
            }
        }
    }

    #[test]
    fn door_lower_and_upper_sturdiness_match_slab_geometry() {
        for lower in DOOR_LOWER_FIRST..=DOOR_LOWER_LAST {
            let b = door_lower_box(lower);
            for face in SupportFace::ALL {
                let covers_face = match face {
                    SupportFace::Down => {
                        b.min[1] == 0.0
                            && b.min[0] == 0.0
                            && b.max[0] == 1.0
                            && b.min[2] == 0.0
                            && b.max[2] == 1.0
                    }
                    SupportFace::Up => {
                        b.max[1] == 1.0
                            && b.min[0] == 0.0
                            && b.max[0] == 1.0
                            && b.min[2] == 0.0
                            && b.max[2] == 1.0
                    }
                    SupportFace::North => {
                        b.min[2] == 0.0
                            && b.min[0] == 0.0
                            && b.max[0] == 1.0
                            && b.min[1] == 0.0
                            && b.max[1] == 1.0
                    }
                    SupportFace::South => {
                        b.max[2] == 1.0
                            && b.min[0] == 0.0
                            && b.max[0] == 1.0
                            && b.min[1] == 0.0
                            && b.max[1] == 1.0
                    }
                    SupportFace::West => {
                        b.min[0] == 0.0
                            && b.min[2] == 0.0
                            && b.max[2] == 1.0
                            && b.min[1] == 0.0
                            && b.max[1] == 1.0
                    }
                    SupportFace::East => {
                        b.max[0] == 1.0
                            && b.min[2] == 0.0
                            && b.max[2] == 1.0
                            && b.min[1] == 0.0
                            && b.max[1] == 1.0
                    }
                };
                assert_eq!(
                    is_face_sturdy(lower, || None, face, SupportType::Full),
                    covers_face,
                    "lower {lower} face {face:?}"
                );
                assert_eq!(
                    is_face_sturdy(DOOR_UPPER, || Some(lower), face, SupportType::Full),
                    covers_face,
                    "upper over {lower} face {face:?}"
                );
            }
        }
        for face in SupportFace::ALL {
            assert!(!is_face_sturdy(
                DOOR_UPPER,
                || None,
                face,
                SupportType::Full
            ));
            assert!(!is_face_sturdy(
                DOOR_UPPER,
                || Some(STONE),
                face,
                SupportType::Full
            ));
        }
    }

    #[test]
    fn torch_attachment_and_survival_predicates_match_table() {
        for id in 0..=BLOCK_ID_MAX {
            if let Some((offset, face, kind)) = torch_attachment(id) {
                assert_eq!(offset, face.opposite().offset(), "torch {id}");
                let expected_kind = if id == TORCH_STANDING {
                    SupportType::Center
                } else {
                    SupportType::Full
                };
                assert_eq!(kind, expected_kind, "torch {id}");
            } else {
                assert!(!(TORCH_STANDING..=TORCH_WALL_NEG_Z).contains(&id));
            }
            assert_eq!(
                is_snow_ground_block(id),
                matches!(id, GRASS | DIRT | STONE | SAND | GRAVEL | SNOW_BLOCK),
                "snow ground {id}"
            );
            assert_eq!(
                is_snow_canopy_block(id),
                matches!(id, OAK_LOG | LEAVES),
                "snow canopy {id}"
            );
            assert_eq!(supports_crop(id), matches!(id, FARMLAND_DRY | FARMLAND_WET));
            assert_eq!(supports_sapling(id), matches!(id, DIRT | GRASS));
            assert_eq!(supports_short_grass(id), id == GRASS);
            assert_eq!(
                farmland_survives_under(id),
                matches!(
                    id,
                    AIR | WATER_SOURCE..=WATER_LEVEL_7
                        | WHEAT_FIRST..=WHEAT_MATURE
                        | POTATO_FIRST..=POTATO_MATURE
                        | CARROT_FIRST..=CARROT_MATURE
                        | TORCH_STANDING..=TORCH_WALL_NEG_Z
                        | SHORT_GRASS
                        | SNOW_LAYER_1..=SNOW_LAYER_4
                        | SAPLING
                ),
                "farmland survives under {id}"
            );
            let expected_grass_alive = match id {
                BLOCK_ID_MAX | WATER_SOURCE | WORKBENCH => false,
                2..=18 | 21..=26 => false,
                _ => true,
            };
            assert_eq!(
                grass_survives_under(id),
                expected_grass_alive,
                "grass survives under {id}"
            );
            assert_eq!(
                is_core_random_tick_block(id),
                matches!(
                    id,
                    GRASS
                        | FARMLAND_DRY..=FARMLAND_WET
                        | WHEAT_FIRST..=WHEAT_MATURE
                        | POTATO_FIRST..=POTATO_MATURE
                        | CARROT_FIRST..=CARROT_MATURE
                        | SAPLING
                ),
                "core random tick {id}"
            );
        }
        assert!(!is_core_random_tick_block(DIRT));
        assert!(is_face_sturdy(
            GLASS,
            || None,
            SupportFace::Up,
            SupportType::Full
        ));
        assert!(!is_face_sturdy(
            LEAVES,
            || None,
            SupportFace::Up,
            SupportType::Center
        ));
    }
}
