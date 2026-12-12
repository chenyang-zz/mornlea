use super::*;

/// Bounded owner-maintained queue counters with saturating reporting.
/// Saturation is explicitly reported as incomplete evidence, never silent
/// wrap: a saturated counter is `u64::MAX`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QueueCounters {
    pub(crate) input: u64,
    pub(crate) inbound_records: u64,
    pub(crate) inbound_bytes: u64,
    pub(crate) outbound_records: u64,
    pub(crate) outbound_bytes: u64,
    pub(crate) journal: u64,
    pub(crate) preparation: u64,
}

impl QueueCounters {
    pub fn input(&self) -> u64 {
        self.input
    }

    pub fn inbound_records(&self) -> u64 {
        self.inbound_records
    }

    pub fn inbound_bytes(&self) -> u64 {
        self.inbound_bytes
    }

    pub fn outbound_records(&self) -> u64 {
        self.outbound_records
    }

    pub fn outbound_bytes(&self) -> u64 {
        self.outbound_bytes
    }

    pub fn journal(&self) -> u64 {
        self.journal
    }

    pub fn preparation(&self) -> u64 {
        self.preparation
    }

    pub fn try_new(
        input: u64,
        inbound_records: u64,
        inbound_bytes: u64,
        outbound_records: u64,
        outbound_bytes: u64,
        journal: u64,
        preparation: u64,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            input,
            inbound_records,
            inbound_bytes,
            outbound_records,
            outbound_bytes,
            journal,
            preparation,
        })
    }
}

/// Bounded rejection counters by error class, saturating the same way.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ErrorClassCounters {
    pub(crate) invalid: u64,
    pub(crate) capacity: u64,
    pub(crate) stale: u64,
    pub(crate) disconnected: u64,
    pub(crate) io: u64,
    pub(crate) internal: u64,
}

impl ErrorClassCounters {
    pub fn invalid(&self) -> u64 {
        self.invalid
    }

    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    pub fn stale(&self) -> u64 {
        self.stale
    }

    pub fn disconnected(&self) -> u64 {
        self.disconnected
    }

    pub fn io(&self) -> u64 {
        self.io
    }

    pub fn internal(&self) -> u64 {
        self.internal
    }

    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        invalid: u64,
        capacity: u64,
        stale: u64,
        disconnected: u64,
        io: u64,
        internal: u64,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            invalid,
            capacity,
            stale,
            disconnected,
            io,
            internal,
        })
    }

    pub(crate) fn record(&mut self, class: ClientError) {
        let field = match class {
            ClientError::InvalidInput | ClientError::IncompatibleVersion => &mut self.invalid,
            ClientError::Capacity => &mut self.capacity,
            ClientError::StaleEpoch | ClientError::InvalidState | ClientError::Timeout => {
                &mut self.stale
            }
            ClientError::Disconnected => &mut self.disconnected,
            ClientError::Io => &mut self.io,
            ClientError::Internal => &mut self.internal,
        };
        bump(field);
    }
}

/// The checked producer identity of one diagnostics record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerIdentity {
    source_sha: [u8; 20],
    contract_sha: [u8; 32],
}

impl ProducerIdentity {
    pub fn try_new(source_sha: [u8; 20], contract_sha: [u8; 32]) -> Result<Self, ClientError> {
        Ok(Self {
            source_sha,
            contract_sha,
        })
    }

    pub fn source_sha(&self) -> [u8; 20] {
        self.source_sha
    }

    pub fn contract_sha(&self) -> [u8; 32] {
        self.contract_sha
    }
}
