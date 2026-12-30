use ::client::SessionPhase;
use ::client::contracts::{
    ConfirmedRevision, FAMILY_INVENTORY_UI, FAMILY_SESSION, FamilyKey, FamilyOperation,
    RecordHeader, SessionEpoch,
};
use ::client::input::{ClientIntent, ContainerToken, CraftingViewToken};
use ::client::presentation::InventoryUiView;
use ::client::presentation::frame::{
    FamilyFrame, FamilyRecords, InventoryUiRecord, PresentationFrame, SessionRecord,
};
use domain::items::{ARMOR_SLOTS, BACKPACK_SLOTS, HOTBAR_SLOTS, ItemStack};
use domain::{
    ChestState, ChestStateParts, ChunkPos, CommandRejection, ContainerKind, ContainerRef,
    CraftingSize, CraftingState, CraftingStateParts, DragMode, FurnaceState, FurnaceStateParts,
    HotbarSlot, InventoryState, InventoryStateParts, MenuAction, MenuTarget, RejectReason, items,
};

use crate::host::ui_mode::DesktopUiMode;

use super::drag::{ContainerClickState, DragPreview, DragSlotPreview, MouseClickButton};
use super::input::{ActiveTarget, sync_active_screen};
use super::layout::{ContainerLayout, HitTarget, SLOT_PITCH, ScreenKind, SlotRole};
use super::paint::furnace_ratios;
use super::{ContainersState, HostModeSync};

fn epoch() -> SessionEpoch {
    SessionEpoch::try_new(1).unwrap()
}

fn header(rev: u64, op: FamilyOperation) -> RecordHeader {
    RecordHeader::try_new(epoch(), ConfirmedRevision::new(rev), Some(rev), op).unwrap()
}

fn admitted_frame(rev: u64, frame_idx: u64, records: Vec<InventoryUiRecord>) -> PresentationFrame {
    let session = SessionRecord::try_new(
        header(rev, FamilyOperation::Upsert),
        SessionPhase::Admitted,
        None,
        None,
    )
    .unwrap();
    PresentationFrame::try_new(
        epoch(),
        ConfirmedRevision::new(rev),
        frame_idx,
        vec![
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_SESSION).unwrap(),
                FamilyRecords::Session(vec![session]),
            )
            .unwrap(),
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_INVENTORY_UI).unwrap(),
                FamilyRecords::InventoryUi(records),
            )
            .unwrap(),
        ],
    )
    .unwrap()
}

fn container_ref(kind: ContainerKind) -> ContainerRef {
    ContainerRef::try_new(ChunkPos::new(0, 0), kind, 1, 2).unwrap()
}

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack::try_new(item, count, 0).unwrap()
}

fn inventory_state(
    carried: ItemStack,
    backpack_entries: &[(usize, ItemStack)],
    armor_entries: &[(usize, ItemStack)],
) -> ContainersState {
    let mut backpack = [ItemStack::EMPTY; BACKPACK_SLOTS];
    for (index, item) in backpack_entries {
        backpack[*index] = item.clone();
    }
    let mut armor = [ItemStack::EMPTY; ARMOR_SLOTS];
    for (index, item) in armor_entries {
        armor[*index] = item.clone();
    }
    let inv = InventoryState::try_new(InventoryStateParts {
        selected: HotbarSlot::new(0).unwrap(),
        hotbar: [ItemStack::EMPTY; HOTBAR_SLOTS],
        backpack,
        armor,
        carried,
    })
    .unwrap();
    let mut state = ContainersState::default();
    let frame = admitted_frame(
        1,
        1,
        vec![
            InventoryUiRecord::try_new(
                header(1, FamilyOperation::Upsert),
                InventoryUiView::Inventory(inv),
                None,
                None,
            )
            .unwrap(),
        ],
    );
    state.apply_frame(&frame);
    state
}

fn furnace_state(
    carried: ItemStack,
    input: ItemStack,
    fuel: ItemStack,
    output: ItemStack,
) -> ContainersState {
    let mut state = inventory_state(carried, &[], &[]);
    let reference = container_ref(ContainerKind::Furnace);
    let token = ContainerToken::try_new(epoch(), reference, ConfirmedRevision::new(2)).unwrap();
    let furnace = FurnaceState::try_new(FurnaceStateParts {
        container: reference,
        input,
        fuel,
        output,
        progress_ticks: 0,
        burn_ticks: 0,
        burn_total: 0,
    })
    .unwrap();
    let frame = admitted_frame(
        2,
        2,
        vec![
            InventoryUiRecord::try_new(
                header(2, FamilyOperation::Upsert),
                InventoryUiView::Furnace(furnace),
                Some(token),
                None,
            )
            .unwrap(),
        ],
    );
    state.apply_frame(&frame);
    state
}

