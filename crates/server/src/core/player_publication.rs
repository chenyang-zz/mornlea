use domain::mining::MINING_DESTROY_DELAY;
use domain::{
    ActiveMining, ActiveMiningParts, MiningState, PlayerState, PlayerStateParts, SurvivalState,
    SurvivalStateParts, WorldState, WorldStateParts,
};

use super::contracts::{
    ActorBody, ActorLifecycle, ActorRecord, ActorRuntime, EnvironmentState, InventoryRecord,
    MiningEntry, MiningProgress, ServerError,
};
use crate::rules::environment::{ambient_temperature_in_biome, season_at, season_progress_at};
use crate::rules::inventory::armor_points;

pub(crate) fn project(
    tick: u64,
    input_sequence: u64,
    actor: &ActorRecord,
    inventory: Option<&InventoryRecord>,
    runtime: Option<&ActorRuntime>,
    mining: Option<&MiningProgress>,
    environment: &EnvironmentState,
    biome: Option<domain::BiomeId>,
) -> Result<PlayerState, ServerError> {
    let ActorBody::Player(body) = &actor.body else {
        return Err(ServerError::InvalidInput {
            field: "player_publication",
        });
    };
    let mining = match mining {
        None => Ok(MiningState::Idle),
        Some(progress) if progress.actor == actor.key && progress.dimension == actor.dimension => {
            match progress.state {
                MiningEntry::Cooldown { remaining }
                    if (1..=MINING_DESTROY_DELAY).contains(&remaining) =>
                {
                    Ok(MiningState::Cooldown(remaining))
                }
                MiningEntry::Cooldown { .. } => Err(ServerError::InvalidInput {
                    field: "mining_publication",
                }),
                MiningEntry::Active {
                    target,
                    progress,
                    harvestable,
                    ..
                } => ActiveMining::try_new(ActiveMiningParts {
                    target,
                    progress,
                    harvestable,
                })
                .map(MiningState::Active)
                .map_err(|_| ServerError::InvalidInput {
                    field: "mining_publication",
                }),
            }
        }
        Some(_) => Err(ServerError::InvalidInput {
            field: "mining_publication",
        }),
    }?;
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health: actor.survival.health(),
        oxygen: actor.survival.oxygen(),
        hunger: actor.survival.hunger(),
        saturation_zero: runtime
            .map_or(body.saturation == 0.0, |runtime| runtime.saturation == 0.0),
        armor_points: armor_points(inventory.map_or(&body.armor, |inventory| &inventory.armor)),
        attack_ticker: runtime.map_or(domain::combat::MAX_ATTACK_TICKER, |runtime| {
            runtime
                .combat
                .attack_ticker
                .min(u32::from(domain::combat::MAX_ATTACK_TICKER)) as u8
        }),
        freeze_ticks: runtime.map_or(0, |runtime| {
            runtime.freeze_ticks.min(domain::survival::MAX_FREEZE_TICKS) as u8
        }),
    })
    .map_err(|_| ServerError::InvalidInput {
        field: "player_publication",
    })?;
    let world = WorldState::try_new(WorldStateParts {
        day_phase_offset: environment.day_phase_offset,
        world_time_ticks: environment.world_time,
        weather: environment.weather,
        season: season_at(environment.world_time, environment.season_offset),
        season_progress: season_progress_at(environment.world_time, environment.season_offset),
        temperature: ambient_temperature_in_biome(
            environment,
            actor.dimension,
            actor.motion.position().get()[1],
            biome,
        ),
    })
    .map_err(|_| ServerError::InvalidInput {
        field: "player_publication",
    })?;
    Ok(PlayerState::new(PlayerStateParts {
        server_tick: tick,
        last_input_sequence: input_sequence,
        dimension: actor.dimension,
        motion: actor.motion,
        look: actor.look,
        locomotion: runtime.map_or_else(domain::LocomotionState::default, |r| r.locomotion),
        ready: actor.lifecycle == ActorLifecycle::Active,
        reset: runtime.is_some_and(|runtime| runtime.reset),
        mining,
        survival,
        world,
    }))
}
