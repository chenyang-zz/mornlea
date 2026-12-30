use super::{ClientError, registered_label, registered_label_text};
use crate::presentation::{BoundedText, TextKind};
use domain::blocks::{
    ACACIA_LOG, ALLIUM, ANVIL, AZURE_BLUET, Axis, BARREL, BASALT, BIRCH_LEAVES, BIRCH_PLANKS,
    BIRCH_SAPLING, BLOCK_ID_MAX, BLUE_ICE, BLUE_ORCHID, BOOKSHELF, BROWN_MUSHROOM, BedPart,
    BlockState, CACTUS, CHIPPED_ANVIL, COAL_BLOCK, COMPOSTER, COPPER_BLOCK, CORNFLOWER,
    CRYING_OBSIDIAN, ChestType, DAMAGED_ANVIL, DANDELION, DIAMOND_BLOCK, DRAGON_EGG, DoorHalf,
    DoorHinge, DripstoneThickness, DyeColor, ENCHANTING_TABLE, FERN, FIRE, GLOWSTONE, GOLD_BLOCK,
    HorizontalFacing, JACK_O_LANTERN, JUNGLE_LEAVES, JUNGLE_LOG, LANTERN, LAPIS_BLOCK,
    LARGE_FERN_LOWER, LARGE_FERN_UPPER, LAVA_FALLING, LAVA_LEVEL_7, LAVA_SOURCE,
    LILY_OF_THE_VALLEY, MAGMA_BLOCK, MELON, NETHERRACK, OAK_SIGN, OAK_WALL_SIGN, OBSIDIAN,
    OXEYE_DAISY, POINTED_DRIPSTONE, POPPY, PUMPKIN, RED_MUSHROOM, RED_SAND, REDSTONE_BLOCK,
    REDSTONE_LAMP, REDSTONE_TORCH, SANDSTONE, SEA_LANTERN, SHROOMLIGHT, SOUL_CAMPFIRE, SOUL_FIRE,
    SOUL_LANTERN, SOUL_SOIL, SOUL_TORCH, SPRUCE_LOG, SPRUCE_PLANKS, SUGAR_CANE, TALL_GRASS_LOWER,
    TALL_GRASS_UPPER, TNT, TorchMount, VerticalDirection, WHITE_CONCRETE, WHITE_CONCRETE_POWDER,
    WoodSpecies,
};

