//! Host-side singular trusted-observer attachment over the authority session.

use domain::{ChunkPos, Dimension};

use crate::contracts::{ServerError, SessionKey};
use crate::core::publication::PreparedPublicationPort;
use crate::state::AuthorityState;
use crate::transport::tcp::TcpObserver;

/// Peer endpoint owned by the host for the attached trusted observer.
/// Implementations must be safe to close once.
pub trait ObserverEndpoint: Send {
    fn forward(
        &mut self,
        session: SessionKey,
        source: &mut dyn PreparedPublicationPort,
    ) -> Result<(), ServerError>;

    /// Closes the peer transport. Called once from [`TrustedObserverHost::close`].
    fn close(&mut self) -> Result<(), ServerError>;
}

impl ObserverEndpoint for TcpObserver {
    fn forward(
        &mut self,
        session: SessionKey,
        source: &mut dyn PreparedPublicationPort,
    ) -> Result<(), ServerError> {
        self.forward(session, source)
            .map_err(|_| ServerError::Disconnected)
    }

    fn close(&mut self) -> Result<(), ServerError> {
        TcpObserver::close(self).map_err(|_| ServerError::Disconnected)
    }
}

/// Singular host-side trusted-observer attachment.
#[derive(Default)]
pub struct TrustedObserverHost {
    session: Option<SessionKey>,
    generation: u64,
    endpoint: Option<Box<dyn ObserverEndpoint>>,
}

