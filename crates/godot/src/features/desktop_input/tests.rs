use client::contracts::{ConfirmedRevision, FamilyOperation, RecordHeader, SessionEpoch};
use client::input::{ClientIntent, ContainerToken, CraftingViewToken};
use client::presentation::frame::PlayerViewRecord;
use client::presentation::{Correction, CorrectionReason, MovementIntent, Pose};
use domain::blocks::{
    ACACIA_SAPLING, BED_FOOT_SOUTH, BIRCH_SAPLING, CARROT_FIRST, CHEST, DIRT,
    DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER, FARMLAND_DRY, FARMLAND_WET, FIRE, FURNACE, GRASS,
    JUNGLE_SAPLING, SAPLING, SOUL_FIRE, SOUL_SOIL, SPRUCE_SAPLING, STONE, WHEAT_FIRST, WORKBENCH,
};
use domain::items::{
    ITEM_ACACIA_LEAVES, ITEM_ACACIA_LOG, ITEM_ACACIA_PLANKS, ITEM_ACACIA_SAPLING, ITEM_ALLIUM,
    ITEM_APPLE, ITEM_AZURE_BLUET, ITEM_BASALT, ITEM_BED, ITEM_BIRCH_LEAVES, ITEM_BIRCH_LOG,
    ITEM_BIRCH_PLANKS, ITEM_BIRCH_SAPLING, ITEM_BLUE_ICE, ITEM_BLUE_ORCHID, ITEM_BONE_MEAL,
    ITEM_BREAD, ITEM_BROWN_MUSHROOM, ITEM_CACTUS, ITEM_CARROT, ITEM_COBBLED_DEEPSLATE,
    ITEM_COOKED_BEEF, ITEM_CORNFLOWER, ITEM_DANDELION, ITEM_DEEPSLATE, ITEM_DOOR, ITEM_DRAGON_EGG,
    ITEM_EMPTY_BUCKET, ITEM_FERN, ITEM_FLINT_AND_STEEL, ITEM_GUNPOWDER, ITEM_IRON_BOOTS,
    ITEM_IRON_CHESTPLATE, ITEM_IRON_HELMET, ITEM_IRON_HOE, ITEM_IRON_LEGGINGS, ITEM_JUNGLE_LEAVES,
    ITEM_JUNGLE_LOG, ITEM_JUNGLE_PLANKS, ITEM_JUNGLE_SAPLING, ITEM_LAVA_BUCKET,
    ITEM_LILY_OF_THE_VALLEY, ITEM_MELON, ITEM_MELON_SLICE, ITEM_NETHERRACK, ITEM_OBSIDIAN,
    ITEM_OXEYE_DAISY, ITEM_POINTED_DRIPSTONE, ITEM_POISONOUS_POTATO, ITEM_POPPY, ITEM_POTATO,
    ITEM_PUMPKIN, ITEM_RAW_BEEF, ITEM_RED_MUSHROOM, ITEM_RED_SAND, ITEM_ROTTEN_FLESH, ITEM_SAPLING,
    ITEM_SOUL_SOIL, ITEM_SPRUCE_LEAVES, ITEM_SPRUCE_LOG, ITEM_SPRUCE_PLANKS, ITEM_SPRUCE_SAPLING,
    ITEM_STONE, ITEM_STONE_HOE, ITEM_STONE_PICKAXE, ITEM_SUGAR_CANE, ITEM_TNT, ITEM_TORCH,
    ITEM_WATER_BUCKET, ITEM_WHEAT_SEEDS, ITEM_WHITE_CONCRETE, ITEM_WHITE_CONCRETE_POWDER,
    ItemStack,
};
use domain::{
    BlockPos, ChunkPos, ContainerKind, ContainerRef, CraftingSize, LookAngles, MiningState,
    PlacementIntent,
};

use crate::host::ui_mode::DesktopUiMode;

use super::interact::{
    InteractionTarget, RIGHT_CLICK_REPEAT_TICKS, SecondaryUseContext, SecondaryUseOutcome,
    SecondaryUseTracker, resolve_secondary_use,
};
use super::modal::{apply_chat_key, apply_escape_key, apply_inventory_key};
use super::state::{DesktopInputState, RawDeviceState, TICK_STEP_SECONDS, wrap_tau};

fn epoch() -> SessionEpoch {
    SessionEpoch::try_new(1).expect("epoch")
}

fn look() -> LookAngles {
    LookAngles::try_new(0.4, -0.2).expect("look")
}

fn stack(item: u16) -> ItemStack {
    let durability = domain::items::durability_max(item).unwrap_or(0);
    ItemStack::try_new(item, 1, durability).expect("stack")
}

fn target_block(block_id: u16) -> InteractionTarget {
    InteractionTarget {
        block: Some((BlockPos::new(1, 64, 2), block_id)),
        fluid_source: None,
        milkable_cow: false,
    }
}

fn player_view_record(
    rev: u64,
    pos: [f64; 3],
    yaw: f64,
    pitch: f64,
    correction: Option<Correction>,
) -> PlayerViewRecord {
    let header = RecordHeader::try_new(
        epoch(),
        ConfirmedRevision::new(rev),
        Some(rev),
        FamilyOperation::Upsert,
    )
    .expect("header");
    let confirmed = Pose::try_new(pos, yaw, pitch).expect("pose");
    let movement = MovementIntent::try_new(None, true).expect("movement");
    PlayerViewRecord::try_new(
        header,
        confirmed,
        None,
        None,
        movement,
        correction,
        MiningState::Idle,
    )
    .expect("record")
}