fn chest_state(carried: ItemStack, chest_entries: &[(usize, ItemStack)]) -> ContainersState {
    let mut state = inventory_state(carried, &[], &[]);
    let reference = container_ref(ContainerKind::Chest);
    let token = ContainerToken::try_new(epoch(), reference, ConfirmedRevision::new(2)).unwrap();
    let mut chest_items = [ItemStack::EMPTY; 27];
    for (index, item) in chest_entries {
        chest_items[*index] = item.clone();
    }
    let chest = ChestState::try_new(ChestStateParts {
        container: reference,
        items: chest_items,
    })
    .unwrap();
    let frame = admitted_frame(
        2,
        2,
        vec![
            InventoryUiRecord::try_new(
                header(2, FamilyOperation::Upsert),
                InventoryUiView::Chest(chest),
                Some(token),
                None,
            )
            .unwrap(),
        ],
    );
    state.apply_frame(&frame);
    state
}

#[test]
fn all_four_layouts_match_server_slot_counts_indices_and_bounds() {
    for kind in [
        ScreenKind::Inventory,
        ScreenKind::Workbench,
        ScreenKind::Chest,
        ScreenKind::Furnace,
    ] {
        let layout = ContainerLayout::build(kind, 1280.0, 720.0).unwrap();
        assert_eq!(layout.scale, 3.0);
        assert_eq!(layout.slots.len(), kind.slot_count());

        let mut seen = vec![false; kind.slot_count()];
        for (i, entry) in layout.slots.iter().enumerate() {
            let slot = usize::from(entry.slot);
            assert!(slot < kind.slot_count());
            assert!(!seen[slot], "duplicate slot {slot} in {kind:?}");
            seen[slot] = true;
            assert!(entry.x >= 0.0 && entry.x + SLOT_PITCH <= layout.panel_w);
            assert!(entry.y >= 0.0 && entry.y + SLOT_PITCH <= layout.panel_h);
            for other in &layout.slots[i + 1..] {
                let overlap_x = entry.x < other.x + SLOT_PITCH && other.x < entry.x + SLOT_PITCH;
                let overlap_y = entry.y < other.y + SLOT_PITCH && other.y < entry.y + SLOT_PITCH;
                assert!(!(overlap_x && overlap_y), "overlapping slots in {kind:?}");
            }
            assert_eq!(kind.slot_role(entry.slot), Some(entry.role));
            let (cx, cy) = layout.panel_to_screen(entry.x + 9.0, entry.y + 9.0);
            assert_eq!(layout.hit_test(cx, cy), HitTarget::Slot(entry.slot));
        }
        assert!(seen.into_iter().all(|v| v));
        assert_eq!(kind.slot_role(kind.slot_count() as u8), None);

        let expected_first_hotbar = match kind {
            ScreenKind::Inventory => 36,
            ScreenKind::Workbench => 37,
            ScreenKind::Chest => 54,
            ScreenKind::Furnace => 30,
        };
        for hb in 0..HOTBAR_SLOTS {
            let entry = layout
                .slots
                .iter()
                .find(|e| e.role == SlotRole::Hotbar(hb))
                .unwrap();
            assert_eq!(usize::from(entry.slot), expected_first_hotbar + hb);
        }

        assert_eq!(
            layout.hit_test(layout.origin_x - 1.0, layout.origin_y + 10.0),
            HitTarget::Outside
        );
        let (gap_x, gap_y) = layout.panel_to_screen(2.0, 2.0);
        assert_eq!(layout.hit_test(gap_x, gap_y), HitTarget::Panel);
    }
}

#[test]
fn click_state_resolves_pickup_quick_move_double_click_throw_and_hotbar_swap() {
    let mut clicks = ContainerClickState::default();
    let empty = inventory_state(ItemStack::EMPTY, &[], &[]);
    let carried = inventory_state(stack(items::ITEM_STONE, 16), &[], &[]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            100
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true
        })
    );
    assert!(
        clicks
            .on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &carried,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            240
        ),
        Some(MenuAction::PickupAll { slot: 10 })
    );
    assert!(
        clicks
            .on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &carried,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            300
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false),
        vec![MenuAction::Pickup {
            slot: 10,
            primary: true
        }]
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &carried,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            600
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false),
        vec![MenuAction::Pickup {
            slot: 10,
            primary: true
        }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Outside,
            MouseClickButton::Left,
            false,
            720
        ),
        None
    );
    assert!(
        clicks
            .on_mouse_release(&empty, HitTarget::Outside, MouseClickButton::Left, false)
            .is_empty()
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(5),
            MouseClickButton::Right,
            false,
            800
        ),
        Some(MenuAction::Pickup {
            slot: 5,
            primary: false
        })
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(5),
            MouseClickButton::Left,
            true,
            850
        ),
        Some(MenuAction::QuickMove { slot: 5 })
    );

    assert_eq!(clicks.on_hotbar_key(Some(12), 3, false), None);
    assert_eq!(
        clicks.on_hotbar_key(Some(12), 3, true),
        Some(MenuAction::Swap {
            slot: 12,
            hotbar: HotbarSlot::new(3).unwrap(),
        })
    );
    assert_eq!(clicks.on_throw_key(Some(12), false, false), None);
    assert_eq!(
        clicks.on_throw_key(Some(12), false, true),
        Some(MenuAction::ThrowSlot {
            slot: 12,
            whole: false
        })
    );
    assert_eq!(
        clicks.on_throw_key(Some(12), true, true),
        Some(MenuAction::ThrowSlot {
            slot: 12,
            whole: true
        })
    );
}