impl TrustedObserverHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn session(&self) -> Option<SessionKey> {
        self.session
    }

    pub fn is_attached(&self) -> bool {
        self.session.is_some()
    }

    /// Attaches a trusted observer through the authority and retains its endpoint.
    pub fn attach(
        &mut self,
        state: &mut AuthorityState,
        endpoint: Box<dyn ObserverEndpoint>,
    ) -> Result<SessionKey, ServerError> {
        if self.session.is_some() {
            return Err(ServerError::Capacity {
                resource: crate::contracts::Resource::TrustedObservers,
                limit: 1,
                observed: 2,
            });
        }
        let key = state.attach_trusted_observer()?;
        self.generation = self.generation.saturating_add(1);
        self.session = Some(key);
        self.endpoint = Some(endpoint);
        Ok(key)
    }

    pub(super) fn forward(&mut self, state: &mut AuthorityState) -> Result<(), ServerError> {
        if let (Some(session), Some(endpoint)) = (self.session, &mut self.endpoint) {
            endpoint.forward(session, state)?;
        }
        Ok(())
    }

    /// Detaches the observer session, then closes the endpoint. Idempotent when detached.
    pub fn close(&mut self, state: &mut AuthorityState) -> Result<(), ServerError> {
        let Some(session) = self.session.take() else {
            self.endpoint = None;
            self.generation = 0;
            return Ok(());
        };
        self.generation = 0;
        let detach = state.detach_trusted_observer(session);
        let close_result = self.endpoint.take().map(|mut endpoint| endpoint.close());
        detach?;
        match close_result {
            Some(Err(error)) => Err(error),
            _ => Ok(()),
        }
    }

    /// Queues a center update for the attached observer.
    pub fn set_center(
        &mut self,
        state: &mut AuthorityState,
        dimension: Dimension,
        center: ChunkPos,
    ) -> Result<(), ServerError> {
        let Some(session) = self.session else {
            return Err(ServerError::InvalidInput {
                field: "trusted_observer_disabled",
            });
        };
        state.set_trusted_observer_center(session, dimension, center)
    }

    /// Last center applied at a tick boundary, if any (`sequence > 0`).
    pub fn applied_center(&self, state: &AuthorityState) -> Option<(Dimension, ChunkPos, u64)> {
        let session = self.session?;
        state.applied_trusted_observer_center(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Resource, TickBudget};
    use crate::core::contracts::ServerLimits;
    use crate::core::state::TickContext;
    use std::sync::{Arc, Mutex};

    fn authority() -> AuthorityState {
        AuthorityState::try_new(
            ServerLimits::try_new(8, 4096, 512, 64, 64, 1_048_576).unwrap(),
            7,
        )
        .unwrap()
    }

    #[derive(Default)]
    struct RecordingEndpoint {
        closed: Arc<Mutex<usize>>,
        close_err: Option<ServerError>,
    }

    impl ObserverEndpoint for RecordingEndpoint {
        fn forward(
            &mut self,
            _: SessionKey,
            _: &mut dyn PreparedPublicationPort,
        ) -> Result<(), ServerError> {
            Ok(())
        }

        fn close(&mut self) -> Result<(), ServerError> {
            *self.closed.lock().unwrap() += 1;
            match self.close_err.take() {
                Some(err) => Err(err),
                None => Ok(()),
            }
        }
    }

    #[test]
    fn attach_close_set_center_applied_after_tick() {
        let mut state = authority();
        state.set_trusted_observer_enabled(true).unwrap();
        let closed = Arc::new(Mutex::new(0usize));
        let mut host = TrustedObserverHost::new();
        assert!(!host.is_attached());

        let key = host
            .attach(
                &mut state,
                Box::new(RecordingEndpoint {
                    closed: Arc::clone(&closed),
                    close_err: None,
                }),
            )
            .expect("attach");
        assert_eq!(host.session(), Some(key));
        assert!(state.is_trusted_observer(key));

        let center = ChunkPos::new(3, -2);
        host.set_center(&mut state, Dimension::OVERWORLD, center)
            .expect("set_center");
        assert!(host.applied_center(&state).is_none(), "pending until tick");

        {
            let _ctx = TickContext::for_tick(&mut state, TickBudget::full());
        }
        let applied = host.applied_center(&state).expect("applied after tick");
        assert_eq!(applied, (Dimension::OVERWORLD, center, 1));

        host.close(&mut state).expect("close");
        assert!(!host.is_attached());
        assert!(!state.is_trusted_observer(key));
        assert_eq!(*closed.lock().unwrap(), 1);
        assert_eq!(
            host.set_center(&mut state, Dimension::OVERWORLD, center),
            Err(ServerError::InvalidInput {
                field: "trusted_observer_disabled",
            })
        );
    }

    #[test]
    fn close_returns_endpoint_error_after_detach() {
        let mut state = authority();
        state.set_trusted_observer_enabled(true).unwrap();
        let closed = Arc::new(Mutex::new(0usize));
        let mut host = TrustedObserverHost::new();
        let key = host
            .attach(
                &mut state,
                Box::new(RecordingEndpoint {
                    closed: Arc::clone(&closed),
                    close_err: Some(ServerError::Internal {
                        invariant: "injected observer close",
                    }),
                }),
            )
            .unwrap();
        let err = host.close(&mut state).expect_err("close error");
        assert_eq!(
            err,
            ServerError::Internal {
                invariant: "injected observer close",
            }
        );
        assert!(!state.is_trusted_observer(key));
        assert_eq!(*closed.lock().unwrap(), 1);
        host.close(&mut state).unwrap();
        assert_eq!(*closed.lock().unwrap(), 1);
    }

    #[test]
    fn attach_refuses_when_disabled_and_second_attach() {
        let mut state = authority();
        let mut host = TrustedObserverHost::new();
        let err = host
            .attach(&mut state, Box::new(RecordingEndpoint::default()))
            .expect_err("disabled");
        assert_eq!(err, ServerError::InvalidInput { field: "session" });

        state.set_trusted_observer_enabled(true).unwrap();
        host.attach(&mut state, Box::new(RecordingEndpoint::default()))
            .unwrap();
        let err = host
            .attach(&mut state, Box::new(RecordingEndpoint::default()))
            .expect_err("second");
        assert!(matches!(
            err,
            ServerError::Capacity {
                resource: Resource::TrustedObservers,
                ..
            }
        ));
    }

    #[test]
    fn reattach_after_close() {
        let mut state = authority();
        state.set_trusted_observer_enabled(true).unwrap();
        let mut host = TrustedObserverHost::new();
        let first = host
            .attach(&mut state, Box::new(RecordingEndpoint::default()))
            .unwrap();
        host.close(&mut state).unwrap();
        let second = host
            .attach(&mut state, Box::new(RecordingEndpoint::default()))
            .unwrap();
        assert_ne!(first, second);
        assert!(state.is_trusted_observer(second));
        assert!(!state.is_trusted_observer(first));
    }

    #[test]
    fn non_overworld_center_refused() {
        let mut state = authority();
        state.set_trusted_observer_enabled(true).unwrap();
        let mut host = TrustedObserverHost::new();
        host.attach(&mut state, Box::new(RecordingEndpoint::default()))
            .unwrap();
        let nether = Dimension::new(1).unwrap();
        assert_eq!(
            host.set_center(&mut state, nether, ChunkPos::new(0, 0)),
            Err(ServerError::InvalidInput {
                field: "trusted_observer_center",
            })
        );
    }
}
