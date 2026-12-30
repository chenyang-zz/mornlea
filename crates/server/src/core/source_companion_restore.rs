use super::actor_placement::RestoreCandidate;
use super::actor_projection::project_companion;
use super::contracts::{
    ActorAux, ActorBody, ActorKey, ActorLifecycle, ActorRecord, ActorRuntime, InventoryRecord,
    RuleEffect, ServerError,
};
use super::pending_restore::{PendingRestore, RestoreKind, RestoreProgress};
use super::state::{ResidentTickState, TickContext};
use domain::{
    ChunkPos, CompanionId, CraftingSize, Dimension, FiniteVec3, HotbarSlot, LookAngles,
    MotionState, MotionStateParts, SurvivalState, SurvivalStateParts,
};
use std::collections::BTreeMap;
use storage::{
    BACKPACK_SLOTS, CompanionBody, HOTBAR_SLOTS, Inventory, ItemStack, StoredCompanionTask,
};

#[derive(Default)]
pub(crate) struct SourceCompanionBook {
    pub(crate) entries: BTreeMap<CompanionId, PendingRestore>,
}

pub(crate) struct PreparedCompanion {
    pub(crate) actor: ActorRecord,
    pub(crate) runtime: ActorRuntime,
    pub(crate) inventory: InventoryRecord,
    pub(crate) restore: PendingRestore,
}

const BODY: ServerError = ServerError::InvalidInput {
    field: "actor_save",
};

fn neutral_survival() -> Result<SurvivalState, ServerError> {
    SurvivalState::try_new(SurvivalStateParts {
        health: 20,
        oxygen: 300,
        hunger: 20,
        saturation_zero: true,
        armor_points: 0,
        attack_ticker: domain::combat::MAX_ATTACK_TICKER,
        freeze_ticks: 0,
    })
    .map_err(|_| BODY)
}

pub(crate) fn anchor_body(id: CompanionId, dimension: i32, anchor: ChunkPos) -> CompanionBody {
    CompanionBody {
        id: storage::PlayerId::from_bytes(id.bytes()),
        dimension,
        position: [
            (anchor.x() as f32) * 16.0 + 0.5,
            321.0,
            (anchor.z() as f32) * 16.0 + 0.5,
        ],
        yaw: 0.0,
        pitch: 0.0,
        inventory: Inventory::default(),
    }
}

pub(crate) fn prepare(
    id: CompanionId,
    anchor: ChunkPos,
    body: Option<CompanionBody>,
) -> Result<PreparedCompanion, ServerError> {
    let supplied = body.is_some();
    let body = body.unwrap_or_else(|| anchor_body(id, 0, anchor));
    if body.id.to_bytes() != id.bytes() {
        return Err(ServerError::InvalidInput {
            field: "source_companion_body",
        });
    }
    if body.dimension != 0 {
        return Err(BODY);
    }
    let position = FiniteVec3::try_new(body.position).map_err(|_| BODY)?;
    let motion = MotionState::new(MotionStateParts {
        position,
        velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| BODY)?,
        on_ground: false,
    });
    let look = LookAngles::try_new(body.yaw, body.pitch).map_err(|_| BODY)?;
    let survival = neutral_survival()?;
    let pending = ActorRecord::try_new(
        ActorKey::Companion(id),
        ActorLifecycle::Pending,
        Dimension::OVERWORLD,
        motion,
        look,
        survival,
        ActorBody::Companion(body.clone()),
    )
    .map_err(|_| BODY)?;
    let mut slots = [ItemStack::EMPTY; 36];
    slots[0..HOTBAR_SLOTS].clone_from_slice(&body.inventory.hotbar.slots);
    slots[HOTBAR_SLOTS..HOTBAR_SLOTS + BACKPACK_SLOTS].clone_from_slice(&body.inventory.backpack);
    let selected = HotbarSlot::new(body.inventory.hotbar.selected).map_err(|_| BODY)?;
    let inventory = InventoryRecord::try_new(
        slots,
        selected,
        [ItemStack::EMPTY; 4],
        [ItemStack::EMPTY; 9],
        CraftingSize::Personal,
    )
    .map_err(|_| BODY)?;
    let canonical = project_companion(&pending, Some(&inventory))?;
    let actor = ActorRecord::try_new(
        ActorKey::Companion(id),
        ActorLifecycle::Pending,
        Dimension::OVERWORLD,
        motion,
        look,
        survival,
        ActorBody::Companion(canonical),
    )
    .map_err(|_| BODY)?;
    let runtime = ActorRuntime {
        key: ActorKey::Companion(id),
        controls: None,
        locomotion: domain::LocomotionState::default(),
        has_view: false,
        reset: false,
        combat: Default::default(),
        hurt_cooldown: 0,
        burn_cooldown: 0,
        air_supply: domain::survival::MAX_AIR_SUPPLY,
        fall_distance: 0.0,
        exhaustion: 0.0,
        saturation: 0.0,
        food_timer: 0,
        peaceful_tick: 0,
        freeze_ticks: 0,
        eating: None,
        bow: None,
        path: None,
        drag: None,
        item_cooldowns: domain::ItemCooldowns::default(),
        aux: ActorAux::Companion {
            generation: 0,
            attempt: 0,
            task: StoredCompanionTask::default(),
            mining_target: None,
            completed_mine: None,
        },
    };
    let candidates = if supplied {
        vec![RestoreCandidate {
            dimension: Dimension::OVERWORLD,
            position: body.position,
            require_support: false,
        }]
    } else {
        Vec::new()
    };
    Ok(PreparedCompanion {
        actor,
        runtime,
        inventory,
        restore: PendingRestore::try_new(
            RestoreKind::Companion,
            Dimension::OVERWORLD,
            anchor,
            16,
            candidates,
        )?,
    })
}