#[test]
fn active_target_attaches_required_tokens_for_clicks_and_close() {
    let inv = ActiveTarget::Inventory
        .build_input_action(MenuAction::Pickup {
            slot: 9,
            primary: true,
        })
        .unwrap();
    assert!(inv.container.is_none() && inv.crafting.is_none());
    assert!(ActiveTarget::Inventory.build_close_action().is_none());

    let craft_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(3), CraftingSize::Workbench)
            .unwrap();
    let wb = ActiveTarget::Workbench(craft_token)
        .build_input_action(MenuAction::QuickMove { slot: 0 })
        .unwrap();
    assert!(wb.container.is_none());
    assert_eq!(wb.crafting, Some(craft_token));
    assert!(matches!(
        wb.intent,
        ClientIntent::MenuClick(click) if click.target() == MenuTarget::Workbench
    ));
    let wb_close = ActiveTarget::Workbench(craft_token)
        .build_close_action()
        .unwrap();
    assert_eq!(wb_close.intent, ClientIntent::CloseContainer);
    assert_eq!(wb_close.crafting, Some(craft_token));
    assert!(wb_close.container.is_none());

    let chest_ref = container_ref(ContainerKind::Chest);
    let chest_token =
        ContainerToken::try_new(epoch(), chest_ref, ConfirmedRevision::new(4)).unwrap();
    let chest = ActiveTarget::Container(chest_token)
        .build_input_action(MenuAction::Pickup {
            slot: 0,
            primary: true,
        })
        .unwrap();
    assert_eq!(chest.container, Some(chest_token));
    assert!(chest.crafting.is_none());
    assert!(matches!(
        chest.intent,
        ClientIntent::MenuClick(click) if click.target() == MenuTarget::Container(chest_ref)
    ));
}

