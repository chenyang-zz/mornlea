//! Trusted observer attach/detach/center freeze.
//!
//! Mirrors Go `session_registry.go` attach/detach/setTrustedObserverCenter:
//! observers subscribe only, never occupy a `MAX_PLAYERS` slot, and never
//! appear in `online_players()`. Lifecycle mutations require the between-ticks
//! gate. Cap is `MAX_TRUSTED_OBSERVERS` (= 1), matching Go's singular slot.

use super::*;
use domain::{ChunkPos, Dimension, PlayerId};

pub(crate) const TRUSTED_OBSERVER_DISABLED: &str = "trusted_observer_disabled";

/// Sentinel v4 UUID bytes for observer session records (not a playable
/// identity): version nibble 4 at byte 6, RFC 4122 variant at byte 8. Fixed so
/// attach never depends on entropy. Excluded from player duplicate checks
/// because observers skip `current_sessions`.
const OBSERVER_PLACEHOLDER_BYTES: [u8; 16] = [
    0x7e, 0x52, 0x75, 0x53, 0x74, 0x45, 0x40, 0x62, 0x80, 0x73, 0x65, 0x72, 0x76, 0x65, 0x72, 0x01,
];

/// Builds the placeholder identity; a refusal is a typed internal error.
fn observer_placeholder_player_id() -> Result<PlayerId, ServerError> {
    PlayerId::try_from_bytes(OBSERVER_PLACEHOLDER_BYTES).map_err(|_| ServerError::Internal {
        invariant: "observer placeholder id",
    })
}

/// Per-observer frozen subscription state.
#[derive(Clone, Debug)]
pub(super) struct TrustedObserverRecord {
    #[allow(dead_code)] // retained for Go generation parity / future CAS
    pub(super) session: SessionKey,
    #[allow(dead_code)] // retained for Go generation parity / future CAS
    pub(super) generation: u64,
    /// Center written between ticks; applied at the next tick boundary.
    pub(crate) pending_center: Option<(Dimension, ChunkPos)>,
    /// Last center applied at a tick boundary (sequence > 0 when set).
    pub(crate) applied_center: Option<(Dimension, ChunkPos)>,
    pub(crate) applied_sequence: u64,
}

impl AuthorityState {
    /// Plain enable flag (gap 3 wires config; this PR takes a bool only).
    pub fn set_trusted_observer_enabled(&mut self, enabled: bool) -> Result<(), ServerError> {
        self.require_between_ticks()?;
        self.trusted_observer_enabled = enabled;
        if !enabled {
            // Detach any live observer when the flag turns off.
            let keys: Vec<SessionKey> = self.trusted_observers.keys().copied().collect();
            for key in keys {
                let _ = self.detach_trusted_observer(key);
            }
        }
        Ok(())
    }

    pub fn trusted_observer_enabled(&self) -> bool {
        self.trusted_observer_enabled
    }

    pub fn trusted_observer_count(&self) -> usize {
        self.trusted_observers.len()
    }

    pub fn is_trusted_observer(&self, session: SessionKey) -> bool {
        self.trusted_observers.contains_key(&session)
    }

    /// Attach one observer. Does not increment `occupied` / take a player slot.
    ///
    /// Refusal order follows Go `attachTrustedObserverLocked`: a non-running
    /// server or a disabled flag returns `ErrInvalidSession` (here the invalid
    /// `session` input) before the occupied slot (`ErrSessionExists`, here
    /// Capacity) is considered.
    pub fn attach_trusted_observer(&mut self) -> Result<SessionKey, ServerError> {
        self.require_between_ticks()?;
        if self.phase != ServerPhase::Running || !self.trusted_observer_enabled {
            return Err(ServerError::InvalidInput { field: "session" });
        }
        if self.trusted_observers.len() >= MAX_TRUSTED_OBSERVERS {
            return Err(ServerError::Capacity {
                resource: Resource::TrustedObservers,
                limit: MAX_TRUSTED_OBSERVERS,
                observed: self.trusted_observers.len() + 1,
            });
        }
        // Session-id exhaustion refuses exactly like player admission.
        if self.ids_exhausted {
            return Err(ServerError::Capacity {
                resource: Resource::Players,
                limit: usize::from(self.limits.max_players()),
                observed: self.occupied + 1,
            });
        }
        let placeholder = observer_placeholder_player_id()?;
        let raw = self.next_session;
        let key = SessionKey::from_raw(raw).ok_or(ServerError::Internal {
            invariant: "session id",
        })?;
        if raw == u64::MAX {
            self.ids_exhausted = true;
        } else {
            self.next_session = raw + 1;
        }
        self.trusted_observer_generation =
            self.trusted_observer_generation
                .checked_add(1)
                .ok_or(ServerError::Internal {
                    invariant: "trusted observer generation",
                })?;
        let generation = self.trusted_observer_generation;
        // Engine upper-bound subscription: view_distance such that
        // view_distance+1 clamps to limits.view_radius() (Go RegisterObserverSession).
        let view_distance =
            u8::try_from(self.limits.view_radius().saturating_sub(1)).unwrap_or(u8::MAX);
        self.insert_observer_session(key, placeholder, view_distance);
        self.trusted_observers.insert(
            key,
            TrustedObserverRecord {
                session: key,
                generation,
                pending_center: None,
                applied_center: None,
                applied_sequence: 0,
            },
        );
        self.session_views.entry(key).or_default();
        Ok(key)
    }

