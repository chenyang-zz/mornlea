//! Bounded latest actor values and immutable selected save targets.
//!
//! Eligibility and pinning belong to source lifecycle callers. This owner
//! performs no I/O, captures no actors and allocates no tickets; the scheduler
//! retains retry timing while exact selected targets stay charged here.

use std::collections::BTreeMap;

use domain::PlayerId;
use storage::{
    companions_encoded_len, hostile_mobs_encoded_len, passive_mobs_encoded_len, player_encoded_len,
};

use super::contracts::{
    OwnedSnapshot, Resource, SaveBudget, SaveKey, SaveMode, SaveStats, SaveUrgency, SaveValue,
    ServerError, ServerPhase,
};

mod flight;
mod validation;
use validation::{canonical, exact_value, stamp};

/// Retained player records, online or departed, the ledger may hold.
pub(crate) const PLAYER_KEYS: usize = 16;
const INVALID: ServerError = ServerError::InvalidInput {
    field: "actor_save",
};
const IDENTITY: ServerError = ServerError::Internal {
    invariant: "actor save identity",
};

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Key {
    Player([u8; 16]),
    Companions,
    Hostiles,
    Passives,
}

impl Key {
    fn from_save(key: &SaveKey) -> Option<Self> {
        match key {
            SaveKey::Player(id) => Some(Self::Player(id.bytes())),
            SaveKey::Companions => Some(Self::Companions),
            SaveKey::Hostiles => Some(Self::Hostiles),
            SaveKey::Passives => Some(Self::Passives),
            _ => None,
        }
    }

    fn save(self) -> SaveKey {
        match self {
            Self::Player(bytes) => {
                SaveKey::Player(PlayerId::try_from_bytes(bytes).expect("validated actor save key"))
            }
            Self::Companions => SaveKey::Companions,
            Self::Hostiles => SaveKey::Hostiles,
            Self::Passives => SaveKey::Passives,
        }
    }
}

struct Entry {
    current: SaveValue,
    estimate: usize,
    persisted: u64,
    dirty: bool,
    eligible: bool,
    pinned: bool,
    force: bool,
    flight: Option<OwnedSnapshot>,
    /// A distinct latest target is charged beside the selected immutable owner.
    different_from_flight: bool,
}

/// Retains at most sixteen player keys and the three actor aggregate keys.
///
/// Each key has one latest value and at most one immutable flight. Schema
/// validation bounds their bodies; mailbox and worker copies have separate
/// limits. A passing ledger recipe does not qualify automatic capture or disk.
#[derive(Default)]
pub struct ActorSaveLedger {
    entries: BTreeMap<Key, Entry>,
    frozen: bool,
}

impl ActorSaveLedger {
    /// Prepares both startup singleton owners before either enters the live ledger.
    pub(crate) fn retain_mob_pair(
        &mut self,
        hostiles: storage::HostileMobs,
        hostile_persisted: u64,
        passives: storage::PassiveMobs,
        passive_persisted: u64,
    ) -> Result<(), ServerError> {
        self.check_open()?;
        if self.entries.contains_key(&Key::Hostiles) || self.entries.contains_key(&Key::Passives) {
            return Err(INVALID);
        }
        let mut prepared = Self::default();
        prepared.retain(
            SaveValue::Hostiles(hostiles),
            hostile_persisted,
            false,
            hostile_persisted > 0,
            true,
        )?;
        prepared.retain(
            SaveValue::Passives(passives),
            passive_persisted,
            false,
            passive_persisted > 0,
            true,
        )?;
        self.entries.append(&mut prepared.entries);
        Ok(())
    }