#[test]
fn state_ingests_all_six_inventory_ui_variants_and_emits_host_mode_syncs() {
    let mut state = ContainersState::default();
    let stone = ItemStack::try_new(items::ITEM_STONE, 16, 0).unwrap();
    let coal = ItemStack::try_new(items::ITEM_COAL, 8, 0).unwrap();
    let ingot = ItemStack::try_new(items::ITEM_IRON_INGOT, 2, 0).unwrap();
    let helmet = ItemStack::try_new(items::ITEM_IRON_HELMET, 1, 165).unwrap();

    let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    hotbar[0] = stone.clone();
    let mut backpack = [ItemStack::EMPTY; BACKPACK_SLOTS];
    backpack[0] = coal.clone();
    let mut armor = [ItemStack::EMPTY; ARMOR_SLOTS];
    armor[0] = helmet.clone();
    let inv = InventoryState::try_new(InventoryStateParts {
        selected: HotbarSlot::new(0).unwrap(),
        hotbar,
        backpack,
        armor,
        carried: ingot.clone(),
    })
    .unwrap();

    let wb_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(1), CraftingSize::Workbench)
            .unwrap();
    let mut grid = [ItemStack::EMPTY; 9];
    grid[0] = stone.clone();
    let wb_state = CraftingState::try_new(CraftingStateParts {
        size: CraftingSize::Workbench,
        slots: grid,
        output: ingot.clone(),
    })
    .unwrap();
    let frame1 = admitted_frame(
        1,
        1,
        vec![
            InventoryUiRecord::try_new(
                header(1, FamilyOperation::Upsert),
                InventoryUiView::Inventory(inv),
                None,
                None,
            )
            .unwrap(),
            InventoryUiRecord::try_new(
                header(1, FamilyOperation::Upsert),
                InventoryUiView::Crafting(wb_state),
                None,
                None,
            )
            .unwrap()
            .with_crafting_token(wb_token),
        ],
    );
    let update1 = state.apply_frame(&frame1);
    assert!(update1.changed && !update1.rejected);
    assert_eq!(
        update1.syncs,
        vec![HostModeSync::OpenWorkbench { token: wb_token }]
    );
    assert_eq!(state.carried(), ingot);
    assert_eq!(
        state.stack_for(ScreenKind::Inventory, SlotRole::Armor(0)),
        helmet
    );
    assert_eq!(
        state.stack_for(ScreenKind::Workbench, SlotRole::CraftInput(0)),
        stone
    );
    assert_eq!(
        state.stack_for(ScreenKind::Workbench, SlotRole::CraftResult),
        ingot
    );

    let dup = state.apply_frame(&frame1);
    assert!(!dup.changed && !dup.rejected && dup.syncs.is_empty());

    let chest_ref = container_ref(ContainerKind::Chest);
    let chest_token =
        ContainerToken::try_new(epoch(), chest_ref, ConfirmedRevision::new(2)).unwrap();
    let mut chest_items = [ItemStack::EMPTY; 27];
    chest_items[4] = stone.clone();
    let chest = ChestState::try_new(ChestStateParts {
        container: chest_ref,
        items: chest_items,
    })
    .unwrap();
    let frame2 = admitted_frame(
        2,
        2,
        vec![
            InventoryUiRecord::try_new(
                header(2, FamilyOperation::Upsert),
                InventoryUiView::Chest(chest),
                Some(chest_token),
                None,
            )
            .unwrap(),
        ],
    );
    let update2 = state.apply_frame(&frame2);
    assert_eq!(
        update2.syncs,
        vec![HostModeSync::OpenContainer {
            reference: chest_ref,
            token: chest_token,
        }]
    );
    assert_eq!(
        state.stack_for(ScreenKind::Chest, SlotRole::Chest(4)),
        stone
    );
    assert_eq!(
        state.active_screen(&DesktopUiMode::Container {
            reference: chest_ref,
            token: chest_token,
        }),
        Some((ScreenKind::Chest, ActiveTarget::Container(chest_token)))
    );

    let furnace_ref = container_ref(ContainerKind::Furnace);
    let furnace_token =
        ContainerToken::try_new(epoch(), furnace_ref, ConfirmedRevision::new(3)).unwrap();
    let furnace = FurnaceState::try_new(FurnaceStateParts {
        container: furnace_ref,
        input: stone.clone(),
        fuel: coal.clone(),
        output: ingot.clone(),
        progress_ticks: 100,
        burn_ticks: 400,
        burn_total: 1600,
    })
    .unwrap();
    let frame3 = admitted_frame(
        3,
        3,
        vec![
            InventoryUiRecord::try_new(
                header(3, FamilyOperation::Upsert),
                InventoryUiView::Furnace(furnace),
                Some(furnace_token),
                None,
            )
            .unwrap(),
        ],
    );
    let update3 = state.apply_frame(&frame3);
    assert_eq!(
        update3.syncs,
        vec![HostModeSync::OpenContainer {
            reference: furnace_ref,
            token: furnace_token,
        }]
    );
    assert_eq!(
        state.stack_for(ScreenKind::Furnace, SlotRole::FurnaceInput),
        stone
    );
    assert_eq!(
        state.stack_for(ScreenKind::Furnace, SlotRole::FurnaceFuel),
        coal
    );
    assert_eq!(
        state.stack_for(ScreenKind::Furnace, SlotRole::FurnaceOutput),
        ingot
    );
    assert_eq!(furnace_ratios(100, 400, 1600), (0.5, 0.25));
    assert_eq!(furnace_ratios(0, 0, 0), (0.0, 0.0));

    let rejection = CommandRejection::new(7, RejectReason::InvalidSlot);
    let frame4 = admitted_frame(
        4,
        4,
        vec![
            InventoryUiRecord::try_new(
                header(4, FamilyOperation::Remove),
                InventoryUiView::Closed(furnace_ref),
                None,
                None,
            )
            .unwrap(),
            InventoryUiRecord::try_new(
                header(4, FamilyOperation::Upsert),
                InventoryUiView::Rejected(rejection),
                None,
                None,
            )
            .unwrap(),
        ],
    );
    let update4 = state.apply_frame(&frame4);
    assert!(update4.rejected);
    assert_eq!(update4.syncs, vec![HostModeSync::ServerClosed]);
    assert_eq!(state.last_rejection(), Some(rejection));
    assert_eq!(state.furnace(), None);

    let personal_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(5), CraftingSize::Personal)
            .unwrap();
    let personal_craft = CraftingState::try_new(CraftingStateParts {
        size: CraftingSize::Personal,
        slots: [ItemStack::EMPTY; 9],
        output: ItemStack::EMPTY,
    })
    .unwrap();
    let frame5 = admitted_frame(
        5,
        5,
        vec![
            InventoryUiRecord::try_new(
                header(5, FamilyOperation::Upsert),
                InventoryUiView::Crafting(personal_craft),
                None,
                None,
            )
            .unwrap()
            .with_crafting_token(personal_token),
        ],
    );
    let update5 = state.apply_frame(&frame5);
    assert!(!update5.rejected);
    let close_personal = state.personal_close_action().unwrap();
    assert_eq!(close_personal.intent, ClientIntent::CloseContainer);
    assert_eq!(close_personal.crafting, Some(personal_token));
    assert!(close_personal.container.is_none());
}

