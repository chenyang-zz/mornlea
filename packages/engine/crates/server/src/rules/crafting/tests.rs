use super::*;
use crate::contracts::InventoryRecord;
use domain::CraftingSize;
use domain::items::INVENTORY_SLOTS;

fn stack(item: u16, count: u8) -> ItemStack {
    ItemStack {
        item,
        count,
        durability: 0,
    }
}

/// Full-grid recovery credits every cell in slot order and returns the
/// grid to the personal size, so death settlement can drop the credited
/// pack through the ordinary per-slot discipline.
#[test]
fn repack_all_credits_nine_cells_and_restores_personal() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots[0] = stack(35, 60);
    before.crafting[0] = stack(35, 10);
    before.crafting[4] = stack(37, 5);
    before.crafting[8] = stack(35, 1);
    let after = repack_all(before).expect("roomy pack must absorb the grid");
    assert_eq!(after.crafting_size, CraftingSize::Personal);
    assert_eq!(after.crafting, [ItemStack::default(); CRAFTING_GRID_SLOTS]);
    assert_eq!(after.slots[0], stack(35, 64));
    assert_eq!(after.slots[1], stack(35, 7));
    assert_eq!(after.slots[2], stack(37, 5));
}

/// A pack with no room anywhere refuses the whole recovery instead of
/// crediting part of the grid: the caller keeps every cell and retries
/// on a later tick.
#[test]
fn repack_all_refuses_whole_when_pack_is_full() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots = [stack(1, 64); INVENTORY_SLOTS];
    before.crafting[3] = stack(1, 1);
    assert!(repack_all(before).is_none());
}

/// An empty grid always repacks: only the size returns to personal while
/// the pack passes through untouched.
#[test]
fn repack_all_empty_grid_only_resets_size() {
    let mut before = InventoryRecord::empty();
    before.crafting_size = CraftingSize::Workbench;
    before.slots[9] = stack(35, 3);
    let after = repack_all(before).expect("empty grid always repacks");
    assert_eq!(after.crafting_size, CraftingSize::Personal);
    assert_eq!(after.slots[9], stack(35, 3));
}
fn patch_authority() -> crate::state::AuthorityState {
    crate::state::AuthorityState::try_new(
        crate::contracts::ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
        7,
    )
    .unwrap()
}

#[test]
fn crafting_patch_stale_preimage_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let actor = ActorKey::Player(SessionKey::from_raw(1).unwrap());
    let before = InventoryRecord::empty();
    let current = before.with_selected(domain::HotbarSlot::new(2).unwrap());
    let after = before.with_selected(domain::HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current);
    assert_eq!(
        stage_patch(&mut context, actor, before, after),
        Err(ServerError::Internal {
            invariant: "crafting staging"
        })
    );
    assert_eq!(context.read().inventory(actor), Some(&current));
    assert!(context.events().is_empty());
}

#[test]
fn crafting_patch_non_owner_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let actor = ActorKey::Hostile(domain::HostileId::try_new(1).unwrap());
    let before = InventoryRecord::empty();
    let after = before.with_selected(domain::HotbarSlot::new(1).unwrap());
    assert_eq!(
        stage_patch(&mut context, actor, before, after),
        Err(ServerError::Internal {
            invariant: "crafting patch"
        })
    );
    assert!(context.events().is_empty());
}
#[test]
fn bench_stale_compound_remains_hard() {
    let mut authority = patch_authority();
    let mut context = TickContext::harness(&mut authority, crate::contracts::TickBudget::full());
    let session = SessionKey::from_raw(1).unwrap();
    let actor = ActorKey::Player(session);
    let before = InventoryRecord::empty();
    let current = before.with_selected(domain::HotbarSlot::new(2).unwrap());
    let after = before.with_selected(domain::HotbarSlot::new(1).unwrap());
    context.preload_inventory(actor, current);
    let result = stage_bench_effects(
        &mut context,
        vec![
            RuleEffect::Inventory(InventoryPatch::try_new(actor, before, after).unwrap()),
            RuleEffect::Viewer {
                session,
                view: None,
            },
        ],
    );
    assert_eq!(
        result,
        Err(ServerError::Internal {
            invariant: "bench staging"
        })
    );
    assert_eq!(context.read().inventory(actor), Some(&current));
    assert!(context.read().viewer(session).is_none());
    assert!(context.events().is_empty());
}
