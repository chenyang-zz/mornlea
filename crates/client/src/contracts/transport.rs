use super::*;
use crate::input::InputBatch;
use crate::presentation::PresentationFrame;
use protocol::LoginStart;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The client endpoint surface the host drives once per step.
///
/// `connect` is nonblocking: its epoch identifies a pending attempt and login
/// succeeds or fails only through `step` under the injected monotonic
/// deadlines. Errors never publish a partial frame and leave every owner
/// unchanged.
pub trait ClientEndpoint {
    fn connect(
        &mut self,
        endpoint: Endpoint,
        identity: ClientIdentity,
    ) -> Result<SessionEpoch, ClientError>;
    fn submit_input(
        &mut self,
        epoch: SessionEpoch,
        input: InputBatch,
    ) -> Result<InputReceipt, ClientError>;
    fn step(
        &mut self,
        epoch: SessionEpoch,
        work: ClientWorkBudget,
    ) -> Result<StepReport, ClientError>;
    fn snapshot(&self, epoch: SessionEpoch) -> Result<Arc<PresentationFrame>, ClientError>;
    /// Resolve a retained resource without transferring arena ownership.
    /// Endpoints with no geometry cannot satisfy a resource reference.
    fn prepared_resource(
        &self,
        _key: &crate::preparation::PreparedResourceKey,
    ) -> Result<Arc<crate::preparation::PreparedGeometry>, ClientError> {
        Err(ClientError::InvalidState)
    }
    /// Queries the client confirmed world along the player's current eye and look ray.
    fn crosshair_target(
        &self,
        _epoch: SessionEpoch,
        _look: domain::LookAngles,
    ) -> Result<crate::prediction::CrosshairTarget, ClientError> {
        Ok(crate::prediction::CrosshairTarget::default())
    }
    /// Resolves the unobstructed third-person camera distance against visual block shapes.
    fn camera_pullback(
        &self,
        _epoch: SessionEpoch,
        _eye: [f32; 3],
        _direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ClientError> {
        Ok(max_distance)
    }
    fn reset(&mut self, epoch: SessionEpoch) -> Result<SessionEpoch, ClientError>;
    fn close(&mut self) -> Result<(), ClientError>;
}

pub struct ClientCore {
    config: ClientConfig,
    session: crate::session::login::LoginSession,
}

impl ClientCore {
    pub fn new(config: ClientConfig) -> Result<Self, ClientError> {
        config.validate()?;
        let session = crate::session::login::LoginSession::new(config.clone())?;
        Ok(Self { config, session })
    }

    /// Allow CPU workers to prepare independent near sections within a step.
    /// The caller still receives one ordered, complete publication.
    pub fn with_parallel_near(mut self) -> Self {
        self.session.parallel_near = true;
        self
    }

    pub fn config(&self) -> &ClientConfig {
        &self.config
    }

    pub fn prepared_resource(
        &self,
        key: &crate::preparation::PreparedResourceKey,
    ) -> Result<Arc<crate::preparation::PreparedGeometry>, ClientError> {
        self.session.prepared_resource(key)
    }

    pub fn crosshair_target(
        &self,
        epoch: SessionEpoch,
        look: domain::LookAngles,
    ) -> Result<crate::prediction::CrosshairTarget, ClientError> {
        self.session.crosshair_target(epoch, look)
    }