#[test]
fn token_only_screen_refresh_preserves_hover_and_double_click_tracking() {
    let chest_a = container_ref(ContainerKind::Chest);
    let chest_b = ContainerRef::try_new(ChunkPos::new(0, 0), ContainerKind::Chest, 3, 4).unwrap();
    let token_r1 = ContainerToken::try_new(epoch(), chest_a, ConfirmedRevision::new(1)).unwrap();
    let token_r2 = ContainerToken::try_new(epoch(), chest_a, ConfirmedRevision::new(2)).unwrap();
    let token_b = ContainerToken::try_new(epoch(), chest_b, ConfirmedRevision::new(3)).unwrap();

    let mut active_screen = None;
    let mut clicks = ContainerClickState::default();
    let mut hovered_slot = None;
    let empty = chest_state(ItemStack::EMPTY, &[]);
    let carried = chest_state(stack(items::ITEM_STONE, 8), &[]);

    let open = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Chest, ActiveTarget::Container(token_r1))),
    );
    assert!(open.screen_changed && open.became_open && open.now_open);

    hovered_slot = Some(4);
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Chest,
            &empty,
            HitTarget::Slot(4),
            MouseClickButton::Left,
            false,
            100
        ),
        Some(MenuAction::Pickup {
            slot: 4,
            primary: true,
        })
    );

    let refresh = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Chest, ActiveTarget::Container(token_r2))),
    );
    assert!(!refresh.screen_changed && !refresh.became_open && refresh.now_open);
    assert_eq!(
        active_screen,
        Some((ScreenKind::Chest, ActiveTarget::Container(token_r2)))
    );
    assert_eq!(hovered_slot, Some(4));
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Chest,
            &carried,
            HitTarget::Slot(4),
            MouseClickButton::Left,
            false,
            200,
        ),
        Some(MenuAction::PickupAll { slot: 4 })
    );
    assert_eq!(
        clicks.on_hotbar_key(hovered_slot, 2, true),
        Some(MenuAction::Swap {
            slot: 4,
            hotbar: HotbarSlot::new(2).unwrap(),
        })
    );

    let switched = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Chest, ActiveTarget::Container(token_b))),
    );
    assert!(switched.screen_changed && !switched.became_open && switched.now_open);
    assert_eq!(hovered_slot, None);
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Chest,
            &empty,
            HitTarget::Slot(4),
            MouseClickButton::Left,
            false,
            220
        ),
        Some(MenuAction::Pickup {
            slot: 4,
            primary: true,
        })
    );

    let wb_r1 =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(4), CraftingSize::Workbench)
            .unwrap();
    let wb_r2 =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(5), CraftingSize::Workbench)
            .unwrap();
    let to_wb = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Workbench, ActiveTarget::Workbench(wb_r1))),
    );
    assert!(to_wb.screen_changed);
    hovered_slot = Some(1);
    let wb_refresh = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Workbench, ActiveTarget::Workbench(wb_r2))),
    );
    assert!(!wb_refresh.screen_changed);
    assert_eq!(hovered_slot, Some(1));
    assert_eq!(
        active_screen,
        Some((ScreenKind::Workbench, ActiveTarget::Workbench(wb_r2)))
    );
}

#[test]
fn left_even_split_drag_previews_and_emits_quick_craft_batch() {
    let mut clicks = ContainerClickState::default();
    let carried = stack(items::ITEM_STONE, 10);
    let state = inventory_state(carried.clone(), &[(1, stack(items::ITEM_STONE, 62))], &[]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(9),
            MouseClickButton::Left,
            false,
            100,
        ),
        None
    );
    assert!(clicks.is_dragging());
    assert_eq!(clicks.drag_preview(ScreenKind::Inventory, &state), None);

    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(10)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(10)));
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(11)));

    assert_eq!(
        clicks.drag_preview(ScreenKind::Inventory, &state),
        Some(DragPreview {
            carried,
            slots: vec![
                DragSlotPreview {
                    slot: 9,
                    count: 3,
                    capped: false,
                },
                DragSlotPreview {
                    slot: 10,
                    count: 64,
                    capped: true,
                },
                DragSlotPreview {
                    slot: 11,
                    count: 3,
                    capped: false,
                },
            ],
            remaining: 2,
        })
    );

    let actions =
        clicks.on_mouse_release(&state, HitTarget::Slot(11), MouseClickButton::Left, false);
    assert_eq!(
        actions,
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 9 },
            MenuAction::QuickCraftAdd { slot: 10 },
            MenuAction::QuickCraftAdd { slot: 11 },
            MenuAction::QuickCraftEnd,
        ]
    );
    assert!(!clicks.is_dragging());

    let wb_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(1), CraftingSize::Workbench)
            .unwrap();
    let batch = ActiveTarget::Workbench(wb_token)
        .build_input_actions(actions)
        .unwrap();
    assert_eq!(batch.len(), 5);
    assert!(
        batch
            .iter()
            .all(|action| action.crafting == Some(wb_token) && action.container.is_none())
    );

    let exact_state = inventory_state(stack(items::ITEM_STONE, 6), &[], &[]);
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &exact_state,
            HitTarget::Slot(9),
            MouseClickButton::Left,
            false,
            500,
        ),
        None
    );
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &exact_state, HitTarget::Slot(10)));
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &exact_state, HitTarget::Slot(11)));
    assert_eq!(
        clicks
            .drag_preview(ScreenKind::Inventory, &exact_state)
            .unwrap()
            .remaining,
        0
    );
}

