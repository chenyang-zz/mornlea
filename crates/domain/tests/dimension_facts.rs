use domain::{
    BedRuleTest, BlockId, Dimension, FogType, MAX_Y, MIN_Y, SECTION_SIZE, SECTIONS_PER_CHUNK,
    Skybox,
};

#[derive(Clone, Copy)]
struct ExpectedFacts {
    height: (i32, i32, i32),
    skylight: (bool, u8),
    skybox: Skybox,
    fog_type: FogType,
    allows_precipitation: bool,
    fast_lava: bool,
    coordinate_scale: f64,
    bed_rule: (BedRuleTest, BedRuleTest, bool),
}

#[test]
fn table_matches_each_dimensions_rules_and_invariants() {
    let cases = [
        (
            Dimension::OVERWORLD,
            ExpectedFacts {
                height: (-64, 320, 320),
                skylight: (true, 15),
                skybox: Skybox::Overworld,
                fog_type: FogType::Atmospheric,
                allows_precipitation: true,
                fast_lava: false,
                coordinate_scale: 1.0,
                bed_rule: (BedRuleTest::WhenDark, BedRuleTest::Always, false),
            },
        ),
        (
            Dimension::DEPTHS,
            ExpectedFacts {
                height: (-64, 320, 127),
                skylight: (false, 4),
                skybox: Skybox::None,
                fog_type: FogType::Enclosed,
                allows_precipitation: false,
                fast_lava: true,
                coordinate_scale: 8.0,
                bed_rule: (BedRuleTest::Never, BedRuleTest::Never, true),
            },
        ),
    ];
    for (dimension, expected) in cases {
        let facts = dimension.facts();
        let height = facts.height();
        let skylight = facts.skylight();
        let bed = facts.bed_rule();
        assert_eq!(
            (height.min_y(), height.max_y(), height.logical_cap_y()),
            expected.height,
            "{dimension:?} height"
        );
        assert_eq!(
            (skylight.has_skylight(), skylight.light_level()),
            expected.skylight,
            "{dimension:?} skylight"
        );
        assert_eq!(facts.skybox(), expected.skybox, "{dimension:?} skybox");
        assert_eq!(facts.fog_type(), expected.fog_type, "{dimension:?} fog");
        assert_eq!(
            facts.allows_precipitation(),
            expected.allows_precipitation,
            "{dimension:?} precipitation"
        );
        assert_eq!(
            facts.fast_lava(),
            expected.fast_lava,
            "{dimension:?} fast lava"
        );
        assert_eq!(
            facts.coordinate_scale(),
            expected.coordinate_scale,
            "{dimension:?} coordinate scale"
        );
        assert_eq!(
            (bed.can_sleep(), bed.can_set_spawn(), bed.destroy_on_use()),
            expected.bed_rule,
            "{dimension:?} bed rule"
        );
        assert_eq!(
            facts.infiniburn_blocks(),
            &[BlockId::Netherrack],
            "{dimension:?} infiniburn"
        );
        assert!(facts.is_infiniburn(BlockId::Netherrack));
        assert!(!facts.is_infiniburn(BlockId::Stone));
        assert!(!facts.is_infiniburn(BlockId::SoulSoil));

        assert_eq!((height.min_y(), height.max_y()), (MIN_Y, MAX_Y));
        assert_eq!(height.max_y() - height.min_y(), 24 * 16);
        assert_eq!(
            (height.max_y() - height.min_y()) as usize,
            SECTIONS_PER_CHUNK * SECTION_SIZE as usize
        );
        assert!(height.min_y() < height.logical_cap_y());
        assert!(height.logical_cap_y() <= height.max_y());
        assert!(skylight.light_level() <= 15);
        assert!(facts.coordinate_scale().is_finite() && facts.coordinate_scale() > 0.0);
        if facts.skybox() != Skybox::None {
            assert!(
                skylight.has_skylight(),
                "{dimension:?} skybox needs skylight"
            );
        }
        if facts.allows_precipitation() {
            assert!(
                skylight.has_skylight(),
                "{dimension:?} precipitation needs skylight"
            );
        }
        if bed.destroy_on_use() {
            assert_eq!(bed.can_sleep(), BedRuleTest::Never);
            assert_eq!(bed.can_set_spawn(), BedRuleTest::Never);
        }
    }
}

#[test]
fn height_boundaries_and_bed_rule_predicates_follow_the_table() {
    let overworld = Dimension::OVERWORLD.facts().height();
    let depths = Dimension::DEPTHS.facts().height();
    for height in [overworld, depths] {
        let min = height.min_y();
        let max = height.max_y();
        let cap = height.logical_cap_y();
        assert!(!height.contains(min - 1));
        assert!(height.contains(min));
        assert!(height.contains(max - 1));
        assert!(!height.contains(max));
        assert!(!height.contains_logical(min - 1));
        assert!(height.contains_logical(min));
        assert!(height.contains_logical(cap - 1));
        assert!(!height.contains_logical(cap));
    }
    assert_eq!(overworld.logical_cap_y(), overworld.max_y());
    assert!(depths.contains(depths.logical_cap_y()));
    assert!(!depths.contains_logical(depths.logical_cap_y()));

    let cases = [
        (BedRuleTest::Always, false, true),
        (BedRuleTest::Always, true, true),
        (BedRuleTest::WhenDark, false, false),
        (BedRuleTest::WhenDark, true, true),
        (BedRuleTest::Never, false, false),
        (BedRuleTest::Never, true, false),
    ];
    for (rule, dark_outside, allows) in cases {
        assert_eq!(
            rule.allows(dark_outside),
            allows,
            "{rule:?} dark_outside={dark_outside}"
        );
    }
}
