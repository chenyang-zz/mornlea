use domain::{
    ChunkPos, ContainerKind, ContainerRef, DomainError, DropId, DyeColor, ItemStack, WoodSpecies,
    durability_max, fuel_burn_ticks, is_bed, is_furnace_fuel, is_log, is_planks,
    is_smelting_product, is_wool, item_stack_limit, smelting_output,
};

const ITEM_ID_MAX: u16 = 256;

fn go_item_stack_limit(item: u16) -> Option<u8> {
    match item {
        1..=9
        | 14..=29
        | 34..=46
        | 53
        | 54
        | 57
        | 63
        | 64
        | 72..=126
        | 128..=183
        | 185..=190
        | 192..=204
        | 255 => Some(64),
        10..=13 | 30..=33 | 47..=52 | 55 | 56 | 58..=62 | 65..=71 | 127 | 191 | 205..=254 => {
            Some(1)
        }
        184 => Some(16),
        _ => None,
    }
}

fn go_durability_max(item: u16) -> Option<u16> {
    match item {
        47 | 205..=208 => Some(59),
        10 | 30 | 48 | 66 | 213 => Some(131),
        11 | 31 | 49 | 67 | 215 => Some(250),
        217..=221 => Some(32),
        227..=231 => Some(1561),
        58 | 241 => Some(165),
        59 | 242 => Some(240),
        60 | 243 => Some(225),
        61 | 244 => Some(195),
        237 => Some(55),
        238 => Some(80),
        239 => Some(75),
        240 => Some(65),
        245 => Some(77),
        246 => Some(112),
        247 => Some(105),
        248 => Some(91),
        249 => Some(363),
        250 => Some(528),
        251 => Some(495),
        252 => Some(429),
        62 => Some(384),
        70 => Some(238),
        191 => Some(64),
        253 => Some(336),
        _ => None,
    }
}

fn go_smelting_output(item: u16) -> Option<u16> {
    match item {
        1 => Some(17),
        6 => Some(7),
        16 => Some(1),
        18 => Some(23),
        27 => Some(24),
        53 => Some(54),
        75 => Some(74),
        76 => Some(77),
        78 => Some(79),
        _ => None,
    }
}

fn go_smelting_product(item: u16) -> bool {
    matches!(item, 1 | 7 | 17 | 23 | 24 | 54 | 74 | 77 | 79)
}

fn registered_items() -> impl Iterator<Item = u16> {
    (0..ITEM_ID_MAX).filter(|item| *item != 0)
}

#[test]
fn items_locations_item_tables_match_the_go_source_for_every_id() {
    for item in 0..=ITEM_ID_MAX {
        assert_eq!(
            item_stack_limit(item),
            go_item_stack_limit(item),
            "stack limit for item {item} does not match the Go table"
        );
        assert_eq!(
            durability_max(item),
            go_durability_max(item),
            "durability maximum for item {item} does not match the Go table"
        );
        assert_eq!(
            smelting_output(item),
            go_smelting_output(item),
            "smelting output for item {item} does not match the Go table"
        );
        assert_eq!(
            is_smelting_product(item),
            go_smelting_product(item),
            "smelting product membership for item {item} does not match the Go table"
        );
    }

    assert_eq!(ITEM_ID_MAX, domain::items::ITEM_ID_MAX);
    assert_eq!(item_stack_limit(ITEM_ID_MAX), None);
    assert_eq!(item_stack_limit(ITEM_ID_MAX + 1), None);
    assert_eq!(registered_items().count(), 255);
    assert!(registered_items().all(|item| item_stack_limit(item).is_some()));
}