#[test]
fn fixed_20hz_cadence_emits_at_50ms_and_caps_lag_spikes() {
    let mut state = DesktopInputState::default();
    assert_eq!(
        state.on_frame_admitted(true, Some((0.0, 0.0)), true),
        Some(true)
    );
    let forward = RawDeviceState {
        focused: true,
        move_forward: true,
        ..RawDeviceState::default()
    };

    assert!(
        state
            .sample_cadence(0.016, forward, false, |_| InteractionTarget::default())
            .actions
            .is_empty()
    );
    assert!(
        state
            .sample_cadence(0.016, forward, false, |_| InteractionTarget::default())
            .actions
            .is_empty()
    );
    let hit = state.sample_cadence(0.020, forward, false, |_| InteractionTarget::default());
    assert_eq!(hit.actions.len(), 1);
    assert!(matches!(
        hit.actions[0].intent,
        ClientIntent::PlayerInput(control) if control.movement().move_z == 1
    ));

    let spike = state.sample_cadence(2.5, forward, false, |_| InteractionTarget::default());
    assert_eq!(spike.actions.len(), 4);

    let idle = RawDeviceState {
        focused: true,
        ..RawDeviceState::default()
    };
    let _ = state.sample_cadence(TICK_STEP_SECONDS, idle, false, |_| {
        InteractionTarget::default()
    });
    state.on_primary_pressed();
    assert!(
        state
            .sample_cadence(0.020, idle, false, |_| InteractionTarget::default())
            .actions
            .is_empty()
    );
    let tap = state.sample_cadence(0.035, idle, false, |_| InteractionTarget::default());
    assert!(tap.actions.iter().any(|a| matches!(
        a.intent,
        ClientIntent::PlayerInput(c) if c.actions().primary
    )));
}

#[test]
fn tick_alpha_tracks_sub_tick_remainder_and_settles_when_blocked() {
    let mut state = DesktopInputState::default();
    assert_eq!(state.tick_alpha(), 1.0);
    state.on_frame_admitted(true, Some((0.0, 0.0)), true);
    let forward = RawDeviceState {
        focused: true,
        move_forward: true,
        ..RawDeviceState::default()
    };

    let t0 = state.tick_counter();
    let _ = state.sample_cadence(0.015, forward, false, |_| InteractionTarget::default());
    assert_eq!(state.tick_counter(), t0);
    assert!((state.tick_alpha() - 0.3).abs() < 1e-5);

    let _ = state.sample_cadence(0.020, forward, false, |_| InteractionTarget::default());
    assert_eq!(state.tick_counter(), t0);
    assert!((state.tick_alpha() - 0.7).abs() < 1e-5);

    let _ = state.sample_cadence(0.020, forward, false, |_| InteractionTarget::default());
    assert_eq!(state.tick_counter(), t0 + 1);
    assert!((state.tick_alpha() - 0.1).abs() < 1e-5);

    let _ = state.sample_cadence(0.016, forward, true, |_| InteractionTarget::default());
    assert_eq!(state.tick_alpha(), 1.0);
}

#[test]
fn authoritative_reset_and_teleport_resync_look_once_without_clobbering_mouse() {
    let mut state = DesktopInputState::default();
    state.on_frame_admitted(true, Some((0.0, 0.0)), true);
    state.on_mouse_motion(400.0, 0.0);
    let moved_yaw = state.yaw();
    assert!((moved_yaw - wrap_tau(-1.0)).abs() < 1e-6);

    let ack = Correction::try_new(3, CorrectionReason::AcknowledgedReplay).expect("ack");
    let normal = player_view_record(2, [1.0, 64.0, 0.0], 0.25, 0.1, Some(ack));
    state.observe_player_view(&normal);
    assert!((state.yaw() - moved_yaw).abs() < 1e-6);

    let reset = Correction::try_new(3, CorrectionReason::AuthoritativeReset).expect("reset");
    let reset_rec = player_view_record(3, [1.0, 64.0, 0.0], 1.2, -0.3, Some(reset));
    state.observe_player_view(&reset_rec);
    assert!((state.yaw() - 1.2).abs() < 1e-6);
    assert!((state.pitch() + 0.3).abs() < 1e-6);

    state.on_mouse_motion(200.0, 0.0);
    let after_move = state.yaw();
    state.observe_player_view(&reset_rec);
    assert!((state.yaw() - after_move).abs() < 1e-6);

    let teleport = player_view_record(4, [50.0, 64.0, 0.0], -0.8, 0.25, None);
    state.observe_player_view(&teleport);
    assert!((state.yaw() + 0.8).abs() < 1e-6);
    assert!((state.pitch() - 0.25).abs() < 1e-6);
}