    /// Detach one observer between ticks. Player `occupied` is untouched.
    pub fn detach_trusted_observer(&mut self, session: SessionKey) -> Result<(), ServerError> {
        self.require_between_ticks()?;
        self.detach_trusted_observer_unchecked(session)
    }

    /// Internal detach used by publication saturation (may run while cleaning up).
    pub(crate) fn detach_trusted_observer_unchecked(
        &mut self,
        session: SessionKey,
    ) -> Result<(), ServerError> {
        let Some(record) = self.trusted_observers.remove(&session) else {
            return Err(ServerError::StaleSession { session });
        };
        let _ = record;
        if let Some(entry) = self.sessions.get_mut(&session) {
            entry.phase = SessionPhase::Retired;
            entry.outbox_closed = true;
        }
        self.sessions.remove(&session);
        self.session_views.remove(&session);
        self.views.remove(&session);
        Ok(())
    }

    /// Queue a center update; applied at the next tick boundary.
    pub fn set_trusted_observer_center(
        &mut self,
        session: SessionKey,
        dimension: Dimension,
        center: ChunkPos,
    ) -> Result<(), ServerError> {
        self.require_between_ticks()?;
        // Go `setTrustedObserverCenterLocked` folds a non-running server, a
        // disabled flag and a missing observer into `ErrTrustedObserverDisabled`.
        if self.phase != ServerPhase::Running || !self.trusted_observer_enabled {
            return Err(ServerError::InvalidInput {
                field: TRUSTED_OBSERVER_DISABLED,
            });
        }
        let Some(observer) = self.trusted_observers.get_mut(&session) else {
            return Err(ServerError::InvalidInput {
                field: TRUSTED_OBSERVER_DISABLED,
            });
        };
        if dimension != Dimension::OVERWORLD {
            return Err(ServerError::InvalidInput {
                field: "trusted_observer_center",
            });
        }
        observer.pending_center = Some((dimension, center));
        Ok(())
    }

    /// Applied center after the last tick boundary, if any.
    pub fn applied_trusted_observer_center(
        &self,
        session: SessionKey,
    ) -> Option<(Dimension, ChunkPos, u64)> {
        let observer = self.trusted_observers.get(&session)?;
        let (dimension, center) = observer.applied_center?;
        if observer.applied_sequence == 0 {
            return None;
        }
        Some((dimension, center, observer.applied_sequence))
    }

    /// Promote pending centers at the tick boundary (called from `for_tick`).
    pub(crate) fn apply_trusted_observer_centers(&mut self) {
        for observer in self.trusted_observers.values_mut() {
            if let Some((dimension, center)) = observer.pending_center.take() {
                observer.applied_sequence = observer.applied_sequence.saturating_add(1);
                observer.applied_center = Some((dimension, center));
            }
        }
    }

    /// Applied center facts for publication (session, dimension, center, radius).
    pub(crate) fn trusted_observer_view_facts(
        &self,
    ) -> Option<(SessionKey, Dimension, ChunkPos, u8)> {
        let observer = self.trusted_observers.values().next()?;
        let (dimension, center) = observer.applied_center?;
        let radius = self.session_view_radius(observer.session)?;
        Some((observer.session, dimension, center, radius))
    }

    fn insert_observer_session(&mut self, key: SessionKey, player_id: PlayerId, view_distance: u8) {
        self.sessions.insert(
            key,
            SessionRecord {
                player_id,
                display_name: String::new(),
                view_distance,
                phase: SessionPhase::Active,
                last_applied_sequence: 0,
                last_input_sequence: 0,
                next_arrival: 0,
                body: None,
                loaded_current: false,
                outbox: VecDeque::new(),
                outbox_closed: false,
            },
        );
        // Intentionally NOT inserted into current_sessions and NOT counted in occupied.
    }
}

#[cfg(test)]
mod trusted_observer_tests;
