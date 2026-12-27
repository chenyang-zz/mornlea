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

struct CoreSlot {
    endpoint: Box<dyn ClientEndpoint>,
    limits: ClientLimits,
    visible_envelope: Option<BoundaryValue>,
    terrain_frame: Option<Arc<PresentationFrame>>,
    expected_scene: Option<(SessionEpoch, u64, u64)>,
}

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

    #[cfg(any(test, feature = "runtime-qualification"))]
    pub fn releases(&self) -> usize {
        self.releases
    }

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

    #[cfg(test)]
    pub fn visible_frame(&self, token: CoreTokenValue) -> Result<&BoundaryValue, ClientError> {
        self.slot(token)?
            .visible_envelope
            .as_ref()
            .and_then(|envelope| envelope.field("value"))
            .ok_or(ClientError::InvalidState)
    }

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

    pub fn submit(
        &mut self,
        token: CoreTokenValue,
        batch: InputBatch,
    ) -> Result<InputReceipt, ClientError> {
        self.slot_mut(token)?
            .endpoint
            .submit_input(batch.epoch(), batch)
    }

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

    pub(crate) fn owns_terrain(&self, token: CoreTokenValue) -> bool {
        self.slot(token)
            .is_ok_and(|slot| slot.visible_envelope.is_some() || slot.expected_scene.is_some())
    }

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

    pub(crate) fn crosshair_target(
        &self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        look: domain::LookAngles,
    ) -> Result<::client::CrosshairTarget, ClientError> {
        self.slot(token)?.endpoint.crosshair_target(epoch, look)
    }

    pub(crate) fn camera_pullback(
        &self,
        token: CoreTokenValue,
        epoch: SessionEpoch,
        eye: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ClientError> {
        self.slot(token)?
            .endpoint
            .camera_pullback(epoch, eye, direction, max_distance)
    }

    pub(crate) fn prepared_resource(
        &self,
        token: CoreTokenValue,
        key: &::client::PreparedResourceKey,
    ) -> Result<Arc<::client::PreparedGeometry>, ClientError> {
        self.slot(token)?.endpoint.prepared_resource(key)
    }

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

    pub fn disconnect(&mut self, token: CoreTokenValue) -> Result<(), ClientError> {
        let slot = self.slot_mut(token)?;
        slot.endpoint.close()?;
        slot.visible_envelope = None;
        slot.terrain_frame = None;
        slot.expected_scene = None;
        Ok(())
    }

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

pub fn guarded<T>(call: impl FnOnce() -> Result<T, ClientError>) -> Result<T, ClientError> {
    std::panic::catch_unwind(AssertUnwindSafe(call)).unwrap_or(Err(ClientError::Internal))
}

#[path = "rust_core/routines.rs"]
mod routines;