#[test]
fn modal_ui_transitions_close_containers_with_tokens_and_respect_blocking() {
    let mut mode = DesktopUiMode::Playing;
    let esc_pause = apply_escape_key(&mut mode, true);
    assert_eq!(mode, DesktopUiMode::Paused);
    assert_eq!(esc_pause.capture_cursor, Some(false));
    assert!(esc_pause.handled);
    assert!(!apply_inventory_key(&mut mode, true).handled);
    assert!(!apply_chat_key(&mut mode).handled);

    mode = DesktopUiMode::TexturePacks;
    assert!(!apply_escape_key(&mut mode, true).handled);
    assert_eq!(mode, DesktopUiMode::TexturePacks);
    mode = DesktopUiMode::Paused;

    let esc_resume = apply_escape_key(&mut mode, true);
    assert_eq!(mode, DesktopUiMode::Playing);
    assert_eq!(esc_resume.capture_cursor, Some(true));

    let open_chat = apply_chat_key(&mut mode);
    assert_eq!(mode, DesktopUiMode::Chat);
    assert_eq!(open_chat.capture_cursor, Some(false));
    assert!(open_chat.handled);
    assert!(!apply_inventory_key(&mut mode, true).handled);
    assert!(!apply_chat_key(&mut mode).handled);
    assert!(apply_escape_key(&mut mode, true).handled);
    assert_eq!(mode, DesktopUiMode::Playing);

    let container_ref = ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 0, 1)
        .expect("container ref");
    let container_token =
        ContainerToken::try_new(epoch(), container_ref, ConfirmedRevision::new(4)).expect("token");
    mode.open_container(container_ref, container_token);
    let close_e = apply_inventory_key(&mut mode, true);
    assert_eq!(mode, DesktopUiMode::Playing);
    assert_eq!(
        close_e
            .close_action
            .as_ref()
            .map(|a| (&a.intent, a.container, a.crafting)),
        Some((&ClientIntent::CloseContainer, Some(container_token), None))
    );

    let craft_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(5), CraftingSize::Workbench)
            .expect("craft token");
    mode.open_workbench(craft_token);
    let close_esc = apply_escape_key(&mut mode, true);
    assert_eq!(mode, DesktopUiMode::Playing);
    assert_eq!(
        close_esc
            .close_action
            .as_ref()
            .map(|a| (&a.intent, a.container, a.crafting)),
        Some((&ClientIntent::CloseContainer, None, Some(craft_token)))
    );
}

#[test]
fn ui_blocking_releases_cursor_emits_single_neutral_stop_and_gates_tab_and_drop() {
    let mut state = DesktopInputState::default();
    state.on_frame_admitted(true, Some((0.0, 0.0)), true);
    let moving = RawDeviceState {
        focused: true,
        move_forward: true,
        ..RawDeviceState::default()
    };
    let active = state.sample_cadence(TICK_STEP_SECONDS, moving, false, |_| {
        InteractionTarget::default()
    });
    assert_eq!(active.actions.len(), 1);

    let blocked = state.sample_cadence(0.01, moving, true, |_| InteractionTarget::default());
    assert!(blocked.released_cursor);
    assert!(!state.captured());
    assert_eq!(blocked.actions.len(), 1);
    assert!(matches!(
        blocked.actions[0].intent,
        ClientIntent::PlayerInput(c) if c.movement().move_z == 0 && !c.actions().primary
    ));

    let still_blocked = state.sample_cadence(TICK_STEP_SECONDS, moving, true, |_| {
        InteractionTarget::default()
    });
    assert!(still_blocked.actions.is_empty());

    assert_eq!(state.toggle_cursor(true, true), None);
    assert!(!state.queue_drop(true));
    assert_eq!(state.set_ui_blocked(false, true), Some(true));
    assert!(state.captured());
    assert_eq!(state.toggle_cursor(false, true), Some(false));
    assert!(!state.captured());
    assert_eq!(state.toggle_cursor(false, true), Some(true));
    assert!(state.captured());

    assert!(state.queue_drop(false));
    let dropped = state.sample_cadence(
        0.01,
        RawDeviceState {
            focused: true,
            ..Default::default()
        },
        false,
        |_| InteractionTarget::default(),
    );
    assert_eq!(dropped.actions.len(), 1);
    assert_eq!(dropped.actions[0].intent, ClientIntent::DropSelectedItem);
}

