use std::borrow::Cow;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use ::client::PresentationFrame;
use ::client::contracts::{
    ClientConfig, ClientCore, ClientEndpoint, ClientError, ClientIdentity, ClientLimits,
    ConnectorRegistry, Endpoint, InputReceipt, MonotonicClock, SessionEpoch,
};
use ::client::input::InputBatch;

use crate::abi::boundary::{self, BoundaryValue, CoreOpenSpec, CoreTokenValue};
use crate::feature_negotiation::{RUST_PRODUCER_FAMILIES, RUST_PRODUCER_NAME};

/// One slot owns the actual endpoint and its checked publication limits.
struct CoreSlot {
    endpoint: Box<dyn ClientEndpoint>,
    limits: ClientLimits,
    /// The last validated full copy survives a refused pull.
    visible_envelope: Option<BoundaryValue>,
    /// References are safe until the next successful step can retire geometry.
    terrain_frame: Option<Arc<PresentationFrame>>,
    expected_scene: Option<(SessionEpoch, u64, u64)>,
}

/// The private core-token arena: nonzero slots, one generation per slot,
/// and one release per issued token.
///
/// A token addresses a slot only while its generation matches; a stale
/// slot or generation fails the lookup with `InvalidState` before any
/// core dereference, so a rejected caller observes zero core calls. The
/// first close of a live token releases the slot exactly once and
/// advances its generation; every later close of the same issued token
/// succeeds without another release.
#[derive(Default)]
pub struct CoreArena {
    slots: Vec<Option<CoreSlot>>,
    generations: Vec<u64>,
    releases: usize,
}

impl CoreArena {
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of arena-level releases that ran. One per issued token
    /// regardless of how many times that token is closed.
    #[cfg(any(test, feature = "runtime-qualification"))]
    pub fn releases(&self) -> usize {
        self.releases
    }

    /// The live slot index a token addresses, or `None` for an unknown
    /// slot or a stale generation. This is the one lookup gate every
    /// core-touching routine runs first.
    fn live_index(&self, token: CoreTokenValue) -> Option<usize> {
        let index = token.slot().checked_sub(1)? as usize;
        let generation = *self.generations.get(index)?;
        if generation != token.generation() {
            return None;
        }
        self.slots.get(index)?.is_some().then_some(index)
    }

    fn slot(&self, token: CoreTokenValue) -> Result<&CoreSlot, ClientError> {
        let index = self.live_index(token).ok_or(ClientError::InvalidState)?;
        self.slots
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(ClientError::Internal)
    }

    fn slot_mut(&mut self, token: CoreTokenValue) -> Result<&mut CoreSlot, ClientError> {
        let index = self.live_index(token).ok_or(ClientError::InvalidState)?;
        self.slots
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or(ClientError::Internal)
    }

    /// Production stores the same `ClientCore` that owns the live session and arena.
    pub fn open(
        &mut self,
        spec: &CoreOpenSpec,
        clock: Arc<dyn MonotonicClock>,
        connectors: Arc<ConnectorRegistry>,
    ) -> Result<CoreTokenValue, ClientError> {
        let config = checked_config(spec, clock, connectors)?;
        let limits = *config.limits();
        self.install(
            limits,
            Box::new(ClientCore::new(config)?.with_parallel_near()),
        )
    }

    /// The deterministic-substitution open path over the same slot,
    /// generation and lifecycle code. It accepts a wrapper around a real
    /// C1 endpoint so call counts, injected frames and caught panics are
    /// observable without a second copy of any adapter routine.
    #[cfg(test)]
    pub fn open_with_endpoint(
        &mut self,
        spec: &CoreOpenSpec,
        endpoint: Box<dyn ClientEndpoint>,
    ) -> Result<CoreTokenValue, ClientError> {
        let config = checked_config(
            spec,
            Arc::new(::client::contracts::StdMonotonicClock),
            Arc::new(ConnectorRegistry::new()),
        )?;
        self.install(*config.limits(), endpoint)
    }

    /// Installs one checked core under a fresh token. The C1 owner has
    /// already validated the configuration, so a refused open never
    /// reached here and no token exists.
    fn install(
        &mut self,
        limits: ClientLimits,
        endpoint: Box<dyn ClientEndpoint>,
    ) -> Result<CoreTokenValue, ClientError> {
        let slot = CoreSlot {
            endpoint,
            limits,
            visible_envelope: None,
            terrain_frame: None,
            expected_scene: None,
        };
        let (index, append) = if let Some(free) = self.slots.iter().position(Option::is_none) {
            (free, false)
        } else {
            (self.slots.len(), true)
        };
        let slot_id = u32::try_from(index + 1).map_err(|_| ClientError::Capacity)?;
        let current_generation = if append { 0 } else { self.generations[index] };
        let generation = current_generation
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        let token = CoreTokenValue::new(slot_id, generation)?;
        if append {
            self.slots.push(Some(slot));
            self.generations.push(generation);
        } else {
            self.slots[index] = Some(slot);
            self.generations[index] = generation;
        }
        Ok(token)
    }