    pub fn camera_pullback(
        &self,
        epoch: SessionEpoch,
        eye: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ClientError> {
        self.session
            .camera_pullback(epoch, eye, direction, max_distance)
    }
}

impl ClientEndpoint for ClientCore {
    fn connect(
        &mut self,
        endpoint: Endpoint,
        identity: ClientIdentity,
    ) -> Result<SessionEpoch, ClientError> {
        self.session.connect(endpoint, identity)
    }
    fn submit_input(
        &mut self,
        epoch: SessionEpoch,
        input: InputBatch,
    ) -> Result<InputReceipt, ClientError> {
        self.session.submit_input(epoch, input)
    }
    fn step(
        &mut self,
        epoch: SessionEpoch,
        work: ClientWorkBudget,
    ) -> Result<StepReport, ClientError> {
        self.session.step(epoch, work)
    }
    fn snapshot(&self, epoch: SessionEpoch) -> Result<Arc<PresentationFrame>, ClientError> {
        self.session.snapshot(epoch)
    }
    fn prepared_resource(
        &self,
        key: &crate::preparation::PreparedResourceKey,
    ) -> Result<Arc<crate::preparation::PreparedGeometry>, ClientError> {
        ClientCore::prepared_resource(self, key)
    }
    fn crosshair_target(
        &self,
        epoch: SessionEpoch,
        look: domain::LookAngles,
    ) -> Result<crate::prediction::CrosshairTarget, ClientError> {
        ClientCore::crosshair_target(self, epoch, look)
    }
    fn camera_pullback(
        &self,
        epoch: SessionEpoch,
        eye: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ClientError> {
        ClientCore::camera_pullback(self, epoch, eye, direction, max_distance)
    }
    fn reset(&mut self, epoch: SessionEpoch) -> Result<SessionEpoch, ClientError> {
        self.session.reset(epoch)
    }
    fn close(&mut self) -> Result<(), ClientError> {
        self.session.close()
    }
}

#[derive(Clone, Debug)]
pub struct ClientIdentity {
    login: LoginStart,
}

impl ClientIdentity {
    pub fn try_new(login: LoginStart) -> Result<Self, ClientError> {
        login.validate().map_err(|_| ClientError::InvalidInput)?;
        Ok(Self { login })
    }

    pub fn login(&self) -> &LoginStart {
        &self.login
    }
}

/// The connection target. Memory connector ids resolve only through the
/// injected registry, never through a server dependency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Endpoint {
    Memory { connector_id: NonZeroU64 },
    Tcp(SocketAddr),
}

/// The runtime-injected monotonic clock. Production uses
/// `std::time::Instant`; tests inject a deterministic implementation of the
/// same trait.
pub trait MonotonicClock: Send + Sync {
    fn now(&self) -> Instant;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StdMonotonicClock;

impl MonotonicClock for StdMonotonicClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The nonblocking client transport port. Implementations never block the
/// core step; the TCP provider owns its bounded worker and queues, and a
/// failed `try_send` retains the entire core queue head for retry or
/// terminal reporting, never a partial record.
pub trait Connector: Send + Sync {
    fn try_connect(
        &self,
        endpoint: &Endpoint,
        identity: &ClientIdentity,
    ) -> Result<TransportTicket, ClientError>;
    fn poll(&self, ticket: TransportTicket) -> TransportPoll;
    fn try_send(&self, ticket: TransportTicket, frame: &[u8]) -> Result<(), ClientError>;
    fn close(&self, ticket: TransportTicket) -> Result<(), ClientError>;
}

#[derive(Default)]
pub struct ConnectorRegistry {
    connectors: Vec<(NonZeroU64, Arc<dyn Connector>)>,
}

impl ConnectorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one connector under a nonzero id; a duplicate id is an
    /// invalid configuration and rejects before any mutation.
    pub fn register(
        &mut self,
        connector_id: NonZeroU64,
        connector: Arc<dyn Connector>,
    ) -> Result<(), ClientError> {
        if self.connectors.iter().any(|(id, _)| *id == connector_id) {
            return Err(ClientError::InvalidInput);
        }
        self.connectors.push((connector_id, connector));
        Ok(())
    }