#[test]
fn secondary_interaction_follows_deterministic_priority_and_never_eats_non_food() {
    let l = look();

    for block_id in [CHEST, FURNACE, WORKBENCH] {
        let open = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_STONE),
            hunger: 10,
            target: target_block(block_id),
        });
        assert_eq!(
            open,
            SecondaryUseOutcome::Intent(ClientIntent::OpenContainer(l))
        );

        let place_while_sneaking = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: true,
            selected_slot: 2,
            selected_stack: stack(ITEM_STONE),
            hunger: 10,
            target: target_block(block_id),
        });
        assert_eq!(
            place_while_sneaking,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 2).expect("placement")
            ))
        );
    }

    for block_id in [DOOR_LOWER_SOUTH_CLOSED, DOOR_UPPER] {
        let toggle = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: ItemStack::EMPTY,
            hunger: 20,
            target: target_block(block_id),
        });
        assert_eq!(
            toggle,
            SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l))
        );
    }
    let sleep = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: ItemStack::EMPTY,
        hunger: 20,
        target: target_block(BED_FOOT_SOUTH),
    });
    assert_eq!(
        sleep,
        SecondaryUseOutcome::Intent(ClientIntent::SleepBed(l))
    );

    for (hoe, block) in [(ITEM_STONE_HOE, DIRT), (ITEM_IRON_HOE, GRASS)] {
        let till = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(hoe),
            hunger: 20,
            target: target_block(block),
        });
        assert_eq!(till, SecondaryUseOutcome::Intent(ClientIntent::TillSoil(l)));
    }

    for block in [WHEAT_FIRST, CARROT_FIRST, SAPLING] {
        let meal = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_BONE_MEAL),
            hunger: 20,
            target: target_block(block),
        });
        assert_eq!(meal, SecondaryUseOutcome::Intent(ClientIntent::BoneMeal(l)));
    }

    let collect = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_EMPTY_BUCKET),
        hunger: 20,
        target: InteractionTarget {
            block: None,
            fluid_source: Some(BlockPos::new(0, 63, 0)),
            milkable_cow: false,
        },
    });
    assert_eq!(
        collect,
        SecondaryUseOutcome::Intent(ClientIntent::CollectWater(l))
    );

    let place_water = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_WATER_BUCKET),
        hunger: 20,
        target: target_block(STONE),
    });
    assert_eq!(
        place_water,
        SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(l))
    );

    for item in [
        ITEM_STONE,
        ITEM_DEEPSLATE,
        ITEM_COBBLED_DEEPSLATE,
        ITEM_TORCH,
        ITEM_DOOR,
        ITEM_BED,
        ITEM_WHEAT_SEEDS,
        ITEM_SAPLING,
    ] {
        let placed = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 1,
            selected_stack: stack(item),
            hunger: 10,
            target: target_block(STONE),
        });
        assert_eq!(
            placed,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 1).expect("placement")
            ))
        );
    }
    for (crop_item, soil) in [(ITEM_POTATO, FARMLAND_DRY), (ITEM_CARROT, FARMLAND_WET)] {
        let planted = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(crop_item),
            hunger: 10,
            target: target_block(soil),
        });
        assert!(matches!(
            planted,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(_))
        ));
        let eaten = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(crop_item),
            hunger: 10,
            target: target_block(STONE),
        });
        assert_eq!(eaten, SecondaryUseOutcome::StartEating);
    }

    for armor in [
        ITEM_IRON_HELMET,
        ITEM_IRON_CHESTPLATE,
        ITEM_IRON_LEGGINGS,
        ITEM_IRON_BOOTS,
    ] {
        let equipped = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(armor),
            hunger: 10,
            target: InteractionTarget::default(),
        });
        assert_eq!(
            equipped,
            SecondaryUseOutcome::Intent(ClientIntent::EquipArmor)
        );
    }

    for food in [
        ITEM_BREAD,
        ITEM_COOKED_BEEF,
        ITEM_RAW_BEEF,
        ITEM_POTATO,
        ITEM_CARROT,
        ITEM_POISONOUS_POTATO,
        ITEM_ROTTEN_FLESH,
        ITEM_APPLE,
    ] {
        let hungry = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(food),
            hunger: 19,
            target: InteractionTarget::default(),
        });
        assert_eq!(hungry, SecondaryUseOutcome::StartEating);

        let full = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(food),
            hunger: 20,
            target: InteractionTarget::default(),
        });
        assert_eq!(full, SecondaryUseOutcome::Pass);
    }

    let pickaxe = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_STONE_PICKAXE),
        hunger: 5,
        target: target_block(STONE),
    });
    assert_eq!(pickaxe, SecondaryUseOutcome::Pass);
}

#[test]
fn held_secondary_respects_four_tick_repeat_and_blocks_spurious_eating() {
    let mut state = DesktopInputState::default();
    state.on_frame_admitted(true, Some((0.0, 0.0)), true);
    state.observe_inventory(0, stack(ITEM_STONE));
    state.observe_survival(10, true, None);
    let rmb = RawDeviceState {
        focused: true,
        secondary: true,
        ..RawDeviceState::default()
    };

    state.on_secondary_pressed();
    let mut placed_ticks = Vec::new();
    for tick in 0..9 {
        let sample = state.sample_cadence(TICK_STEP_SECONDS, rmb, false, |_| target_block(STONE));
        for action in &sample.actions {
            if let ClientIntent::PlayerInput(control) = action.intent {
                assert!(!control.actions().eating, "stone must never trigger eating");
            }
            if matches!(action.intent, ClientIntent::PlaceBlock(_)) {
                placed_ticks.push(tick);
            }
        }
    }
    assert_eq!(
        placed_ticks,
        vec![
            0,
            usize::from(RIGHT_CLICK_REPEAT_TICKS),
            usize::from(RIGHT_CLICK_REPEAT_TICKS) * 2
        ]
    );

    state.observe_inventory(1, stack(ITEM_BREAD));
    let _ = state.sample_cadence(
        TICK_STEP_SECONDS,
        RawDeviceState {
            focused: true,
            ..Default::default()
        },
        false,
        |_| InteractionTarget::default(),
    );
    state.on_secondary_pressed();
    for _ in 0..3 {
        let sample = state.sample_cadence(TICK_STEP_SECONDS, rmb, false, |_| {
            InteractionTarget::default()
        });
        assert!(sample.actions.iter().any(|a| matches!(
            a.intent,
            ClientIntent::PlayerInput(c) if c.actions().eating
        )));
    }
    let released = state.sample_cadence(
        TICK_STEP_SECONDS,
        RawDeviceState {
            focused: true,
            ..Default::default()
        },
        false,
        |_| InteractionTarget::default(),
    );
    assert!(released.actions.iter().any(|a| matches!(
        a.intent,
        ClientIntent::PlayerInput(c) if !c.actions().eating
    )));
}

