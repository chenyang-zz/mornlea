use super::*;

impl SessionRecord {
    pub fn try_new(
        header: RecordHeader,
        phase: SessionPhase,
        player_id: Option<PlayerId>,
        terminal: Option<CloseReason>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            phase,
            player_id,
            terminal,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn phase(&self) -> &SessionPhase {
        &self.phase
    }

    pub fn player_id(&self) -> Option<PlayerId> {
        self.player_id
    }

    pub fn terminal(&self) -> Option<&CloseReason> {
        self.terminal.as_ref()
    }
}

impl InputRecord {
    pub fn try_new(
        header: RecordHeader,
        local_sequence: Option<u64>,
        intent_kind: ClientIntentKind,
        receipt: InputReceiptState,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            local_sequence,
            intent_kind,
            receipt,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn local_sequence(&self) -> Option<u64> {
        self.local_sequence
    }

    pub fn intent_kind(&self) -> ClientIntentKind {
        self.intent_kind
    }

    pub fn receipt(&self) -> &InputReceiptState {
        &self.receipt
    }
}