#[test]
fn items_locations_wood_species_fuels_and_item_predicates() {
    for species in WoodSpecies::ALL {
        assert_eq!(fuel_burn_ticks(species.log_item()), Some(300));
        assert_eq!(fuel_burn_ticks(species.planks_item()), Some(300));
        assert_eq!(fuel_burn_ticks(species.sapling_item()), Some(100));
        assert!(is_furnace_fuel(species.log_item()));
        assert!(is_furnace_fuel(species.planks_item()));
        assert!(is_furnace_fuel(species.sapling_item()));
        assert!(!is_furnace_fuel(species.leaves_item()));
    }

    let expected_logs: Vec<u16> = vec![
        domain::items::ITEM_OAK_LOG,
        domain::items::ITEM_BIRCH_LOG,
        domain::items::ITEM_SPRUCE_LOG,
        domain::items::ITEM_JUNGLE_LOG,
        domain::items::ITEM_ACACIA_LOG,
    ];
    let expected_planks: Vec<u16> = vec![
        domain::items::ITEM_OAK_PLANKS,
        domain::items::ITEM_BIRCH_PLANKS,
        domain::items::ITEM_SPRUCE_PLANKS,
        domain::items::ITEM_JUNGLE_PLANKS,
        domain::items::ITEM_ACACIA_PLANKS,
    ];
    for item in 0..=ITEM_ID_MAX {
        assert_eq!(is_log(item), expected_logs.contains(&item), "item {item}");
        assert_eq!(
            is_planks(item),
            expected_planks.contains(&item),
            "item {item}"
        );
    }
    assert!(!is_furnace_fuel(domain::items::ITEM_MELON_SLICE));
    assert!(!is_furnace_fuel(domain::items::ITEM_DANDELION));
    assert!(!is_furnace_fuel(domain::items::ITEM_APPLE));
    assert_eq!(smelting_output(domain::items::ITEM_APPLE), None);
    assert!(!is_smelting_product(domain::items::ITEM_APPLE));
    assert!(!is_furnace_fuel(domain::items::ITEM_FLINT_AND_STEEL));
    assert_eq!(smelting_output(domain::items::ITEM_FLINT_AND_STEEL), None);
    assert!(!is_smelting_product(domain::items::ITEM_FLINT_AND_STEEL));
    assert_eq!(
        item_stack_limit(domain::items::ITEM_FLINT_AND_STEEL),
        Some(1)
    );
    assert_eq!(
        durability_max(domain::items::ITEM_FLINT_AND_STEEL),
        Some(64)
    );
    assert!(domain::is_repairable(domain::items::ITEM_FLINT_AND_STEEL));
    assert!(!is_furnace_fuel(domain::items::ITEM_NETHERRACK));
    assert_eq!(smelting_output(domain::items::ITEM_NETHERRACK), None);
    assert!(!is_smelting_product(domain::items::ITEM_NETHERRACK));
    assert_eq!(item_stack_limit(domain::items::ITEM_NETHERRACK), Some(64));
    assert_eq!(durability_max(domain::items::ITEM_NETHERRACK), None);
    assert!(!domain::is_repairable(domain::items::ITEM_NETHERRACK));
    for item in [
        domain::items::ITEM_TNT,
        domain::items::ITEM_GUNPOWDER,
        domain::items::ITEM_REDSTONE_TORCH,
        domain::items::ITEM_SEA_LANTERN,
        domain::items::ITEM_JACK_O_LANTERN,
        domain::items::ITEM_SOUL_TORCH,
        domain::items::ITEM_SOUL_LANTERN,
        domain::items::ITEM_SOUL_CAMPFIRE,
        domain::items::ITEM_REDSTONE_LAMP,
        domain::items::ITEM_SHROOMLIGHT,
        domain::items::ITEM_MAGMA_BLOCK,
        domain::items::ITEM_CRYING_OBSIDIAN,
    ] {
        assert!(!is_furnace_fuel(item));
        assert_eq!(smelting_output(item), None);
        assert!(!is_smelting_product(item));
        assert_eq!(item_stack_limit(item), Some(64));
        assert_eq!(durability_max(item), None);
        assert!(!domain::is_repairable(item));
    }
    assert_eq!(fuel_burn_ticks(domain::items::ITEM_BOOKSHELF), Some(300));
    assert_eq!(fuel_burn_ticks(domain::items::ITEM_BARREL), Some(300));
    assert_eq!(fuel_burn_ticks(domain::items::ITEM_COMPOSTER), Some(300));
    assert_eq!(fuel_burn_ticks(domain::items::ITEM_OAK_SIGN), Some(200));
    assert_eq!(item_stack_limit(domain::items::ITEM_OAK_SIGN), Some(16));
    for color in DyeColor::ALL {
        assert!(is_wool(color.wool_item()));
        assert!(!is_bed(color.wool_item()));
        assert!(is_bed(color.bed_item()));
        assert!(!is_wool(color.bed_item()));
        assert_eq!(fuel_burn_ticks(color.wool_item()), Some(100));
    }
}