#[test]
fn secondary_interaction_recognizes_extended_furnace_chest_and_door_states() {
    use domain::blocks::{BlockState, ChestType, DoorHalf, DoorHinge, HorizontalFacing};

    let l = look();
    let container_states = [
        BlockState::furnace(HorizontalFacing::South, false).id(),
        BlockState::furnace(HorizontalFacing::East, true).id(),
        BlockState::chest(HorizontalFacing::West, ChestType::Single).id(),
        BlockState::chest(HorizontalFacing::South, ChestType::Left).id(),
        BlockState::chest(HorizontalFacing::North, ChestType::Right).id(),
    ];
    for block_id in container_states {
        let outcome = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_STONE),
            hunger: 10,
            target: target_block(block_id),
        });
        assert_eq!(
            outcome,
            SecondaryUseOutcome::Intent(ClientIntent::OpenContainer(l)),
            "container state {block_id}"
        );
    }

    let door_states = [
        BlockState::door(
            HorizontalFacing::East,
            DoorHalf::Lower,
            DoorHinge::Right,
            false,
        )
        .id(),
        BlockState::door(
            HorizontalFacing::West,
            DoorHalf::Upper,
            DoorHinge::Right,
            true,
        )
        .id(),
        BlockState::door(
            HorizontalFacing::North,
            DoorHalf::Upper,
            DoorHinge::Left,
            true,
        )
        .id(),
    ];
    for block_id in door_states {
        let outcome = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: ItemStack::EMPTY,
            hunger: 20,
            target: target_block(block_id),
        });
        assert_eq!(
            outcome,
            SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l)),
            "door state {block_id}"
        );
    }
}

#[test]
fn secondary_interaction_places_new_flora_eats_melon_slice_and_bonemeals_all_saplings() {
    let l = look();

    let placeable_flora_and_wood = [
        ITEM_BIRCH_LOG,
        ITEM_SPRUCE_LOG,
        ITEM_JUNGLE_LOG,
        ITEM_ACACIA_LOG,
        ITEM_BIRCH_PLANKS,
        ITEM_SPRUCE_PLANKS,
        ITEM_JUNGLE_PLANKS,
        ITEM_ACACIA_PLANKS,
        ITEM_BIRCH_LEAVES,
        ITEM_SPRUCE_LEAVES,
        ITEM_JUNGLE_LEAVES,
        ITEM_ACACIA_LEAVES,
        ITEM_BIRCH_SAPLING,
        ITEM_SPRUCE_SAPLING,
        ITEM_JUNGLE_SAPLING,
        ITEM_ACACIA_SAPLING,
        ITEM_DANDELION,
        ITEM_POPPY,
        ITEM_BLUE_ORCHID,
        ITEM_ALLIUM,
        ITEM_AZURE_BLUET,
        ITEM_OXEYE_DAISY,
        ITEM_CORNFLOWER,
        ITEM_LILY_OF_THE_VALLEY,
        ITEM_FERN,
        ITEM_SUGAR_CANE,
        ITEM_CACTUS,
        ITEM_BROWN_MUSHROOM,
        ITEM_RED_MUSHROOM,
        ITEM_PUMPKIN,
        ITEM_MELON,
    ];
    for item in placeable_flora_and_wood {
        let outcome = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 2,
            selected_stack: stack(item),
            hunger: 10,
            target: target_block(STONE),
        });
        assert_eq!(
            outcome,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 2).expect("placement")
            )),
            "item {item} should place on target block"
        );
    }

    let melon_hungry = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_MELON_SLICE),
        hunger: 19,
        target: target_block(STONE),
    });
    assert_eq!(melon_hungry, SecondaryUseOutcome::StartEating);

    let melon_full = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_MELON_SLICE),
        hunger: 20,
        target: target_block(STONE),
    });
    assert_eq!(melon_full, SecondaryUseOutcome::Pass);

    for sapling in [
        SAPLING,
        BIRCH_SAPLING,
        SPRUCE_SAPLING,
        JUNGLE_SAPLING,
        ACACIA_SAPLING,
    ] {
        let meal = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_BONE_MEAL),
            hunger: 20,
            target: target_block(sapling),
        });
        assert_eq!(
            meal,
            SecondaryUseOutcome::Intent(ClientIntent::BoneMeal(l)),
            "bone meal should apply to sapling {sapling}"
        );
    }
}

#[test]
fn secondary_interaction_handles_lava_bucket_fluid_scoop_and_magma_blocks() {
    let l = look();

    let place_lava = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_LAVA_BUCKET),
        hunger: 20,
        target: target_block(STONE),
    });
    assert_eq!(
        place_lava,
        SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(l))
    );

    let lava_in_air = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_LAVA_BUCKET),
        hunger: 20,
        target: InteractionTarget::default(),
    });
    assert_eq!(lava_in_air, SecondaryUseOutcome::Pass);

    let scoop_fluid = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_EMPTY_BUCKET),
        hunger: 20,
        target: InteractionTarget {
            block: None,
            fluid_source: Some(BlockPos::new(4, 63, 4)),
            milkable_cow: false,
        },
    });
    assert_eq!(
        scoop_fluid,
        SecondaryUseOutcome::Intent(ClientIntent::CollectWater(l))
    );

    for item in [
        ITEM_OBSIDIAN,
        ITEM_BASALT,
        ITEM_SOUL_SOIL,
        ITEM_BLUE_ICE,
        ITEM_RED_SAND,
        ITEM_WHITE_CONCRETE_POWDER,
        ITEM_WHITE_CONCRETE,
        ITEM_DRAGON_EGG,
        ITEM_POINTED_DRIPSTONE,
    ] {
        let placed = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 3,
            selected_stack: stack(item),
            hunger: 10,
            target: target_block(STONE),
        });
        assert_eq!(
            placed,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 3).expect("placement")
            )),
            "item {item} should place on target block"
        );
    }
}

