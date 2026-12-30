use domain::{
    CooldownGroup, Event, EventRecipient, ItemCooldown, RoutedEvent, effective_use_cooldown_parts,
};
use storage::ItemStack;

use crate::core::contracts::{ActorKey, ActorRuntime, RuleEffect, ServerError, SessionKey};
use crate::core::state::{AuthorityReadView, TickContext};

pub fn is_storage_stack_on_cooldown(
    view: &AuthorityReadView<'_>,
    actor: ActorKey,
    stack: &ItemStack,
) -> bool {
    let Some(group) =
        CooldownGroup::for_item_and_components(stack.item, stack.components.as_deref())
    else {
        return false;
    };
    view.runtime(actor)
        .is_some_and(|runtime| runtime.item_cooldowns.is_on_cooldown(&group))
}

pub fn emit_cooldown(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    group: CooldownGroup,
    duration_ticks: u32,
) -> Result<(), ServerError> {
    let update =
        ItemCooldown::try_new(group, duration_ticks).map_err(|_| ServerError::Internal {
            invariant: "item cooldown update",
        })?;
    ctx.emit(RoutedEvent::new(
        EventRecipient::Session(session.get()),
        Event::ItemCooldown(update),
    ))
}

pub fn emit_cleared(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    groups: Vec<CooldownGroup>,
) -> Result<(), ServerError> {
    for group in groups {
        emit_cooldown(ctx, session, group, 0)?;
    }
    Ok(())
}

/// Applies a stack's configured cooldown to `runtime` before the caller stages it.
pub fn apply_stack_cooldown_to_runtime(
    runtime: &mut ActorRuntime,
    stack: &ItemStack,
) -> Result<Option<(CooldownGroup, u32)>, ServerError> {
    let Some(cooldown) = effective_use_cooldown_parts(stack.item, stack.components.as_deref())
    else {
        return Ok(None);
    };
    let Some(group) =
        CooldownGroup::for_item_and_components(stack.item, stack.components.as_deref())
    else {
        return Ok(None);
    };
    let duration_ticks = cooldown.duration_ticks();
    if duration_ticks == 0 {
        return Ok(None);
    }
    runtime
        .item_cooldowns
        .add(group.clone(), duration_ticks)
        .map_err(|_| ServerError::InvalidInput {
            field: "item_cooldowns",
        })?;
    Ok(Some((group, duration_ticks)))
}

/// Advances a player's active cooldowns by one tick; skips staging when empty.
pub fn tick_player(ctx: &mut TickContext<'_>, session: SessionKey) -> Result<(), ServerError> {
    let actor = ActorKey::Player(session);
    let Some(mut runtime) = ctx.read().runtime(actor).cloned() else {
        return Ok(());
    };
    if runtime.item_cooldowns.is_empty() {
        return Ok(());
    }
    let expired = runtime.item_cooldowns.tick();
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "item cooldown tick",
        })?;
    emit_cleared(ctx, session, expired)
}

pub fn start_cooldown(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    group: CooldownGroup,
    duration_ticks: u32,
) -> Result<(), ServerError> {
    let actor = ActorKey::Player(session);
    let Some(mut runtime) = ctx.read().runtime(actor).cloned() else {
        return Ok(());
    };
    runtime
        .item_cooldowns
        .add(group.clone(), duration_ticks)
        .map_err(|_| ServerError::InvalidInput {
            field: "item_cooldowns",
        })?;
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "item cooldown start",
        })?;
    emit_cooldown(ctx, session, group, duration_ticks)
}

pub fn start_storage_stack_cooldown(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
    stack: &ItemStack,
) -> Result<(), ServerError> {
    let Some(cooldown) = effective_use_cooldown_parts(stack.item, stack.components.as_deref())
    else {
        return Ok(());
    };
    let duration_ticks = cooldown.duration_ticks();
    if duration_ticks == 0 {
        return Ok(());
    }
    let Some(group) =
        CooldownGroup::for_item_and_components(stack.item, stack.components.as_deref())
    else {
        return Ok(());
    };
    start_cooldown(ctx, session, group, duration_ticks)
}