#[test]
fn items_locations_smelting_product_set_is_the_smelting_output_range() {
    let mut products: Vec<u16> = (0..ITEM_ID_MAX)
        .filter(|item| is_smelting_product(*item))
        .collect();
    products.sort_unstable();
    assert_eq!(products, vec![1, 7, 17, 23, 24, 54, 74, 77, 79]);

    for product in products {
        let inputs: Vec<u16> = (0..ITEM_ID_MAX)
            .filter(|item| smelting_output(*item) == Some(product))
            .collect();
        assert_eq!(
            inputs.len(),
            1,
            "product {product} has {} inputs",
            inputs.len()
        );
    }
}

#[test]
fn items_locations_item_stack_empty_is_exactly_the_zero_triple() {
    assert_eq!(ItemStack::EMPTY.item(), 0);
    assert_eq!(ItemStack::EMPTY.count(), 0);
    assert_eq!(ItemStack::EMPTY.durability(), 0);
    assert_eq!(
        ItemStack::try_new(0, 0, 0),
        Ok(ItemStack::EMPTY),
        "the Go rule accepts the empty slot value, so the empty stack must be constructible"
    );

    assert_eq!(
        ItemStack::try_new(0, 1, 0),
        Err(DomainError::InvalidCount),
        "a nonzero count on the absent item is a count rejection"
    );
    assert_eq!(
        ItemStack::try_new(0, 0, 1),
        Err(DomainError::InvalidDurability),
        "a nonzero durability on the absent item is a durability rejection"
    );
    assert_eq!(
        ItemStack::try_new(0, 1, 1),
        Err(DomainError::InvalidCount),
        "the count is reported before the durability on the absent item"
    );
}

#[test]
fn items_locations_item_stack_rejects_unregistered_item_numbers() {
    assert_eq!(
        ItemStack::try_new(ITEM_ID_MAX, 1, 0),
        Err(DomainError::InvalidItem)
    );
    assert_eq!(
        ItemStack::try_new(ITEM_ID_MAX + 1, 1, 0),
        Err(DomainError::InvalidItem)
    );
    assert_eq!(
        ItemStack::try_new(u16::MAX, 1, 0),
        Err(DomainError::InvalidItem)
    );
    assert!(
        registered_items().all(|item| ItemStack::try_new(item, 1, 0).is_ok()
            || ItemStack::try_new(item, 1, 0) == Err(DomainError::InvalidDurability)),
        "every registered item accepts a single intact unit"
    );
}

#[test]
fn items_locations_item_stack_count_boundaries_follow_the_stack_limit() {
    for item in registered_items() {
        let limit = item_stack_limit(item).expect("registered item has a stack limit");
        let durability = durability_max(item).unwrap_or_default();

        assert_eq!(
            ItemStack::try_new(item, 0, durability),
            Err(DomainError::InvalidCount),
            "item {item} rejects a zero count"
        );
        assert_eq!(
            ItemStack::try_new(item, limit, durability)
                .expect("limit count")
                .count(),
            limit,
            "item {item} accepts exactly its limit"
        );
        assert_eq!(
            ItemStack::try_new(item, limit + 1, durability),
            Err(DomainError::InvalidCount),
            "item {item} rejects one above its limit"
        );
    }
}