#[test]
fn registered_label_matches_legacy_and_extended_block_states() {
    let expected: [(u16, &str); 46] = [
        (0, "空气"),
        (2, "石头"),
        (4, "草方块"),
        (9, "熔炉"),
        (11, "箱子"),
        (27, "水源"),
        (45, "工作台"),
        (62, "木门下半_南关"),
        (76, "床尾_南"),
        (89, "橡树树苗"),
        (90, "岩浆源"),
        (91, "深板岩"),
        (93, "铜矿石"),
        (97, "钻石矿石"),
        (104, "深层钻石矿石"),
        (BlockState::oak_log(Axis::X).id(), "橡木原木"),
        (
            BlockState::furnace(HorizontalFacing::South, false).id(),
            "熔炉",
        ),
        (
            BlockState::furnace(HorizontalFacing::South, true).id(),
            "燃烧中的熔炉",
        ),
        (
            BlockState::chest(HorizontalFacing::East, ChestType::Left).id(),
            "箱子",
        ),
        (BlockState::leaves(7, true).unwrap().id(), "树叶"),
        (
            BlockState::door(
                HorizontalFacing::West,
                DoorHalf::Lower,
                DoorHinge::Right,
                true,
            )
            .id(),
            "木门下半",
        ),
        (
            BlockState::door(
                HorizontalFacing::West,
                DoorHalf::Upper,
                DoorHinge::Right,
                true,
            )
            .id(),
            "木门上半",
        ),
        (
            BlockState::wood_log(WoodSpecies::Birch, Axis::Z).id(),
            "白桦原木",
        ),
        (SPRUCE_LOG, "云杉原木"),
        (JUNGLE_LOG, "丛林原木"),
        (ACACIA_LOG, "金合欢原木"),
        (BIRCH_PLANKS, "白桦木板"),
        (SPRUCE_PLANKS, "云杉木板"),
        (BIRCH_LEAVES, "白桦树叶"),
        (JUNGLE_LEAVES, "丛林树叶"),
        (BIRCH_SAPLING, "白桦树苗"),
        (DANDELION, "蒲公英"),
        (POPPY, "虞美人"),
        (BLUE_ORCHID, "兰花"),
        (ALLIUM, "绒球葱"),
        (AZURE_BLUET, "蓝花美耳草"),
        (OXEYE_DAISY, "滨菊"),
        (CORNFLOWER, "矢车菊"),
        (LILY_OF_THE_VALLEY, "铃兰"),
        (FERN, "蕨"),
        (TALL_GRASS_LOWER, "高草丛"),
        (TALL_GRASS_UPPER, "高草丛"),
        (LARGE_FERN_LOWER, "大型蕨"),
        (LARGE_FERN_UPPER, "大型蕨"),
        (SUGAR_CANE, "甘蔗"),
        (CACTUS, "仙人掌"),
    ];
    for (id, label) in expected {
        assert_eq!(registered_label(id), Some(label), "id {id} label");
    }
    for (id, label) in [
        (BROWN_MUSHROOM, "棕色蘑菇"),
        (RED_MUSHROOM, "红色蘑菇"),
        (PUMPKIN, "南瓜"),
        (MELON, "西瓜"),
        (LAVA_SOURCE, "岩浆源"),
        (LAVA_FALLING, "岩浆"),
        (LAVA_LEVEL_7, "岩浆"),
        (OBSIDIAN, "黑曜石"),
        (BASALT, "玄武岩"),
        (BlockState::basalt(Axis::X).id(), "玄武岩"),
        (BlockState::basalt(Axis::Z).id(), "玄武岩"),
        (SOUL_SOIL, "灵魂土"),
        (BLUE_ICE, "蓝冰"),
        (FIRE, "火焰"),
        (BlockState::fire(15).unwrap().id(), "火焰"),
        (SOUL_FIRE, "灵魂火"),
        (NETHERRACK, "下界岩"),
        (SANDSTONE, "砂岩"),
        (COAL_BLOCK, "煤炭块"),
        (COPPER_BLOCK, "铜块"),
        (GOLD_BLOCK, "金块"),
        (REDSTONE_BLOCK, "红石块"),
        (LAPIS_BLOCK, "青金石块"),
        (DIAMOND_BLOCK, "钻石块"),
        (GLOWSTONE, "萤石"),
        (ENCHANTING_TABLE, "附魔台"),
        (BOOKSHELF, "书架"),
        (LANTERN, "灯笼"),
        (
            BlockState::campfire(HorizontalFacing::North, true, false, false).id(),
            "营火",
        ),
        (
            BlockState::campfire(HorizontalFacing::North, false, false, false).id(),
            "熄灭的营火",
        ),
        (DyeColor::Orange.wool_block().default_state_id(), "橙色羊毛"),
        (DyeColor::Black.wool_block().default_state_id(), "黑色羊毛"),
        (
            BlockState::bed_of(DyeColor::Cyan, BedPart::Head, HorizontalFacing::West).id(),
            "青色床",
        ),
        (ANVIL, "铁砧"),
        (CHIPPED_ANVIL, "开裂的铁砧"),
        (DAMAGED_ANVIL, "损坏的铁砧"),
        (BARREL, "木桶"),
        (COMPOSTER, "堆肥桶"),
        (OAK_SIGN, "橡木告示牌"),
        (OAK_WALL_SIGN, "墙上的橡木告示牌"),
        (RED_SAND, "红沙"),
        (WHITE_CONCRETE_POWDER, "白色混凝土粉末"),
        (WHITE_CONCRETE, "白色混凝土"),
        (DRAGON_EGG, "龙蛋"),
        (POINTED_DRIPSTONE, "滴水石锥"),
        (
            BlockState::pointed_dripstone(VerticalDirection::Down, DripstoneThickness::Tip, true)
                .id(),
            "滴水石锥",
        ),
        (TNT, "TNT"),
        (REDSTONE_TORCH, "红石火把"),
        (
            BlockState::redstone_torch(TorchMount::WallPosX, false).id(),
            "熄灭的红石火把",
        ),
        (SEA_LANTERN, "海晶灯"),
        (JACK_O_LANTERN, "南瓜灯"),
        (SOUL_TORCH, "灵魂火把"),
        (SOUL_LANTERN, "灵魂灯笼"),
        (SOUL_CAMPFIRE, "灵魂营火"),
        (
            BlockState::soul_campfire(HorizontalFacing::South, false, false, false).id(),
            "熄灭的灵魂营火",
        ),
        (REDSTONE_LAMP, "红石灯"),
        (BlockState::redstone_lamp(true).id(), "点亮的红石灯"),
        (SHROOMLIGHT, "菌光体"),
        (MAGMA_BLOCK, "岩浆块"),
        (CRYING_OBSIDIAN, "哭泣的黑曜石"),
    ] {
        assert_eq!(registered_label(id), Some(label), "id {id} label");
    }
    for id in 0..BLOCK_ID_MAX {
        let label = registered_label(id).expect("registered block label");
        assert!(label.len() <= 64, "id {id} label exceeds 64 bytes");
        let checked = registered_label_text(id)
            .expect("registered id checks")
            .expect("label");
        assert_eq!(checked.as_str(), label, "id {id}");
        assert_eq!(checked.kind(), &TextKind::Target);
    }
}

#[test]
fn registered_label_unknown_ids_are_absent() {
    assert_eq!(registered_label(BLOCK_ID_MAX), None);
    assert_eq!(registered_label(BLOCK_ID_MAX + 1), None);
    assert_eq!(registered_label(u16::MAX), None);
    assert_eq!(registered_label_text(BLOCK_ID_MAX), Ok(None));
    assert_eq!(registered_label_text(u16::MAX), Ok(None));
    let checked = registered_label_text(2)
        .expect("registered id checks")
        .expect("label");
    assert_eq!(checked.as_str(), "石头");
    assert_eq!(checked.kind(), &TextKind::Target);
}

#[test]
fn bounded_text_target_rejects_overlong_label() {
    assert!(registered_label(2).expect("registered").len() <= 64);
    let overlong = "x".repeat(65);
    assert_eq!(
        BoundedText::try_new(overlong, TextKind::Target),
        Err(ClientError::InvalidInput)
    );
    assert!(BoundedText::try_new("x".repeat(64), TextKind::Target).is_ok());
}
