/// Validation and construction failures for domain records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DomainError {
    IncompleteIdentity,
    InvalidDimension,
    InvalidHotbarSlot,
    InvalidIdentity,
    InvalidText,
    NonFiniteRotation,
    UnknownId,
    InvalidItem,
    InvalidCount,
    InvalidDurability,
    InvalidComponents,
    InvalidCooldown,
    InvalidDropSlot,
    InvalidDropGeneration,
    InvalidContainerSlot,
    InvalidContainerGeneration,
    InvalidContainerKind,
    InvalidCraftingResidue,
    InvalidFurnaceTimers,
    InvalidFurnaceSlot,
    InvalidSlot,
    SourceEqualsTarget,
    CraftingMoveInsideInventory,
    FurnaceOutputAsTarget,
    InvalidSurvivalValue,
    InvalidDayPhaseOffset,
    InvalidWeather,
    InvalidSeason,
    InvalidMiningState,
    InvalidCombatHit,
    InvalidCombatTarget,
    InvalidSequence,
    InsufficientScratch,
    DuplicateArrival,
    InvalidBlock,
    InvalidBiome,
    InvalidBiomeSection,
    InvalidSectionBits,
    InvalidSectionPalette,
    InvalidSectionWords,
    InvalidSectionHighBits,
    InvalidSectionSlot,
    InvalidRevision,
    InvalidBlockY,
    InvalidBlockChunk,
    InvalidChangeOrder,
    InvalidForgetChunks,
    EmptyStateBatch,
    InvalidStateOrder,
    InvalidCompanionDimension,
    InvalidCompanionPitch,
    NonFiniteValue,
    BatchTooLarge,
    Allocation,
    InvalidBlockIndex,
    InvalidLocomotionState,
}

fn is_uuid_v4(bytes: [u8; 16]) -> bool {
    bytes != [0; 16] && bytes[6] >> 4 == 4 && bytes[8] & 0xc0 == 0x80
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PlayerId([u8; 16]);

impl PlayerId {
    /// Wraps wire bytes, rejecting zero, non-v4, or non-RFC-4122 variants.
    pub fn try_from_bytes(bytes: [u8; 16]) -> Result<Self, DomainError> {
        if !is_uuid_v4(bytes) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(bytes))
    }

    pub fn bytes(self) -> [u8; 16] {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CompanionId([u8; 16]);

impl CompanionId {
    /// Wraps wire bytes, rejecting zero, non-v4, or non-RFC-4122 variants.
    pub fn try_from_bytes(bytes: [u8; 16]) -> Result<Self, DomainError> {
        if !is_uuid_v4(bytes) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(bytes))
    }

    pub fn bytes(self) -> [u8; 16] {
        self.0
    }
}

fn is_nonzero_entity_id(id: u64) -> bool {
    id != 0
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HostileId(u64);

impl HostileId {
    pub fn try_new(id: u64) -> Result<Self, DomainError> {
        if !is_nonzero_entity_id(id) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PassiveId(u64);

impl PassiveId {
    pub fn try_new(id: u64) -> Result<Self, DomainError> {
        if !is_nonzero_entity_id(id) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProjectileId(u64);

impl ProjectileId {
    pub fn try_new(id: u64) -> Result<Self, DomainError> {
        if !is_nonzero_entity_id(id) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FallingBlockId(u64);

impl FallingBlockId {
    pub fn try_new(id: u64) -> Result<Self, DomainError> {
        if !is_nonzero_entity_id(id) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PrimedTntId(u64);

impl PrimedTntId {
    pub fn try_new(id: u64) -> Result<Self, DomainError> {
        if !is_nonzero_entity_id(id) {
            return Err(DomainError::InvalidIdentity);
        }
        Ok(Self(id))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

/// Supported contract versions; must match `testdata/runtime-migration/contracts.json`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Identities {
    pub protocol: String,
    pub engine_abi: u32,
    pub agent_http: String,
    pub agent_mcp: String,
}

impl Identities {
    pub fn current() -> Self {
        Self {
            protocol: "current".into(),
            engine_abi: 11,
            agent_http: "v1".into(),
            agent_mcp: "v1".into(),
        }
    }

    /// Rejects zero versions or empty contract labels.
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.protocol.trim().is_empty()
            || self.engine_abi == 0
            || self.agent_http.trim().is_empty()
            || self.agent_mcp.trim().is_empty()
        {
            return Err(DomainError::IncompleteIdentity);
        }
        Ok(())
    }
}

/// Replay identity for offline differential comparison.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayIdentity {
    pub source_revision: String,
    pub corpus_digest: String,
    pub identities: Identities,
    pub seed: u64,
}

impl ReplayIdentity {
    pub fn new(
        source_revision: impl Into<String>,
        corpus_digest: impl Into<String>,
        identities: Identities,
        seed: u64,
    ) -> Result<Self, DomainError> {
        let source_revision = source_revision.into();
        let corpus_digest = corpus_digest.into();
        if source_revision.trim().is_empty() || corpus_digest.trim().is_empty() {
            return Err(DomainError::IncompleteIdentity);
        }
        identities.validate()?;
        Ok(Self {
            source_revision,
            corpus_digest,
            identities,
            seed,
        })
    }
}