#[test]
fn right_single_each_drag_previews_and_emits_quick_craft_batch() {
    let mut clicks = ContainerClickState::default();
    let carried = stack(items::ITEM_STONE, 5);
    let state = chest_state(carried.clone(), &[(1, stack(items::ITEM_STONE, 2))]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Chest,
            &state,
            HitTarget::Slot(0),
            MouseClickButton::Right,
            false,
            100,
        ),
        None
    );
    assert!(clicks.on_mouse_move(ScreenKind::Chest, &state, HitTarget::Slot(1)));
    assert!(clicks.on_mouse_move(ScreenKind::Chest, &state, HitTarget::Slot(2)));

    assert_eq!(
        clicks.drag_preview(ScreenKind::Chest, &state),
        Some(DragPreview {
            carried,
            slots: vec![
                DragSlotPreview {
                    slot: 0,
                    count: 1,
                    capped: false,
                },
                DragSlotPreview {
                    slot: 1,
                    count: 3,
                    capped: false,
                },
                DragSlotPreview {
                    slot: 2,
                    count: 1,
                    capped: false,
                },
            ],
            remaining: 2,
        })
    );

    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(2), MouseClickButton::Right, false),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::SingleEach,
            },
            MenuAction::QuickCraftAdd { slot: 0 },
            MenuAction::QuickCraftAdd { slot: 1 },
            MenuAction::QuickCraftAdd { slot: 2 },
            MenuAction::QuickCraftEnd,
        ]
    );
}

#[test]
fn single_slot_drag_degrades_to_pickup_or_quick_move_on_release() {
    let mut clicks = ContainerClickState::default();
    let state = inventory_state(stack(items::ITEM_STONE, 8), &[], &[]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(9),
            MouseClickButton::Left,
            false,
            100,
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(9), MouseClickButton::Left, false),
        vec![MenuAction::Pickup {
            slot: 9,
            primary: true,
        }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(9),
            MouseClickButton::Right,
            false,
            200,
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(9), MouseClickButton::Right, false),
        vec![MenuAction::Pickup {
            slot: 9,
            primary: false,
        }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            400,
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(10), MouseClickButton::Left, true),
        vec![MenuAction::QuickMove { slot: 10 }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(11),
            MouseClickButton::Left,
            true,
            500,
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(11), MouseClickButton::Left, true),
        vec![MenuAction::QuickMove { slot: 11 }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Slot(11),
            MouseClickButton::Left,
            true,
            600,
        ),
        None
    );
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(12)));
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(13)));
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(13), MouseClickButton::Left, true),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 12 },
            MenuAction::QuickCraftAdd { slot: 13 },
            MenuAction::QuickCraftEnd,
        ]
    );
}

#[test]
fn carried_press_and_release_outside_emits_throw_carried() {
    let mut clicks = ContainerClickState::default();
    let state = inventory_state(stack(items::ITEM_STONE, 8), &[], &[]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Outside,
            MouseClickButton::Left,
            false,
            100,
        ),
        None
    );
    assert!(clicks.is_dragging());
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Outside, MouseClickButton::Left, false),
        vec![MenuAction::ThrowCarried { primary: true }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Outside,
            MouseClickButton::Right,
            false,
            200,
        ),
        None
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Outside, MouseClickButton::Right, false),
        vec![MenuAction::ThrowCarried { primary: false }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &state,
            HitTarget::Outside,
            MouseClickButton::Left,
            false,
            300,
        ),
        None
    );
    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Panel, MouseClickButton::Left, false)
            .is_empty()
    );
}

#[test]
fn wrong_button_release_cancels_drag_and_swallows_follow_up_release() {
    let mut clicks = ContainerClickState::default();
    let state = inventory_state(stack(items::ITEM_STONE, 8), &[], &[]);

    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &state,
        HitTarget::Slot(9),
        MouseClickButton::Left,
        false,
        100,
    );
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(10)));
    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Slot(10), MouseClickButton::Right, false)
            .is_empty()
    );
    assert!(!clicks.is_dragging());
    assert_eq!(clicks.drag_preview(ScreenKind::Inventory, &state), None);

    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );

    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &state,
        HitTarget::Slot(9),
        MouseClickButton::Left,
        false,
        500,
    );
    assert_eq!(
        clicks.on_mouse_release(&state, HitTarget::Slot(9), MouseClickButton::Left, false),
        vec![MenuAction::Pickup {
            slot: 9,
            primary: true,
        }]
    );
}

