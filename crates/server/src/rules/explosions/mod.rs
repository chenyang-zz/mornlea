use domain::{Dimension, HostileId, PrimedTntId};
use world::BlockInteraction;

use crate::core::contracts::{ActorKey, PhaseReport, SessionKey};

mod blast;
mod blocks;
mod entities;
mod non_actors;
mod rays;
mod tnt;

pub use blast::explode;
pub use rays::{calculate_exploded_positions, seen_percent};
pub use tnt::{DEFAULT_TNT_FUSE, DEFAULT_TNT_POWER, advance as advance_primed_tnt, prime_tnt};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplosionSource {
    PrimedTnt {
        id: PrimedTntId,
        owner: Option<ActorKey>,
    },
    Creeper {
        id: HostileId,
    },
    Bed,
}

impl ExplosionSource {
    pub(super) fn indirect_owner(self) -> Option<ActorKey> {
        match self {
            Self::PrimedTnt { owner, .. } => owner,
            Self::Creeper { .. } | Self::Bed => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExplosionSpec {
    pub dimension: Dimension,
    pub center: [f64; 3],
    pub radius: f32,
    pub interaction: BlockInteraction,
    pub fire: bool,
    pub source: ExplosionSource,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExplosionOutcome {
    pub blocks_broken: usize,
    pub tnt_primed: usize,
    pub fires_placed: usize,
    pub damaged_players: Vec<SessionKey>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TntStepOutcome {
    pub report: PhaseReport,
    pub damaged_players: Vec<SessionKey>,
}