#[test]
fn secondary_interaction_handles_waterlogging_and_draining_with_sneak_priority() {
    use domain::blocks::{
        BlockId, BlockState, ChestType, Connect4, HorizontalFacing, SlabType, StairShape,
        VerticalHalf,
    };

    let l = look();
    let pos = BlockPos::new(1, 64, 2);

    let oak_stairs = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap();
    let oak_slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom).unwrap();
    let oak_fence = BlockState::fence(Connect4::from_dirs(false, false, false, false));
    let ladder = BlockState::ladder(HorizontalFacing::North);
    let chest = BlockState::chest(HorizontalFacing::South, ChestType::Single);
    let trapdoor = BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false);

    for (label, state) in [
        ("oak_stairs", oak_stairs),
        ("oak_slab", oak_slab),
        ("oak_fence", oak_fence),
        ("ladder", ladder),
    ] {
        let place = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_WATER_BUCKET),
            hunger: 20,
            target: target_block(state.id()),
        });
        assert_eq!(
            place,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(l)),
            "{label} water bucket should send PlaceWater"
        );
    }

    for (label, state, interactive_intent) in [
        ("chest", chest, ClientIntent::OpenContainer(l)),
        ("oak_trapdoor", trapdoor, ClientIntent::ToggleDoor(l)),
    ] {
        let interact = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_WATER_BUCKET),
            hunger: 20,
            target: target_block(state.id()),
        });
        assert_eq!(
            interact,
            SecondaryUseOutcome::Intent(interactive_intent.clone()),
            "{label} without sneak should interact before placing water"
        );

        let sneak_waterlog = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: true,
            selected_slot: 0,
            selected_stack: stack(ITEM_WATER_BUCKET),
            hunger: 20,
            target: target_block(state.id()),
        });
        assert_eq!(
            sneak_waterlog,
            SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(l)),
            "{label} while sneaking should send PlaceWater"
        );

        let wl_id = state.with_waterlogged(true).unwrap().id();
        let wl_target = InteractionTarget {
            block: Some((pos, wl_id)),
            fluid_source: Some(pos),
            milkable_cow: false,
        };
        let wl_interact = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_EMPTY_BUCKET),
            hunger: 20,
            target: wl_target,
        });
        assert_eq!(
            wl_interact,
            SecondaryUseOutcome::Intent(interactive_intent),
            "waterlogged {label} without sneak should still interact"
        );

        let sneak_drain = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: true,
            selected_slot: 0,
            selected_stack: stack(ITEM_EMPTY_BUCKET),
            hunger: 20,
            target: wl_target,
        });
        assert_eq!(
            sneak_drain,
            SecondaryUseOutcome::Intent(ClientIntent::CollectWater(l)),
            "waterlogged {label} while sneaking should send CollectWater"
        );
    }

    for (label, state) in [
        ("oak_stairs", oak_stairs),
        ("oak_slab", oak_slab),
        ("oak_fence", oak_fence),
    ] {
        let wl_id = state.with_waterlogged(true).unwrap().id();
        let drain = resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_EMPTY_BUCKET),
            hunger: 20,
            target: InteractionTarget {
                block: Some((pos, wl_id)),
                fluid_source: Some(pos),
                milkable_cow: false,
            },
        });
        assert_eq!(
            drain,
            SecondaryUseOutcome::Intent(ClientIntent::CollectWater(l)),
            "waterlogged {label} with empty bucket should send CollectWater"
        );
    }

    let dry_bucket = resolve_secondary_use(&SecondaryUseContext {
        look: l,
        sneaking: false,
        selected_slot: 0,
        selected_stack: stack(ITEM_EMPTY_BUCKET),
        hunger: 20,
        target: target_block(oak_slab.id()),
    });
    assert_eq!(dry_bucket, SecondaryUseOutcome::Pass);
}