    /// The last successfully rendered whole-frame copy of one slot.
    #[cfg(test)]
    pub fn visible_frame(&self, token: CoreTokenValue) -> Result<&BoundaryValue, ClientError> {
        self.slot(token)?
            .visible_envelope
            .as_ref()
            .and_then(|envelope| envelope.field("value"))
            .ok_or(ClientError::InvalidState)
    }

    /// The renderer must consume exactly the publication admitted by the last pull.
    pub(crate) fn terrain_source(
        &self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<(&PresentationFrame, &dyn ClientEndpoint), ClientError> {
        let slot = self.slot(token)?;
        let frame = slot
            .terrain_frame
            .as_deref()
            .ok_or(ClientError::InvalidState)?;
        if frame.session_epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        Ok((frame, slot.endpoint.as_ref()))
    }

    /// Begins one connection: a pending admission epoch only.
    pub fn connect(
        &mut self,
        token: CoreTokenValue,
        endpoint: Endpoint,
        identity: ClientIdentity,
    ) -> Result<SessionEpoch, ClientError> {
        let slot = self.slot_mut(token)?;
        let epoch = slot.endpoint.connect(endpoint, identity)?;
        slot.visible_envelope = None;
        slot.terrain_frame = None;
        slot.expected_scene = None;
        Ok(epoch)
    }

    /// Submits one whole checked input batch.
    pub fn submit(
        &mut self,
        token: CoreTokenValue,
        batch: InputBatch,
    ) -> Result<InputReceipt, ClientError> {
        self.slot_mut(token)?
            .endpoint
            .submit_input(batch.epoch(), batch)
    }

    /// Drives exactly one bounded step.
    pub fn step(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        work: ::client::contracts::ClientWorkBudget,
    ) -> Result<::client::contracts::StepReport, ClientError> {
        let slot = self.slot_mut(token)?;
        let report = slot.endpoint.step(epoch, work)?;
        slot.terrain_frame = None;
        slot.expected_scene = Some((
            report.epoch(),
            report.confirmed_revision().get(),
            report.frame_index(),
        ));
        Ok(report)
    }

    /// The renderer retains the world between pulls until close, reset or reconnect.
    pub(crate) fn owns_terrain(&self, token: CoreTokenValue) -> bool {
        self.slot(token)
            .is_ok_and(|slot| slot.visible_envelope.is_some() || slot.expected_scene.is_some())
    }

    /// The arena owns the validated success envelope. Native marshalling borrows
    /// it until Godot has its own immutable copy, including all nested records.
    fn pull_envelope(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<&BoundaryValue, ClientError> {
        let slot = self.slot_mut(token)?;
        let frame = slot.endpoint.snapshot(epoch)?;
        let rendered = boundary::render_frame(&frame, &slot.limits)?;
        slot.terrain_frame = Some(frame);
        Ok(slot
            .visible_envelope
            .insert(boundary::outcome(Ok(rendered))))
    }

    /// Engine-free callers that outlive the session request an owned frame.
    #[cfg(test)]
    pub fn pull_frame(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<BoundaryValue, ClientError> {
        self.pull_envelope(token, epoch)?
            .field("value")
            .cloned()
            .ok_or(ClientError::Internal)
    }

    /// Publish a view of the last successful step without replacing the full copy.
    pub(crate) fn pull_projection(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        projection: boundary::FrameProjection,
    ) -> Result<BoundaryValue, ClientError> {
        let slot = self.slot_mut(token)?;
        let frame = slot.endpoint.snapshot(epoch)?;
        if frame.session_epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        let stamp = (epoch, frame.confirmed_revision().get(), frame.frame_index());
        if slot.expected_scene != Some(stamp) {
            return Err(ClientError::InvalidState);
        }
        boundary::validate_producer_frame(&frame, &slot.limits)?;
        let projected = boundary::render_projection(&frame, projection);
        slot.terrain_frame = Some(frame);
        Ok(projected)
    }

    pub(crate) fn pull_typed_snapshot(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<Arc<PresentationFrame>, ClientError> {
        let slot = self.slot_mut(token)?;
        let frame = slot.endpoint.snapshot(epoch)?;
        if frame.session_epoch() != epoch {
            return Err(ClientError::StaleEpoch);
        }
        let stamp = (epoch, frame.confirmed_revision().get(), frame.frame_index());
        if slot.expected_scene != Some(stamp) {
            return Err(ClientError::InvalidState);
        }
        boundary::validate_producer_frame(&frame, &slot.limits)?;
        slot.terrain_frame = Some(Arc::clone(&frame));
        Ok(frame)
    }

    pub(crate) fn validate_live_token(&self, token: CoreTokenValue) -> Result<(), ClientError> {
        self.slot(token).map(|_| ())
    }

    pub(crate) fn slot_limits(&self, token: CoreTokenValue) -> Result<ClientLimits, ClientError> {
        Ok(self.slot(token)?.limits)
    }

    /// Resets the live session onto a fresh epoch.
    pub fn reset(
        &mut self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
    ) -> Result<SessionEpoch, ClientError> {
        let slot = self.slot_mut(token)?;
        let next = slot.endpoint.reset(epoch)?;
        slot.visible_envelope = None;
        slot.terrain_frame = None;
        slot.expected_scene = None;
        Ok(next)
    }

    /// Release follows successful endpoint close; refusal keeps the token retryable.
    pub fn close(&mut self, token: CoreTokenValue) -> Result<(), ClientError> {
        let Some(index) = self.live_index(token) else {
            return Ok(());
        };
        let next = self.generations[index]
            .checked_add(1)
            .ok_or(ClientError::Capacity)?;
        self.slots[index]
            .as_mut()
            .ok_or(ClientError::Internal)?
            .endpoint
            .close()?;
        self.slots[index] = None;
        self.generations[index] = next;
        self.releases += 1;
        Ok(())
    }

    /// Teardown visits every issued owner; refused or panicking closes keep their live tokens.
    pub fn close_all(&mut self) -> Result<(), ClientError> {
        let mut failure = None;
        for index in 0..self.slots.len() {
            if self.slots[index].is_none() {
                continue;
            }
            let token = CoreTokenValue::new(
                u32::try_from(index + 1).map_err(|_| ClientError::Capacity)?,
                self.generations[index],
            )?;
            if let Err(error) = guarded(|| self.close(token)) {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Test artifacts can drive the host-owned slot without expanding the G1 facade.
    #[cfg(feature = "runtime-qualification")]
    pub fn qualification_live_token(&self) -> Result<CoreTokenValue, ClientError> {
        let index = self
            .slots
            .iter()
            .position(Option::is_some)
            .ok_or(ClientError::InvalidState)?;
        CoreTokenValue::new(
            u32::try_from(index + 1).map_err(|_| ClientError::Capacity)?,
            self.generations[index],
        )
    }

    /// Renders the frozen producer family table for one live core.
    pub fn family_table(&self, token: CoreTokenValue) -> Result<BoundaryValue, ClientError> {
        self.slot(token)?;
        Ok(BoundaryValue::fields([
            (
                "producer",
                BoundaryValue::Text(RUST_PRODUCER_NAME.to_string()),
            ),
            (
                "descriptors",
                BoundaryValue::List(
                    RUST_PRODUCER_FAMILIES
                        .iter()
                        .map(|descriptor| {
                            BoundaryValue::fields([
                                (
                                    "logical_name",
                                    BoundaryValue::Text(descriptor.logical_name.to_string()),
                                ),
                                (
                                    "numeric_id",
                                    BoundaryValue::Int(i64::from(descriptor.numeric_id)),
                                ),
                                ("major", BoundaryValue::Int(i64::from(descriptor.major))),
                                ("minor", BoundaryValue::Int(i64::from(descriptor.minor))),
                                ("record_limit", boundary::u64_text(descriptor.record_limit)),
                                ("record_bytes", boundary::u64_text(descriptor.record_bytes)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]))
    }
}

impl Drop for CoreArena {
    fn drop(&mut self) {
        let _ = self.close_all();
    }
}

/// Builds the checked configuration one open path hands to the C1 owner.
/// The deadline policy is the facade's frozen five- and ten-second
/// defaults expressed in the boundary's millisecond fields; a zero
/// deadline rejects before any core exists.
fn checked_config(
    spec: &CoreOpenSpec,
    clock: Arc<dyn MonotonicClock>,
    connectors: Arc<ConnectorRegistry>,
) -> Result<ClientConfig, ClientError> {
    ClientConfig::try_new(
        spec.limits,
        Duration::from_millis(u64::from(spec.hello_ms)),
        Duration::from_millis(u64::from(spec.login_ms)),
        clock,
        connectors,
    )
}

/// The panic guard every facade call runs under: a caught panic maps to
/// the `Internal` failure through the same closed envelope, and the
/// caller's prior visible state is untouched because every routine above
/// validates into temporaries before it stores anything.
pub fn guarded<T>(call: impl FnOnce() -> Result<T, ClientError>) -> Result<T, ClientError> {
    std::panic::catch_unwind(AssertUnwindSafe(call)).unwrap_or(Err(ClientError::Internal))
}

#[path = "rust_core/routines.rs"]
mod routines;
