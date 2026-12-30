use ::client::contracts::FamilyOperation;
use ::client::presentation::frame::{ActorDetail, ActorId, ActorKind, ActorRecord};
use domain::{HostileId, PassiveId};
use protocol::{
    HOSTILE_KIND_BONE_THROWER, HOSTILE_KIND_CREEPER, HOSTILE_KIND_NIGHTWALKER,
    PASSIVE_KIND_CHICKEN, PASSIVE_KIND_COW,
};

use super::interpolate::{
    SlotPool, SmoothPose, actor_dimension_i64, finite_angle, finite_pos, finite_vel,
};

mod visuals;
pub(crate) use visuals::MobVisuals;

pub(crate) const MAX_HOSTILES: usize = 64;
pub(crate) const MAX_PASSIVES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostileArchetype {
    Nightwalker,
    BoneThrower,
    Creeper,
}

impl HostileArchetype {
    pub(crate) fn from_wire(code: u8) -> Self {
        match code {
            HOSTILE_KIND_BONE_THROWER => Self::BoneThrower,
            HOSTILE_KIND_CREEPER => Self::Creeper,
            HOSTILE_KIND_NIGHTWALKER => Self::Nightwalker,
            _ => Self::Nightwalker,
        }
    }

    pub(crate) fn height(self) -> f32 {
        match self {
            Self::Nightwalker => 1.95,
            Self::BoneThrower => 1.99,
            Self::Creeper => 1.7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HostileEntry {
    pub id: HostileId,
    pub dimension: i64,
    pub archetype: HostileArchetype,
    pub health: u8,
    pub pose: SmoothPose,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PassiveArchetype {
    Cow,
    Chicken,
}

impl PassiveArchetype {
    pub(crate) fn from_wire(code: u8) -> Self {
        match code {
            PASSIVE_KIND_CHICKEN => Self::Chicken,
            PASSIVE_KIND_COW => Self::Cow,
            _ => Self::Cow,
        }
    }

    pub(crate) fn half_width(self) -> f32 {
        match self {
            Self::Cow => 0.45,
            Self::Chicken => 0.2,
        }
    }

    pub(crate) fn height(self) -> f32 {
        match self {
            Self::Cow => 1.4,
            Self::Chicken => 0.7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PassiveEntry {
    pub id: PassiveId,
    pub dimension: i64,
    pub archetype: PassiveArchetype,
    pub health: Option<u8>,
    pub pose: SmoothPose,
}

pub(crate) struct MobPoolState {
    hostiles: SlotPool<HostileId, HostileEntry>,
    passives: SlotPool<PassiveId, PassiveEntry>,
}

impl Default for MobPoolState {
    fn default() -> Self {
        Self {
            hostiles: SlotPool::new(MAX_HOSTILES),
            passives: SlotPool::new(MAX_PASSIVES),
        }
    }
}

impl MobPoolState {
    #[cfg(test)]
    pub(crate) fn hostile_count(&self) -> usize {
        self.hostiles.active_count()
    }

    #[cfg(test)]
    pub(crate) fn passive_count(&self) -> usize {
        self.passives.active_count()
    }

    #[cfg(test)]
    pub(crate) fn hostile(&self, id: HostileId) -> Option<(usize, &HostileEntry)> {
        self.hostiles.get(&id)
    }

    #[cfg(test)]
    pub(crate) fn passive(&self, id: PassiveId) -> Option<(usize, &PassiveEntry)> {
        self.passives.get(&id)
    }

    pub(crate) fn hostiles(&self) -> &SlotPool<HostileId, HostileEntry> {
        &self.hostiles
    }

    pub(crate) fn passives(&self) -> &SlotPool<PassiveId, PassiveEntry> {
        &self.passives
    }

    pub(crate) fn clear(&mut self) {
        self.hostiles.clear();
        self.passives.clear();
    }

    pub(crate) fn apply_record(&mut self, record: &ActorRecord) {
        match record.kind() {
            ActorKind::Hostile => self.apply_hostile(record),
            ActorKind::Passive => self.apply_passive(record),
            _ => {}
        }
    }

    fn apply_hostile(&mut self, record: &ActorRecord) {
        let ActorId::Hostile(id) = *record.id() else {
            return;
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.hostiles.remove(&id);
            return;
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return;
        };
        let yaw = finite_angle(record.yaw());
        let vel = finite_vel(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let (archetype, health) = match record.detail() {
            Some(ActorDetail::Hostile { archetype, health }) => {
                (HostileArchetype::from_wire(*archetype), *health)
            }
            _ => (HostileArchetype::Nightwalker, 20),
        };
        self.hostiles.upsert(
            id,
            || HostileEntry {
                id,
                dimension,
                archetype,
                health,
                pose: SmoothPose::spawned(pos, yaw, 0.0),
            },
            |entry| {
                if health < entry.health {
                    entry.pose.trigger_hit_flash();
                }
                entry.dimension = dimension;
                entry.archetype = archetype;
                entry.health = health;
                entry.pose.apply_target(pos, yaw, 0.0, vel, false);
            },
        );
    }

    fn apply_passive(&mut self, record: &ActorRecord) {
        let ActorId::Passive(id) = *record.id() else {
            return;
        };
        if record.header().operation() == FamilyOperation::Remove {
            self.passives.remove(&id);
            return;
        }
        let Some(pos) = record.position().and_then(finite_pos) else {
            return;
        };
        let yaw = finite_angle(record.yaw());
        let vel = finite_vel(record.velocity());
        let dimension = actor_dimension_i64(record.dimension());
        let (archetype, health) = match record.detail() {
            Some(ActorDetail::Passive {
                archetype, health, ..
            }) => (archetype.map(PassiveArchetype::from_wire), *health),
            _ => (None, None),
        };
        self.passives.upsert(
            id,
            || PassiveEntry {
                id,
                dimension,
                archetype: archetype.unwrap_or(PassiveArchetype::Cow),
                health,
                pose: SmoothPose::spawned(pos, yaw, 0.0),
            },
            |entry| {
                if let (Some(prev), Some(curr)) = (entry.health, health)
                    && curr < prev
                {
                    entry.pose.trigger_hit_flash();
                }
                entry.dimension = dimension;
                if let Some(kind) = archetype {
                    entry.archetype = kind;
                }
                if health.is_some() {
                    entry.health = health;
                }
                entry.pose.apply_target(pos, yaw, 0.0, vel, false);
            },
        );
    }

    pub(crate) fn step(&mut self, dt: f32) {
        for (_, entry) in self.hostiles.iter_mut() {
            entry.pose.step(dt);
        }
        for (_, entry) in self.passives.iter_mut() {
            entry.pose.step(dt);
        }
    }
}