pub fn clear_player_cooldowns(
    ctx: &mut TickContext<'_>,
    session: SessionKey,
) -> Result<(), ServerError> {
    let actor = ActorKey::Player(session);
    let Some(mut runtime) = ctx.read().runtime(actor).cloned() else {
        return Ok(());
    };
    if runtime.item_cooldowns.is_empty() {
        return Ok(());
    }
    let cleared = runtime.item_cooldowns.clear();
    ctx.stage(RuleEffect::Runtime(runtime))
        .map_err(|_| ServerError::Internal {
            invariant: "item cooldown clear",
        })?;
    emit_cleared(ctx, session, cleared)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use domain::items::{ITEM_APPLE, ITEM_STONE, ItemComponents, ResourceId, UseCooldown};

    use super::*;
    use crate::core::contracts::{ActorAux, CombatRuntime, ServerLimits, TickBudget};
    use crate::core::state::AuthorityState;

    fn authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap()
    }

    fn base_runtime(session: SessionKey) -> ActorRuntime {
        ActorRuntime {
            key: ActorKey::Player(session),
            controls: None,
            locomotion: domain::LocomotionState::default(),
            has_view: true,
            reset: false,
            combat: CombatRuntime::default(),
            hurt_cooldown: 0,
            burn_cooldown: 0,
            air_supply: domain::survival::MAX_AIR_SUPPLY,
            fall_distance: 0.0,
            exhaustion: 0.0,
            saturation: 5.0,
            food_timer: 0,
            peaceful_tick: 0,
            freeze_ticks: 0,
            eating: None,
            bow: None,
            path: None,
            drag: None,
            item_cooldowns: domain::ItemCooldowns::default(),
            aux: ActorAux::Player {
                respawn: None,
                workbench: None,
            },
        }
    }

    #[test]
    fn empty_cooldowns_skip_staging_and_active_shared_group_expires_and_clears() {
        let mut authority = authority();
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        let session = SessionKey::from_raw(1).unwrap();
        let actor = ActorKey::Player(session);
        ctx.stage(RuleEffect::Runtime(base_runtime(session)))
            .unwrap();

        // Idle tick emits no cooldown events.
        tick_player(&mut ctx, session).unwrap();
        assert!(ctx.events().is_empty());

        let shared = ResourceId::try_new("mornlea:snack").unwrap();
        let apple = ItemStack::with_components(
            ITEM_APPLE,
            1,
            0,
            Some(Arc::new(ItemComponents::default().with_use_cooldown(
                UseCooldown::try_new(2, Some(shared.clone())).unwrap(),
            ))),
        );
        let stone = ItemStack::with_components(
            ITEM_STONE,
            1,
            0,
            Some(Arc::new(ItemComponents::default().with_use_cooldown(
                UseCooldown::try_new(2, Some(shared.clone())).unwrap(),
            ))),
        );

        start_storage_stack_cooldown(&mut ctx, session, &apple).unwrap();
        assert!(is_storage_stack_on_cooldown(&ctx.read(), actor, &apple));
        assert!(is_storage_stack_on_cooldown(&ctx.read(), actor, &stone));
        assert_eq!(ctx.events().len(), 1);
        assert_eq!(
            ctx.events()[0].event(),
            &Event::ItemCooldown(
                ItemCooldown::try_new(CooldownGroup::Named(shared.clone()), 2).unwrap()
            )
        );

        tick_player(&mut ctx, session).unwrap();
        assert!(is_storage_stack_on_cooldown(&ctx.read(), actor, &stone));
        assert_eq!(ctx.events().len(), 1);

        tick_player(&mut ctx, session).unwrap();
        assert!(!is_storage_stack_on_cooldown(&ctx.read(), actor, &apple));
        assert_eq!(ctx.events().len(), 2);
        assert_eq!(
            ctx.events()[1].event(),
            &Event::ItemCooldown(ItemCooldown::clear(CooldownGroup::Named(shared.clone())))
        );

        start_storage_stack_cooldown(&mut ctx, session, &stone).unwrap();
        clear_player_cooldowns(&mut ctx, session).unwrap();
        assert!(!is_storage_stack_on_cooldown(&ctx.read(), actor, &stone));
        assert_eq!(ctx.events().len(), 4);
        assert_eq!(
            ctx.events()[3].event(),
            &Event::ItemCooldown(ItemCooldown::clear(CooldownGroup::Named(shared)))
        );
    }

    #[test]
    fn components_preserved_across_menu_drop_furnace_and_player_save() {
        use domain::items::{
            ITEM_COAL, ITEM_IRON_INGOT, ITEM_RAW_IRON, ITEM_STONE, ItemCustomName,
        };
        use domain::{BlockPos, ChunkPos, Dimension, FiniteVec3, MenuAction, MenuTarget};
        use storage::FurnaceSlot;

        use crate::core::actor_projection::project_player;
        use crate::core::contracts::{
            ActorBody, ActorLifecycle, ActorRecord, ChunkKey, DropBatch, DropSource,
            InventoryRecord,
        };
        use crate::rules::furnaces::step_furnace_slot;
        use crate::rules::menu::MenuSession;

        let comp_a = Arc::new(
            ItemComponents::default().with_custom_name(ItemCustomName::try_new("Alpha").unwrap()),
        );
        let comp_b = Arc::new(
            ItemComponents::default().with_custom_name(ItemCustomName::try_new("Beta").unwrap()),
        );
        let alpha = ItemStack::with_components(ITEM_STONE, 2, 0, Some(comp_a.clone()));
        let beta = ItemStack::with_components(ITEM_STONE, 2, 0, Some(comp_b));

        // Menu split preserves components and refuses merging differing components.
        let mut inv = InventoryRecord::empty();
        inv.slots[0] = alpha.clone();
        inv.slots[1] = beta.clone();
        let mut menu = MenuSession::new(MenuTarget::Inventory, inv, None, None).unwrap();
        menu.apply_action(MenuAction::Pickup {
            slot: 36,
            primary: false,
        })
        .unwrap();
        assert_eq!(menu.inventory.carried.count, 1);
        assert!(menu.inventory.carried.same_components(&alpha));
        assert!(menu.inventory.slots[0].same_components(&alpha));
        // Swapping differing components keeps each stack's component payload intact.
        menu.apply_action(MenuAction::Pickup {
            slot: 37,
            primary: true,
        })
        .unwrap();
        assert_eq!(menu.inventory.carried.count, 2);
        assert!(menu.inventory.carried.same_components(&beta));
        assert_eq!(menu.inventory.slots[1].count, 1);
        assert!(menu.inventory.slots[1].same_components(&alpha));

        // Drop staging merges identical components and separates differing components.
        let mut authority = authority();
        let mut ctx = TickContext::harness(&mut authority, TickBudget::full());
        let key = ChunkKey {
            dimension: Dimension::OVERWORLD,
            pos: ChunkPos::new(0, 0),
        };
        ctx.preload_block(
            crate::core::contracts::BlockObservation::try_new(
                key,
                1,
                1,
                BlockPos::new(0, 64, 0),
                0,
            )
            .unwrap(),
        );
        let origin = FiniteVec3::try_new([0.5, 64.5, 0.5]).unwrap();
        let batch = DropBatch::try_new(
            DropSource::System {
                rule: crate::core::contracts::SystemRule::Support,
                tick: 1,
                target: BlockPos::new(0, 64, 0),
            },
            Dimension::OVERWORLD,
            origin,
            vec![alpha.clone(), alpha.clone(), beta.clone()],
            10,
        )
        .unwrap();
        ctx.stage(RuleEffect::Drops(batch)).unwrap();
        let view = ctx.read();
        let drops = view.drops(key);
        assert_eq!(drops.len(), 2);
        assert_eq!(drops[0].stack.count, 4);
        assert!(drops[0].stack.same_components(&alpha));
        assert_eq!(drops[1].stack.count, 2);
        assert!(drops[1].stack.same_components(&beta));

        // Furnace refuses to merge smelted output onto a component-bearing stack.
        let mut furnace = FurnaceSlot {
            generation: 1,
            active: true,
            block_index: 0,
            input: ItemStack::plain(ITEM_RAW_IRON, 1, 0),
            fuel: ItemStack::plain(ITEM_COAL, 1, 0),
            output: ItemStack::with_components(ITEM_IRON_INGOT, 1, 0, Some(comp_a)),
            burn_ticks: 10,
            burn_total: 10,
            progress_ticks: 199,
        };
        let _ = step_furnace_slot(&mut furnace, 200, 200);
        assert_eq!(furnace.output.count, 1);
        assert_eq!(furnace.input.count, 1);

        // PlayerSave projection + storage round-trip preserves components.
        let session = SessionKey::from_raw(1).unwrap();
        let player_id =
            storage::PlayerId::from_bytes([1, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0]);
        let save = storage::PlayerSave {
            player_id,
            revision: 1,
            display_name: "Ada".into(),
            current: storage::PlayerLocation {
                dimension: 0,
                position: [0.5, 64.0, 0.5],
            },
            safe: None,
            yaw: 0.0,
            pitch: 0.0,
            inventory: storage::Inventory::default(),
            health: 20.0,
            hunger: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            respawn_present: false,
            respawn_dimension: 0,
            respawn_position: [0.0; 3],
            armor: [ItemStack::EMPTY; 4],
        };
        let actor = ActorRecord::try_new(
            ActorKey::Player(session),
            ActorLifecycle::Active,
            Dimension::OVERWORLD,
            domain::MotionState::new(domain::MotionStateParts {
                position: FiniteVec3::try_new([0.5, 64.0, 0.5]).unwrap(),
                velocity: FiniteVec3::try_new([0.0; 3]).unwrap(),
                on_ground: true,
            }),
            domain::LookAngles::try_new(0.0, 0.0).unwrap(),
            domain::SurvivalState::try_new(domain::SurvivalStateParts {
                health: 20,
                hunger: 20,
                oxygen: 300,
                saturation_zero: false,
                armor_points: 0,
                attack_ticker: domain::combat::MAX_ATTACK_TICKER,
                freeze_ticks: 0,
            })
            .unwrap(),
            ActorBody::Player(save),
        )
        .unwrap();
        let projected = project_player(&actor, Some(&menu.inventory), None, 2).unwrap();
        let wire = storage::encode_player(&projected).unwrap();
        let decoded = storage::decode_player(player_id, &wire).unwrap();
        assert_eq!(decoded.inventory.hotbar.slots[0], menu.inventory.slots[0]);
        assert!(decoded.inventory.hotbar.slots[0].same_components(&alpha));
        assert!(decoded.inventory.hotbar.slots[1].same_components(&alpha));
    }
}