#[test]
fn screen_open_switch_close_and_reset_swallow_stray_release() {
    let state = inventory_state(stack(items::ITEM_STONE, 8), &[], &[]);
    let mut clicks = ContainerClickState::default();

    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Slot(9), MouseClickButton::Left, false)
            .is_empty()
    );
    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Outside, MouseClickButton::Right, false)
            .is_empty()
    );

    let mut active_screen = Some((ScreenKind::Inventory, ActiveTarget::Inventory));
    let mut hovered_slot = Some(9);
    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &state,
        HitTarget::Slot(9),
        MouseClickButton::Left,
        false,
        100,
    );
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &state, HitTarget::Slot(10)));
    assert!(clicks.is_dragging());

    let closed = sync_active_screen(&mut active_screen, &mut clicks, &mut hovered_slot, None);
    assert!(closed.screen_changed && closed.closed_inventory);
    assert!(!clicks.is_dragging());
    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );

    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &state,
        HitTarget::Slot(9),
        MouseClickButton::Left,
        false,
        200,
    );
    clicks.reset();
    assert!(!clicks.is_dragging());
    assert!(
        clicks
            .on_mouse_release(&state, HitTarget::Slot(9), MouseClickButton::Left, false)
            .is_empty()
    );
}

#[test]
fn invalid_drag_targets_and_count_cap_are_skipped() {
    let mut clicks = ContainerClickState::default();
    let stone_2 = stack(items::ITEM_STONE, 2);
    let inv_state = inventory_state(
        stone_2,
        &[
            (0, stack(items::ITEM_DIRT, 4)),
            (1, stack(items::ITEM_STONE, 64)),
        ],
        &[],
    );

    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &inv_state,
        HitTarget::Slot(0),
        MouseClickButton::Left,
        false,
        100,
    );
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(0)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(5)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(9)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(10)));
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(11)));
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(12)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &inv_state, HitTarget::Slot(13)));
    assert_eq!(
        clicks.on_mouse_release(
            &inv_state,
            HitTarget::Slot(13),
            MouseClickButton::Left,
            false
        ),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 11 },
            MenuAction::QuickCraftAdd { slot: 12 },
            MenuAction::QuickCraftEnd,
        ]
    );

    let wb_state = inventory_state(stack(items::ITEM_STONE, 4), &[], &[]);
    clicks.on_mouse_press(
        ScreenKind::Workbench,
        &wb_state,
        HitTarget::Slot(0),
        MouseClickButton::Left,
        false,
        150,
    );
    assert!(!clicks.on_mouse_move(ScreenKind::Workbench, &wb_state, HitTarget::Slot(0)));
    assert!(clicks.on_mouse_move(ScreenKind::Workbench, &wb_state, HitTarget::Slot(1)));
    assert!(clicks.on_mouse_move(ScreenKind::Workbench, &wb_state, HitTarget::Slot(2)));
    assert_eq!(
        clicks.on_mouse_release(&wb_state, HitTarget::Slot(2), MouseClickButton::Left, false),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 1 },
            MenuAction::QuickCraftAdd { slot: 2 },
            MenuAction::QuickCraftEnd,
        ]
    );

    let helmet = ItemStack::try_new(items::ITEM_IRON_HELMET, 1, 165).unwrap();
    let boots = ItemStack::try_new(items::ITEM_IRON_BOOTS, 1, 195).unwrap();
    let helmet_empty = inventory_state(helmet.clone(), &[], &[]);
    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &helmet_empty,
        HitTarget::Slot(6),
        MouseClickButton::Left,
        false,
        200,
    );
    assert!(clicks.on_mouse_move(ScreenKind::Inventory, &helmet_empty, HitTarget::Slot(5)));
    assert!(!clicks.on_mouse_move(ScreenKind::Inventory, &helmet_empty, HitTarget::Slot(9)));
    assert_eq!(
        clicks.on_mouse_release(
            &helmet_empty,
            HitTarget::Panel,
            MouseClickButton::Left,
            false
        ),
        vec![MenuAction::Pickup {
            slot: 5,
            primary: true,
        }]
    );

    let helmet_full = inventory_state(helmet.clone(), &[], &[(0, helmet)]);
    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &helmet_full,
        HitTarget::Slot(5),
        MouseClickButton::Left,
        false,
        300,
    );
    assert!(
        clicks
            .on_mouse_release(
                &helmet_full,
                HitTarget::Panel,
                MouseClickButton::Left,
                false
            )
            .is_empty()
    );

    let boots_state = inventory_state(boots, &[], &[]);
    clicks.on_mouse_press(
        ScreenKind::Inventory,
        &boots_state,
        HitTarget::Slot(5),
        MouseClickButton::Left,
        false,
        350,
    );
    assert!(
        clicks
            .on_mouse_release(
                &boots_state,
                HitTarget::Panel,
                MouseClickButton::Left,
                false
            )
            .is_empty()
    );

    let furnace_stone = furnace_state(
        stack(items::ITEM_STONE, 4),
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
    );
    clicks.on_mouse_press(
        ScreenKind::Furnace,
        &furnace_stone,
        HitTarget::Slot(0),
        MouseClickButton::Left,
        false,
        400,
    );
    assert!(!clicks.on_mouse_move(ScreenKind::Furnace, &furnace_stone, HitTarget::Slot(1)));
    assert!(!clicks.on_mouse_move(ScreenKind::Furnace, &furnace_stone, HitTarget::Slot(2)));
    assert!(clicks.on_mouse_move(ScreenKind::Furnace, &furnace_stone, HitTarget::Slot(3)));
    assert_eq!(
        clicks.on_mouse_release(
            &furnace_stone,
            HitTarget::Slot(3),
            MouseClickButton::Left,
            false
        ),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 0 },
            MenuAction::QuickCraftAdd { slot: 3 },
            MenuAction::QuickCraftEnd,
        ]
    );

    let furnace_coal = furnace_state(
        stack(items::ITEM_COAL, 4),
        ItemStack::EMPTY,
        ItemStack::EMPTY,
        ItemStack::EMPTY,
    );
    clicks.on_mouse_press(
        ScreenKind::Furnace,
        &furnace_coal,
        HitTarget::Slot(0),
        MouseClickButton::Left,
        false,
        450,
    );
    assert!(clicks.on_mouse_move(ScreenKind::Furnace, &furnace_coal, HitTarget::Slot(1)));
    assert!(!clicks.on_mouse_move(ScreenKind::Furnace, &furnace_coal, HitTarget::Slot(2)));
    assert_eq!(
        clicks.on_mouse_release(
            &furnace_coal,
            HitTarget::Slot(1),
            MouseClickButton::Left,
            false
        ),
        vec![
            MenuAction::QuickCraftStart {
                mode: DragMode::EvenSplit,
            },
            MenuAction::QuickCraftAdd { slot: 0 },
            MenuAction::QuickCraftAdd { slot: 1 },
            MenuAction::QuickCraftEnd,
        ]
    );

    let full_stack_chest = chest_state(stack(items::ITEM_STONE, 64), &[]);
    clicks.on_mouse_press(
        ScreenKind::Chest,
        &full_stack_chest,
        HitTarget::Slot(0),
        MouseClickButton::Right,
        false,
        500,
    );
    for slot in 1..63u8 {
        assert!(clicks.on_mouse_move(ScreenKind::Chest, &full_stack_chest, HitTarget::Slot(slot)));
    }
    assert!(!clicks.on_mouse_move(ScreenKind::Chest, &full_stack_chest, HitTarget::Slot(63)));
    let chest_actions = clicks.on_mouse_release(
        &full_stack_chest,
        HitTarget::Slot(62),
        MouseClickButton::Right,
        false,
    );
    assert_eq!(chest_actions.len(), 65);
    assert_eq!(
        chest_actions.first(),
        Some(&MenuAction::QuickCraftStart {
            mode: DragMode::SingleEach,
        })
    );
    assert_eq!(chest_actions.last(), Some(&MenuAction::QuickCraftEnd));
}