pub(crate) fn advance(
    book: &mut SourceCompanionBook,
    context: &mut TickContext<'_>,
) -> Result<(), ServerError> {
    for (id, entry) in book.entries.iter_mut() {
        let effects = {
            let view = context.read();
            let key = ActorKey::Companion(*id);
            let actor = view.actor(key).ok_or(ServerError::Internal {
                invariant: "source companion registration",
            })?;
            let runtime = view.runtime(key).ok_or(ServerError::Internal {
                invariant: "source companion registration",
            })?;
            view.inventory(key).ok_or(ServerError::Internal {
                invariant: "source companion registration",
            })?;
            if actor.key != key
                || !matches!(actor.body, ActorBody::Companion(_))
                || runtime.key != key
                || !matches!(runtime.aux, ActorAux::Companion { .. })
            {
                return Err(ServerError::Internal {
                    invariant: "source companion registration",
                });
            }
            if actor.lifecycle != ActorLifecycle::Pending {
                continue;
            }
            let environment = view.environment().ok_or(ServerError::Internal {
                invariant: "source companion environment",
            })?;
            let progress = entry.advance(&view, environment.tunables.eye_height())?;
            let RestoreProgress::Activated(chosen) = progress else {
                continue;
            };
            let mut actor = actor.clone();
            actor.dimension = chosen.dimension;
            actor.lifecycle = ActorLifecycle::Active;
            actor.motion = MotionState::new(MotionStateParts {
                position: FiniteVec3::try_new(chosen.position).map_err(|_| {
                    ServerError::Internal {
                        invariant: "source companion activation",
                    }
                })?,
                velocity: FiniteVec3::try_new([0.0; 3]).map_err(|_| ServerError::Internal {
                    invariant: "source companion activation",
                })?,
                on_ground: chosen.on_ground,
            });
            let mut runtime = runtime.clone();
            runtime.controls = None;
            runtime.fall_distance = 0.0;
            runtime.reset = true;
            vec![RuleEffect::Actor(actor), RuleEffect::Runtime(runtime)]
        };
        context
            .stage(RuleEffect::Compound(effects))
            .map_err(|_| ServerError::Internal {
                invariant: "source companion activation",
            })?;
        context.discard_source_companion_actions(*id);
    }
    Ok(())
}

pub(crate) fn finish_publication(book: &SourceCompanionBook, residents: &mut ResidentTickState) {
    for id in book.entries.keys() {
        let key = ActorKey::Companion(*id);
        let active = residents
            .actors
            .iter()
            .any(|actor| actor.key == key && actor.lifecycle == ActorLifecycle::Active);
        if !active {
            continue;
        }
        if let Some(runtime) = residents.runtimes.get_mut(&key) {
            runtime.reset = false;
        }
    }
}