    /// Retains a loaded value or an explicitly unsaved initial value.
    ///
    /// Positive durable revisions must agree with the value. An unsaved value
    /// uses envelope one and persisted zero. Only the caller decides whether
    /// a missing player has been confirmed and whether a prepared/live entry
    /// is pinned. Eligible unsaved admission requires explicit initial dirty
    /// intent; quiet absent baselines remain ineligible until source promotion.
    /// Invalid admission never evicts existing ownership.
    pub fn retain(
        &mut self,
        value: SaveValue,
        persisted_revision: u64,
        needs_rewrite: bool,
        eligible: bool,
        pinned: bool,
    ) -> Result<(), ServerError> {
        self.check_open()?;
        let (key, envelope, value, estimate) = canonical(value)?;
        if envelope != persisted_revision.max(1)
            || (persisted_revision == 0 && eligible && !needs_rewrite)
            || self.entries.contains_key(&key)
        {
            return Err(INVALID);
        }
        if matches!(key, Key::Player(_))
            && self
                .entries
                .keys()
                .filter(|key| matches!(key, Key::Player(_)))
                .count()
                == PLAYER_KEYS
        {
            let evictable: Vec<_> = self
                .entries
                .iter()
                .filter_map(|(key, entry)| {
                    (matches!(key, Key::Player(_))
                        && !entry.pinned
                        && !entry.dirty
                        && entry.flight.is_none())
                    .then_some(*key)
                })
                .collect();
            if evictable.is_empty() {
                return Err(ServerError::Capacity {
                    resource: Resource::Players,
                    limit: PLAYER_KEYS,
                    observed: PLAYER_KEYS + 1,
                });
            }
            for key in evictable {
                self.entries.remove(&key);
            }
        }
        self.entries.insert(
            key,
            Entry {
                current: value,
                estimate,
                persisted: persisted_revision,
                dirty: needs_rewrite,
                eligible,
                pinned,
                force: false,
                flight: None,
                different_from_flight: false,
            },
        );
        Ok(())
    }

    /// Replaces only the latest current value, never a selected retry target.
    ///
    /// Eligibility promotes monotonically; an unchanged first confirmed
    /// value still becomes dirty. Force during a flight belongs to the next
    /// target. The result describes content change rather than dirty state.
    pub fn observe(
        &mut self,
        value: SaveValue,
        persistable: bool,
        force: bool,
    ) -> Result<bool, ServerError> {
        self.check_open()?;
        let (key, _, value, estimate) = canonical(value)?;
        let entry = self.entries.get_mut(&key).ok_or(INVALID)?;
        let changed = entry.current != value;
        let promoted = persistable && !entry.eligible;
        entry.eligible |= persistable;
        if changed {
            entry.different_from_flight = entry.flight.as_ref().is_some_and(|flight| {
                let mut comparable = flight.value.clone();
                stamp(&mut comparable, 1);
                comparable != value
            });
            entry.current = value;
            entry.estimate = estimate;
        }
        if entry.eligible {
            entry.dirty |= changed || promoted;
            entry.force |= force;
        }
        Ok(changed)
    }

    /// Preserves a raw task change whose normalized save content is equal.
    /// Exact ACK still recomputes dirty from wire content; this does not replace a held target.
    pub(crate) fn mark_observation_changed(&mut self, key: &SaveKey) -> Result<(), ServerError> {
        self.check_open()?;
        let key = Key::from_save(key).ok_or(INVALID)?;
        let entry = self.entries.get_mut(&key).ok_or(INVALID)?;
        if !entry.eligible {
            return Err(INVALID);
        }
        entry.dirty = true;
        Ok(())
    }

    pub(crate) fn observe_unchanged(
        &mut self,
        key: &SaveKey,
        persistable: bool,
        force: bool,
    ) -> Result<(), ServerError> {
        self.check_open()?;
        let key = Key::from_save(key).ok_or(INVALID)?;
        let entry = self.entries.get_mut(&key).ok_or(INVALID)?;
        let promoted = persistable && !entry.eligible;
        entry.eligible |= persistable;
        if entry.eligible {
            entry.dirty |= promoted;
            entry.force |= force;
        }
        Ok(())
    }

    /// Pins caller-owned prepared/live/cache obligations independently of dirty state.
    pub fn set_pinned(&mut self, key: &SaveKey, pinned: bool) -> Result<(), ServerError> {
        self.check_open()?;
        let key = Key::from_save(key).ok_or(INVALID)?;
        self.entries.get_mut(&key).ok_or(INVALID)?.pinned = pinned;
        Ok(())
    }