    pub fn resolve(&self, connector_id: NonZeroU64) -> Option<Arc<dyn Connector>> {
        self.connectors
            .iter()
            .find(|(id, _)| *id == connector_id)
            .map(|(_, connector)| Arc::clone(connector))
    }
}

#[derive(Clone)]
pub struct ClientConfig {
    limits: ClientLimits,
    hello_timeout: Duration,
    login_timeout: Duration,
    clock: Arc<dyn MonotonicClock>,
    connectors: Arc<ConnectorRegistry>,
}

impl ClientConfig {
    pub fn try_new(
        limits: ClientLimits,
        hello_timeout: Duration,
        login_timeout: Duration,
        clock: Arc<dyn MonotonicClock>,
        connectors: Arc<ConnectorRegistry>,
    ) -> Result<Self, ClientError> {
        if hello_timeout.is_zero() || login_timeout.is_zero() {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            limits,
            hello_timeout,
            login_timeout,
            clock,
            connectors,
        })
    }

    fn validate(&self) -> Result<(), ClientError> {
        if self.hello_timeout.is_zero() || self.login_timeout.is_zero() {
            return Err(ClientError::InvalidInput);
        }
        Ok(())
    }

    pub fn limits(&self) -> &ClientLimits {
        &self.limits
    }

    pub fn hello_timeout(&self) -> Duration {
        self.hello_timeout
    }

    pub fn login_timeout(&self) -> Duration {
        self.login_timeout
    }

    pub fn clock(&self) -> &Arc<dyn MonotonicClock> {
        &self.clock
    }

    pub fn connectors(&self) -> &Arc<ConnectorRegistry> {
        &self.connectors
    }
}

/// A transport launch ticket: the connector id plus a nonzero launch
/// generation, both private. Old tickets are rejected after close/reset and
/// generation exhaustion is the typed `Capacity` error.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TransportTicket {
    connector_id: NonZeroU64,
    generation: NonZeroU64,
}

impl TransportTicket {
    pub fn try_new(connector_id: NonZeroU64, generation: NonZeroU64) -> Result<Self, ClientError> {
        Ok(Self {
            connector_id,
            generation,
        })
    }

    pub fn connector_id(&self) -> NonZeroU64 {
        self.connector_id
    }

    pub fn generation(&self) -> NonZeroU64 {
        self.generation
    }
}

/// The per-connector launch generation counter. Exhaustion of the nonzero
/// generation space returns `Capacity` instead of wrapping into reuse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransportLaunch {
    next: u64,
}

impl TransportLaunch {
    pub fn new() -> Self {
        Self { next: 1 }
    }

    pub fn advance(&mut self) -> Result<NonZeroU64, ClientError> {
        if self.next == 0 {
            return Err(ClientError::Capacity);
        }
        let generation = NonZeroU64::new(self.next).ok_or(ClientError::Capacity)?;
        self.next = self.next.checked_add(1).ok_or(ClientError::Capacity)?;
        Ok(generation)
    }
}

impl Default for TransportLaunch {
    fn default() -> Self {
        Self::new()
    }
}

/// One transport poll result. `Frame` is exactly one complete prefix-inclusive
/// frame, already bounded by the accepted 2 MiB body cap; the core still
/// runs the normal decoder and admission path on it.
#[derive(Clone, Debug, PartialEq)]
pub enum TransportPoll {
    Pending,
    Connected,
    Frame(Vec<u8>),
    Closed(ClientError),
}

/// The source identity of one accepted observation: assigned only after a
/// complete accepted observation, it exists even when the server packet
/// carries no universal event id.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ObservationKey {
    epoch: SessionEpoch,
    confirmed_revision: ConfirmedRevision,
    ordinal: u32,
}

impl ObservationKey {
    pub fn try_new(
        epoch: SessionEpoch,
        confirmed_revision: ConfirmedRevision,
        ordinal: u32,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            epoch,
            confirmed_revision,
            ordinal,
        })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn confirmed_revision(&self) -> ConfirmedRevision {
        self.confirmed_revision
    }

    pub fn ordinal(&self) -> u32 {
        self.ordinal
    }
}
