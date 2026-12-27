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
    CraftingSize, CraftingState, CraftingStateParts, FurnaceState, FurnaceStateParts, HotbarSlot,
    InventoryState, InventoryStateParts, MenuAction, MenuTarget, RejectReason, items,
};

use crate::host::ui_mode::DesktopUiMode;

use super::input::{ActiveTarget, ContainerClickState, MouseClickButton, sync_active_screen};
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
            let (cx, cy) = layout.panel_to_screen(entry.x + 9.0, entry.y + 9.0);
            assert_eq!(layout.hit_test(cx, cy), HitTarget::Slot(entry.slot));
        }
        assert!(seen.into_iter().all(|v| v));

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

    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            true,
            100
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true
        })
    );
    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            false,
            240
        ),
        Some(MenuAction::PickupAll { slot: 10 })
    );
    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            false,
            300
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true
        })
    );
    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Slot(10),
            MouseClickButton::Left,
            false,
            false,
            600
        ),
        Some(MenuAction::Pickup {
            slot: 10,
            primary: true
        })
    );

    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Outside,
            MouseClickButton::Left,
            false,
            false,
            650
        ),
        Some(MenuAction::ThrowCarried { primary: true })
    );
    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Outside,
            MouseClickButton::Right,
            false,
            false,
            700
        ),
        Some(MenuAction::ThrowCarried { primary: false })
    );
    assert_eq!(
        clicks.on_mouse_press(HitTarget::Outside, MouseClickButton::Left, false, true, 720),
        None
    );

    assert_eq!(
        clicks.on_mouse_press(
            HitTarget::Slot(5),
            MouseClickButton::Right,
            false,
            true,
            800
        ),
        Some(MenuAction::Pickup {
            slot: 5,
            primary: false
        })
    );
    assert_eq!(
        clicks.on_mouse_press(HitTarget::Slot(5), MouseClickButton::Left, true, true, 850),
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
    hotbar[0] = stone;
    let mut backpack = [ItemStack::EMPTY; BACKPACK_SLOTS];
    backpack[0] = coal;
    let mut armor = [ItemStack::EMPTY; ARMOR_SLOTS];
    armor[0] = helmet;
    let inv = InventoryState::try_new(InventoryStateParts {
        selected: HotbarSlot::new(0).unwrap(),
        hotbar,
        backpack,
        armor,
        carried: ingot,
    })
    .unwrap();

    let wb_token =
        CraftingViewToken::try_new(epoch(), ConfirmedRevision::new(1), CraftingSize::Workbench)
            .unwrap();
    let mut grid = [ItemStack::EMPTY; 9];
    grid[0] = stone;
    let wb_state = CraftingState::try_new(CraftingStateParts {
        size: CraftingSize::Workbench,
        slots: grid,
        output: ingot,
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
    chest_items[4] = stone;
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
        input: stone,
        fuel: coal,
        output: ingot,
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

    let open = sync_active_screen(
        &mut active_screen,
        &mut clicks,
        &mut hovered_slot,
        Some((ScreenKind::Chest, ActiveTarget::Container(token_r1))),
    );
    assert!(open.screen_changed && open.became_open && open.now_open);

    hovered_slot = Some(4);
    assert_eq!(
        clicks.on_mouse_press(HitTarget::Slot(4), MouseClickButton::Left, false, true, 100),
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
            HitTarget::Slot(4),
            MouseClickButton::Left,
            false,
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
        clicks.on_mouse_press(HitTarget::Slot(4), MouseClickButton::Left, false, true, 220),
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