#[test]
fn items_locations_item_stack_durability_boundaries_follow_the_durability_table() {
    for item in registered_items() {
        let limit = item_stack_limit(item).expect("registered item has a stack limit");
        let count = limit;

        match durability_max(item) {
            Some(max) => {
                assert_eq!(
                    ItemStack::try_new(item, count, 0),
                    Err(DomainError::InvalidDurability),
                    "durable item {item} rejects a zero durability"
                );
                assert_eq!(
                    ItemStack::try_new(item, count, 1)
                        .expect("lowest intact durability")
                        .durability(),
                    1,
                    "durable item {item} accepts durability one"
                );
                assert_eq!(
                    ItemStack::try_new(item, count, max)
                        .expect("maximum durability")
                        .durability(),
                    max,
                    "durable item {item} accepts exactly its maximum"
                );
                assert_eq!(
                    ItemStack::try_new(item, count, max + 1),
                    Err(DomainError::InvalidDurability),
                    "durable item {item} rejects one above its maximum"
                );
            }
            None => {
                assert_eq!(
                    ItemStack::try_new(item, count, 0)
                        .expect("nondurable item at zero durability")
                        .durability(),
                    0,
                    "nondurable item {item} accepts a zero durability"
                );
                assert_eq!(
                    ItemStack::try_new(item, count, 1),
                    Err(DomainError::InvalidDurability),
                    "nondurable item {item} rejects a nonzero durability"
                );
            }
        }
    }
}

#[test]
fn items_locations_broken_equipped_armor_stays_outside_the_ordinary_stack() {
    for armor in 58..=61u16 {
        assert_eq!(
            ItemStack::try_new(armor, 1, 0),
            Err(DomainError::InvalidDurability),
            "armor item {armor} at durability zero is not an ordinary stack"
        );
        assert!(ItemStack::try_new(armor, 1, 1).is_ok());
        assert!(ItemStack::try_new(armor, 1, durability_max(armor).expect("armor budget")).is_ok());
    }
}

#[test]
fn items_locations_item_stack_getters_return_the_constructed_values() {
    let stack = ItemStack::try_new(10, 1, 131).expect("intact stone pickaxe");
    assert_eq!(stack.item(), 10);
    assert_eq!(stack.count(), 1);
    assert_eq!(stack.durability(), 131);

    let bread = ItemStack::try_new(36, 64, 0).expect("a full bread stack");
    assert_eq!(bread.item(), 36);
    assert_eq!(bread.count(), 64);
    assert_eq!(bread.durability(), 0);
}

#[test]
fn items_locations_chunk_pos_preserves_negative_coordinates() {
    let chunk = ChunkPos::new(-7, 12);
    assert_eq!(chunk.x(), -7);
    assert_eq!(chunk.z(), 12);

    let extremes = ChunkPos::new(i32::MIN, i32::MAX);
    assert_eq!(extremes.x(), i32::MIN);
    assert_eq!(extremes.z(), i32::MAX);
}

#[test]
fn items_locations_drop_id_retains_an_arbitrary_raw_dimension() {
    for dimension in [i32::MIN, -1, 0, 1, i32::MAX] {
        let drop = DropId::try_new(dimension, ChunkPos::new(0, 0), 0, 1)
            .expect("any dimension is retained");
        assert_eq!(drop.dimension(), dimension);
    }
}

#[test]
fn items_locations_drop_id_slot_and_generation_bounds() {
    let chunk = ChunkPos::new(3, -4);

    let last = DropId::try_new(0, chunk, 31, 1).expect("slot 31 is the last drop slot");
    assert_eq!(last.slot(), 31);
    assert_eq!(last.generation(), 1);
    assert_eq!(last.chunk(), chunk);

    assert_eq!(
        DropId::try_new(0, chunk, 32, 1),
        Err(DomainError::InvalidDropSlot),
        "slot 32 is outside the fixed per-chunk drop array"
    );
    assert_eq!(
        DropId::try_new(0, chunk, u8::MAX, 1),
        Err(DomainError::InvalidDropSlot)
    );

    assert_eq!(
        DropId::try_new(0, chunk, 0, 0),
        Err(DomainError::InvalidDropGeneration),
        "generation zero names a slot that was never used"
    );
    assert_eq!(
        DropId::try_new(0, chunk, 0, u32::MAX)
            .expect("the largest generation is legal")
            .generation(),
        u32::MAX
    );

    assert_eq!(
        DropId::try_new(0, chunk, 32, 0),
        Err(DomainError::InvalidDropSlot)
    );
}