    /// Releases only unpinned clean or unconfirmed player cache ownership.
    /// Dirty eligible values and every selected flight survive cache retirement.
    pub fn release_player(&mut self, player: PlayerId) -> Result<bool, ServerError> {
        self.check_open()?;
        let key = Key::Player(player.bytes());
        if !self.entries.get(&key).is_some_and(|entry| {
            !entry.pinned && entry.flight.is_none() && (!entry.eligible || !entry.dirty)
        }) {
            return Ok(false);
        }
        self.entries.remove(&key);
        Ok(true)
    }

    pub(crate) fn retained_player_count(&self) -> usize {
        self.entries
            .keys()
            .filter(|key| matches!(key, Key::Player(_)))
            .count()
    }

    /// Borrows the normalized current body and its separate durable revision.
    /// The body's envelope one is comparison state, never a disk receipt.
    pub fn current(&self, key: &SaveKey) -> Option<(u64, &SaveValue)> {
        self.entries
            .get(&Key::from_save(key)?)
            .map(|entry| (entry.persisted, &entry.current))
    }

    /// Checks source replacement capacity without allocating a revision or touching ownership.
    /// A failed write retains its occupied flight, so its revision also fences later memory CAS.
    pub(crate) fn check_replacement_revision(&self, key: &SaveKey) -> Result<(), ServerError> {
        self.check_open()?;
        let key = Key::from_save(key).ok_or(INVALID)?;
        let entry = self.entries.get(&key).ok_or(INVALID)?;
        let highest = entry.flight.as_ref().map_or(entry.persisted, |flight| {
            entry.persisted.max(flight.revision)
        });
        highest.checked_add(1).ok_or(ServerError::Internal {
            invariant: "actor save revision space",
        })?;
        Ok(())
    }

    /// Returns an exactly refused target to selection, restoring consumed force.
    /// Admitted write failures instead retain the flight for immutable retry.
    pub fn return_dirty(&mut self, snapshot: &OwnedSnapshot) -> bool {
        if !self.matches(snapshot) {
            return false;
        }
        let entry = self
            .entries
            .get_mut(&Key::from_save(&snapshot.key).expect("matched actor key"))
            .expect("matched actor entry");
        entry.flight = None;
        entry.different_from_flight = false;
        entry.dirty = true;
        entry.force |= snapshot.urgency == SaveUrgency::Unload;
        true
    }

    /// Counts unsaved current targets beside distinct selected targets without
    /// scanning bodies or cloning payloads. These are ledger-local estimates.
    pub fn stats(&self) -> SaveStats {
        let mut stats = SaveStats::default();
        for entry in self.entries.values() {
            if entry.eligible
                && entry.dirty
                && (entry.flight.is_none() || entry.different_from_flight)
            {
                stats.dirty += 1;
                stats.estimated_unsaved_bytes =
                    stats.estimated_unsaved_bytes.saturating_add(entry.estimate);
            }
            if let Some(flight) = &entry.flight {
                stats.in_flight += 1;
                stats.estimated_unsaved_bytes = stats
                    .estimated_unsaved_bytes
                    .saturating_add(flight.estimated_bytes);
            }
        }
        stats
    }

    /// Enumerates unique outstanding actor keys for an off-tick freeze report.
    pub fn save_keys(&self) -> Vec<SaveKey> {
        self.entries
            .iter()
            .filter(|(_, entry)| (entry.eligible && entry.dirty) || entry.flight.is_some())
            .map(|(key, _)| key.save())
            .collect()
    }

    /// Fences new captures while leaving existing acknowledgment ownership usable.
    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    fn check_open(&self) -> Result<(), ServerError> {
        if self.frozen {
            Err(ServerError::InvalidState {
                phase: ServerPhase::Closing,
            })
        } else {
            Ok(())
        }
    }
}
