use super::*;

impl AuthorityState {
    pub fn phase(&self) -> ServerPhase {
        self.phase
    }

    pub fn next_tick(&self) -> u64 {
        self.next_tick
    }

    pub fn world_seed(&self) -> i64 {
        self.world_seed
    }

    pub fn limits(&self) -> ServerLimits {
        self.limits
    }

    /// Returns the authoritative per-session publication radius.
    ///
    /// The admitted declared distance plus one, clamped to the server view
    /// bound. Absent sessions yield no wanted set.
    pub(crate) fn session_view_radius(&self, session: SessionKey) -> Option<u8> {
        let record = self.sessions.get(&session)?;
        let derived = usize::from(record.view_distance).saturating_add(1);
        let clamped = derived.min(self.limits.view_radius());
        u8::try_from(clamped).ok()
    }

    pub fn admit(
        &mut self,
        login: AdmittedLogin,
        transport: TransportKind,
    ) -> Result<SessionKey, ServerError> {
        self.allocate(login, transport)
    }

    pub fn submit(
        &mut self,
        session: SessionKey,
        intent: PlayIntent,
    ) -> Result<SubmissionReceipt, ServerError> {
        self.accept(session, intent)
    }

    pub(crate) fn tick_failure(&self) -> Option<ServerError> {
        self.tick_failure
    }

    /// Partial mutations retain ownership, but this authority cannot resume or save them.
    pub(crate) fn fail_tick(&mut self, error: ServerError) -> ServerError {
        let retained = *self.tick_failure.get_or_insert(error);
        if self.phase == ServerPhase::Running {
            self.phase = ServerPhase::Closing;
        }
        retained
    }
}