#[test]
fn items_locations_drop_id_orders_by_dimension_chunk_slot_then_generation() {
    let mut ordered = vec![
        DropId::try_new(1, ChunkPos::new(0, 0), 0, 1).expect("dimension one"),
        DropId::try_new(0, ChunkPos::new(1, 0), 0, 1).expect("later chunk x"),
        DropId::try_new(0, ChunkPos::new(0, 1), 0, 1).expect("later chunk z"),
        DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).expect("later slot"),
        DropId::try_new(0, ChunkPos::new(0, 0), 0, 2).expect("later generation"),
        DropId::try_new(0, ChunkPos::new(0, 0), 0, 1).expect("first"),
        DropId::try_new(-1, ChunkPos::new(0, 0), 0, 1).expect("negative dimension"),
    ];
    ordered.sort();

    let keys: Vec<(i32, i32, i32, u8, u32)> = ordered
        .iter()
        .map(|drop| {
            (
                drop.dimension(),
                drop.chunk().x(),
                drop.chunk().z(),
                drop.slot(),
                drop.generation(),
            )
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            (-1, 0, 0, 0, 1),
            (0, 0, 0, 0, 1),
            (0, 0, 0, 0, 2),
            (0, 0, 0, 1, 1),
            (0, 0, 1, 0, 1),
            (0, 1, 0, 0, 1),
            (1, 0, 0, 0, 1),
        ]
    );

    let mut reversed = ordered.clone();
    reversed.reverse();
    reversed.sort();
    assert_eq!(reversed, ordered);
}

#[test]
fn items_locations_container_ref_furnace_and_chest_slot_bounds() {
    let chunk = ChunkPos::new(-2, 5);

    let furnace = ContainerRef::try_new(chunk, ContainerKind::Furnace, 31, 1)
        .expect("slot 31 is the last furnace slot");
    assert_eq!(furnace.kind(), ContainerKind::Furnace);
    assert_eq!(furnace.slot(), 31);
    assert_eq!(furnace.chunk(), chunk);
    assert_eq!(
        ContainerRef::try_new(chunk, ContainerKind::Furnace, 32, 1),
        Err(DomainError::InvalidContainerSlot),
        "slot 32 is outside the fixed per-chunk furnace array"
    );

    let chest = ContainerRef::try_new(chunk, ContainerKind::Chest, 15, 1)
        .expect("slot 15 is the last chest slot");
    assert_eq!(chest.kind(), ContainerKind::Chest);
    assert_eq!(chest.slot(), 15);
    assert_eq!(
        ContainerRef::try_new(chunk, ContainerKind::Chest, 16, 1),
        Err(DomainError::InvalidContainerSlot),
        "slot 16 is outside the fixed per-chunk chest array"
    );

    assert_eq!(
        ContainerRef::try_new(chunk, ContainerKind::Chest, 31, 1),
        Err(DomainError::InvalidContainerSlot)
    );

    for kind in [ContainerKind::Furnace, ContainerKind::Chest] {
        assert_eq!(
            ContainerRef::try_new(chunk, kind, 0, 0),
            Err(DomainError::InvalidContainerGeneration),
            "generation zero names a container slot that was never used"
        );
        assert_eq!(
            ContainerRef::try_new(chunk, kind, 0, u32::MAX)
                .expect("the largest generation is legal")
                .generation(),
            u32::MAX
        );
    }
}

#[test]
fn items_locations_container_kind_orders_furnace_before_chest() {
    assert!(ContainerKind::Furnace < ContainerKind::Chest);
}