#[test]
fn secondary_interaction_handles_survival_blocks_and_placeable_vs_material_items() {
    use domain::blocks::{BedPart, BlockState, DyeColor, Facing6, HorizontalFacing};
    use domain::items::{
        ITEM_ANVIL, ITEM_BARREL, ITEM_BLACK_BED, ITEM_BLACK_WOOL, ITEM_BOOK, ITEM_BOOKSHELF,
        ITEM_BROKEN_IRON_SHOVEL, ITEM_CAMPFIRE, ITEM_CHIPPED_ANVIL, ITEM_COAL_BLOCK,
        ITEM_COMPOSTER, ITEM_COPPER_BLOCK, ITEM_DAMAGED_ANVIL, ITEM_DIAMOND_BLOCK,
        ITEM_ENCHANTING_TABLE, ITEM_GLOWSTONE, ITEM_GLOWSTONE_DUST, ITEM_GOLD_BLOCK,
        ITEM_IRON_NUGGET, ITEM_IRON_SHOVEL, ITEM_LANTERN, ITEM_LAPIS_BLOCK, ITEM_LEATHER,
        ITEM_OAK_SIGN, ITEM_ORANGE_BED, ITEM_ORANGE_WOOL, ITEM_PAPER, ITEM_REDSTONE_BLOCK,
        ITEM_SANDSTONE, ITEM_STONE_SHOVEL,
    };

    let l = look();

    let barrel = BlockState::barrel(Facing6::Up, false).id();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_STONE),
            hunger: 20,
            target: target_block(barrel),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::OpenContainer(l))
    );
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: true,
            selected_slot: 1,
            selected_stack: stack(ITEM_STONE),
            hunger: 20,
            target: target_block(barrel),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 1).expect("placement")
        ))
    );

    let composter_ready = BlockState::composter(8).unwrap().id();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: ItemStack::EMPTY,
            hunger: 20,
            target: target_block(composter_ready),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l))
    );
    let composter_empty = BlockState::composter(0).unwrap().id();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_WHEAT_SEEDS),
            hunger: 20,
            target: target_block(composter_empty),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l))
    );
    let composter_settling = BlockState::composter(7).unwrap().id();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_WHEAT_SEEDS),
            hunger: 20,
            target: target_block(composter_settling),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 0).expect("placement")
        ))
    );
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_STONE),
            hunger: 20,
            target: target_block(composter_empty),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 0).expect("placement")
        ))
    );

    let lit_campfire = BlockState::campfire(HorizontalFacing::North, true, false, false).id();
    let unlit_campfire = BlockState::campfire(HorizontalFacing::North, false, false, false).id();
    for shovel in [ITEM_STONE_SHOVEL, ITEM_IRON_SHOVEL] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 0,
                selected_stack: stack(shovel),
                hunger: 20,
                target: target_block(lit_campfire),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l))
        );
    }
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_IRON_SHOVEL),
            hunger: 20,
            target: target_block(unlit_campfire),
        }),
        SecondaryUseOutcome::Pass
    );
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_BROKEN_IRON_SHOVEL),
            hunger: 20,
            target: target_block(lit_campfire),
        }),
        SecondaryUseOutcome::Pass
    );
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: true,
            selected_slot: 0,
            selected_stack: stack(ITEM_IRON_SHOVEL),
            hunger: 20,
            target: target_block(lit_campfire),
        }),
        SecondaryUseOutcome::Pass
    );

    let blue_bed = BlockState::bed_of(DyeColor::Blue, BedPart::Head, HorizontalFacing::East).id();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: ItemStack::EMPTY,
            hunger: 20,
            target: target_block(blue_bed),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::SleepBed(l))
    );

    for item in [
        ITEM_SANDSTONE,
        ITEM_COAL_BLOCK,
        ITEM_COPPER_BLOCK,
        ITEM_GOLD_BLOCK,
        ITEM_REDSTONE_BLOCK,
        ITEM_LAPIS_BLOCK,
        ITEM_DIAMOND_BLOCK,
        ITEM_LANTERN,
        ITEM_CAMPFIRE,
        ITEM_GLOWSTONE,
        ITEM_ORANGE_WOOL,
        ITEM_BLACK_WOOL,
        ITEM_ORANGE_BED,
        ITEM_BLACK_BED,
        ITEM_ANVIL,
        ITEM_CHIPPED_ANVIL,
        ITEM_DAMAGED_ANVIL,
        ITEM_ENCHANTING_TABLE,
        ITEM_BOOKSHELF,
        ITEM_BARREL,
        ITEM_COMPOSTER,
        ITEM_OAK_SIGN,
    ] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 2,
                selected_stack: stack(item),
                hunger: 20,
                target: target_block(STONE),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 2).expect("placement")
            )),
            "survival item {item} must be placeable"
        );
    }

    for material in [
        ITEM_IRON_NUGGET,
        ITEM_GLOWSTONE_DUST,
        ITEM_PAPER,
        ITEM_LEATHER,
        ITEM_BOOK,
    ] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 2,
                selected_stack: stack(material),
                hunger: 10,
                target: target_block(STONE),
            }),
            SecondaryUseOutcome::Pass,
            "material item {material} must not be placeable"
        );
    }
}

#[test]
fn secondary_interaction_dispatches_flint_and_steel_netherrack_and_water_on_fire() {
    use domain::blocks::{BlockState, HorizontalFacing};

    let l = look();
    let unlit_campfire = BlockState::campfire(HorizontalFacing::North, false, false, false).id();

    for target in [STONE, SOUL_SOIL, unlit_campfire] {
        for sneaking in [false, true] {
            let outcome = resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking,
                selected_slot: 1,
                selected_stack: stack(ITEM_FLINT_AND_STEEL),
                hunger: 10,
                target: target_block(target),
            });
            assert_eq!(
                outcome,
                SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                    PlacementIntent::try_new(l, 1).expect("placement")
                )),
                "flint and steel on block {target} sneaking={sneaking}"
            );
        }
    }

    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 2,
            selected_stack: stack(ITEM_NETHERRACK),
            hunger: 10,
            target: target_block(STONE),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 2).expect("placement")
        ))
    );

    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 3,
            selected_stack: stack(ITEM_TNT),
            hunger: 10,
            target: target_block(STONE),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 3).expect("placement")
        ))
    );

    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 4,
            selected_stack: stack(ITEM_GUNPOWDER),
            hunger: 10,
            target: target_block(STONE),
        }),
        SecondaryUseOutcome::Pass
    );

    for fire_block in [FIRE, BlockState::fire(15).unwrap().id(), SOUL_FIRE] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 0,
                selected_stack: stack(ITEM_WATER_BUCKET),
                hunger: 20,
                target: target_block(fire_block),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::PlaceWater(l)),
            "water bucket on fire block {fire_block}"
        );
    }
}