#[test]
fn double_click_pickup_all_fires_immediately_without_starting_drag() {
    let mut clicks = ContainerClickState::default();
    let empty = inventory_state(ItemStack::EMPTY, &[], &[]);
    let carried = inventory_state(stack(items::ITEM_STONE, 8), &[], &[]);

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            100,
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true,
        })
    );
    assert!(
        clicks
            .on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &carried,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            220,
        ),
        Some(MenuAction::PickupAll { slot: 10 })
    );
    assert!(!clicks.is_dragging());
    assert!(
        clicks
            .on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            500,
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true,
        })
    );
    assert!(
        clicks
            .on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &carried,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            true,
            600,
        ),
        None
    );
    assert!(clicks.is_dragging());
    assert_eq!(
        clicks.on_mouse_release(&carried, HitTarget::Slot(10), MouseClickButton::Left, true),
        vec![MenuAction::QuickMove { slot: 10 }]
    );

    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            900,
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true,
        })
    );
    assert!(
        clicks
            .on_mouse_release(&empty, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );
    assert_eq!(
        clicks.on_mouse_press(
            ScreenKind::Inventory,
            &empty,
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            1020,
        ),
        Some(MenuAction::PickupAll { slot: 10 })
    );
    assert!(!clicks.is_dragging());
    assert!(
        clicks
            .on_mouse_release(&empty, HitTarget::Slot(10), MouseClickButton::Left, false)
            .is_empty()
    );
}