#[test]
fn secondary_interaction_handles_soul_campfire_and_luminous_placeable_items() {
    use domain::blocks::{BlockState, HorizontalFacing};
    use domain::items::{
        ITEM_BROKEN_IRON_SHOVEL, ITEM_CRYING_OBSIDIAN, ITEM_IRON_SHOVEL, ITEM_JACK_O_LANTERN,
        ITEM_MAGMA_BLOCK, ITEM_REDSTONE_LAMP, ITEM_REDSTONE_TORCH, ITEM_SEA_LANTERN,
        ITEM_SHROOMLIGHT, ITEM_SOUL_CAMPFIRE, ITEM_SOUL_LANTERN, ITEM_SOUL_TORCH,
        ITEM_STONE_SHOVEL,
    };

    let l = look();
    let lit_soul_campfire =
        BlockState::soul_campfire(HorizontalFacing::North, true, false, false).id();
    let unlit_soul_campfire =
        BlockState::soul_campfire(HorizontalFacing::North, false, false, false).id();

    for shovel in [ITEM_STONE_SHOVEL, ITEM_IRON_SHOVEL] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 0,
                selected_stack: stack(shovel),
                hunger: 20,
                target: target_block(lit_soul_campfire),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::ToggleDoor(l))
        );
    }
    for (target, held, sneaking) in [
        (unlit_soul_campfire, ITEM_IRON_SHOVEL, false),
        (lit_soul_campfire, ITEM_BROKEN_IRON_SHOVEL, false),
        (lit_soul_campfire, ITEM_IRON_SHOVEL, true),
    ] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking,
                selected_slot: 0,
                selected_stack: stack(held),
                hunger: 20,
                target: target_block(target),
            }),
            SecondaryUseOutcome::Pass
        );
    }
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 1,
            selected_stack: stack(ITEM_FLINT_AND_STEEL),
            hunger: 20,
            target: target_block(unlit_soul_campfire),
        }),
        SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
            PlacementIntent::try_new(l, 1).expect("placement")
        ))
    );

    for item in [
        ITEM_REDSTONE_TORCH,
        ITEM_SEA_LANTERN,
        ITEM_JACK_O_LANTERN,
        ITEM_SOUL_TORCH,
        ITEM_SOUL_LANTERN,
        ITEM_SOUL_CAMPFIRE,
        ITEM_REDSTONE_LAMP,
        ITEM_SHROOMLIGHT,
        ITEM_MAGMA_BLOCK,
        ITEM_CRYING_OBSIDIAN,
    ] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 2,
                selected_stack: stack(item),
                hunger: 20,
                target: target_block(STONE),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::PlaceBlock(
                PlacementIntent::try_new(l, 2).expect("placement")
            )),
            "luminous item {item} must be placeable"
        );
    }
}

#[test]
fn equipment_secondary_use_covers_cow_milking_hoes_milk_shield_and_cooldown() {
    let l = look();
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(ITEM_EMPTY_BUCKET),
            hunger: 20,
            target: InteractionTarget {
                block: None,
                fluid_source: None,
                milkable_cow: true,
            },
        }),
        SecondaryUseOutcome::Intent(ClientIntent::CollectWater(l))
    );
    for hoe in [
        domain::items::ITEM_WOODEN_HOE,
        domain::items::ITEM_GOLDEN_HOE,
        domain::items::ITEM_DIAMOND_HOE,
    ] {
        assert_eq!(
            resolve_secondary_use(&SecondaryUseContext {
                look: l,
                sneaking: false,
                selected_slot: 0,
                selected_stack: ItemStack::try_new(hoe, 1, 10).unwrap(),
                hunger: 20,
                target: target_block(DIRT),
            }),
            SecondaryUseOutcome::Intent(ClientIntent::TillSoil(l))
        );
    }
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: stack(domain::items::ITEM_MILK_BUCKET),
            hunger: 20,
            target: InteractionTarget::default(),
        }),
        SecondaryUseOutcome::StartEating
    );
    assert_eq!(
        resolve_secondary_use(&SecondaryUseContext {
            look: l,
            sneaking: false,
            selected_slot: 0,
            selected_stack: ItemStack::try_new(domain::items::ITEM_SHIELD, 1, 336).unwrap(),
            hunger: 20,
            target: InteractionTarget::default(),
        }),
        SecondaryUseOutcome::StartEating
    );
    let mut tracker = SecondaryUseTracker::default();
    tracker.observe_inventory(
        0,
        ItemStack::try_new(domain::items::ITEM_SHIELD, 1, 336).unwrap(),
    );
    tracker.queue_click();
    tracker.step(true, true, false, Some(l), &mut |_| {
        InteractionTarget::default()
    });
    assert!(tracker.eating());
    tracker.observe_cooldown(
        &domain::ItemCooldown::try_new(
            domain::CooldownGroup::Item(domain::items::ITEM_SHIELD),
            100,
        )
        .unwrap(),
    );
    assert!(!tracker.eating());
}
