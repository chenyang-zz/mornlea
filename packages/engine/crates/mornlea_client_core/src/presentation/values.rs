use super::*;

/// Bounded display text with an explicit kind. `Name` admits at most 32
/// scalars and 128 bytes; `Command` 1024 bytes; `Speech` 256 bytes; `Target`
/// 64 bytes, where an empty target means a cleared local target. `Control`
/// admits the exact protocol control-message set: any valid UTF-8 up to 256
/// bytes and 256 scalars, including empty, padded and control-containing
/// values. Other kinds keep the accepted domain rules for trimming, control
/// and emptiness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TextKind {
    Name,
    Command,
    Speech,
    Target,
    Control,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedText {
    bytes: String,
    kind: TextKind,
}

impl BoundedText {
    pub const NAME_MAX_SCALARS: usize = 32;
    pub const NAME_MAX_BYTES: usize = 128;
    pub const COMMAND_MAX_BYTES: usize = 1024;
    pub const SPEECH_MAX_BYTES: usize = 256;
    pub const TARGET_MAX_BYTES: usize = 64;
    pub const CONTROL_MAX_BYTES: usize = 256;
    pub const CONTROL_MAX_SCALARS: usize = 256;

    pub fn try_new(bytes: String, kind: TextKind) -> Result<Self, ClientError> {
        let scalars = bytes.chars().count();
        let ok = match kind {
            TextKind::Name => {
                (1..=Self::NAME_MAX_SCALARS).contains(&scalars)
                    && bytes.len() <= Self::NAME_MAX_BYTES
                    && !bytes.is_empty()
            }
            TextKind::Command => !bytes.is_empty() && bytes.len() <= Self::COMMAND_MAX_BYTES,
            TextKind::Speech => !bytes.is_empty() && bytes.len() <= Self::SPEECH_MAX_BYTES,
            // An empty target is the cleared local target, not a violation.
            TextKind::Target => bytes.len() <= Self::TARGET_MAX_BYTES,
            TextKind::Control => {
                scalars <= Self::CONTROL_MAX_SCALARS && bytes.len() <= Self::CONTROL_MAX_BYTES
            }
        };
        if !ok {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { bytes, kind })
    }

    pub fn kind(&self) -> &TextKind {
        &self.kind
    }

    pub fn as_str(&self) -> &str {
        &self.bytes
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        1 + self.bytes.len()
    }
}

/// A finite world-space pose: finite block positions and finite radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    position: [f64; 3],
    yaw: f64,
    pitch: f64,
}

impl Pose {
    pub fn try_new(position: [f64; 3], yaw: f64, pitch: f64) -> Result<Self, ClientError> {
        if !position.iter().all(|value| value.is_finite()) || !yaw.is_finite() || !pitch.is_finite()
        {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            position,
            yaw,
            pitch,
        })
    }

    pub fn position(&self) -> [f64; 3] {
        self.position
    }

    pub fn yaw(&self) -> f64 {
        self.yaw
    }

    pub fn pitch(&self) -> f64 {
        self.pitch
    }
}

/// A finite look ray from a finite origin through accepted look angles with
/// a positive finite reach. The reach is bounded by the accepted authority
/// interaction distance of 6 blocks, the value the pilot's target and input
/// ray casts share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FiniteRay {
    origin: [f64; 3],
    look: domain::LookAngles,
    reach: f32,
}

impl FiniteRay {
    /// The accepted authority interaction distance.
    pub const MAX_REACH: f32 = 6.0;

    pub fn try_new(
        origin: [f64; 3],
        look: domain::LookAngles,
        reach: f32,
    ) -> Result<Self, ClientError> {
        if !origin.iter().all(|value| value.is_finite())
            || !reach.is_finite()
            || reach <= 0.0
            || reach > Self::MAX_REACH
        {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            origin,
            look,
            reach,
        })
    }

    pub fn origin(&self) -> [f64; 3] {
        self.origin
    }

    pub fn look(&self) -> domain::LookAngles {
        self.look
    }

    pub fn reach(&self) -> f32 {
        self.reach
    }
}

/// The local movement intent beside one confirmed pose.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementIntent {
    control: Option<domain::PlayerControl>,
    on_ground: bool,
}

impl MovementIntent {
    pub fn try_new(
        control: Option<domain::PlayerControl>,
        on_ground: bool,
    ) -> Result<Self, ClientError> {
        Ok(Self { control, on_ground })
    }

    pub fn control(&self) -> Option<&domain::PlayerControl> {
        self.control.as_ref()
    }

    pub fn on_ground(&self) -> bool {
        self.on_ground
    }
}

/// Why one authoritative correction replayed the journal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CorrectionReason {
    AuthoritativeReset,
    AcknowledgedReplay,
    RejectedInput,
}

/// One correction: the last input sequence it covers and its reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Correction {
    last_input_sequence: u64,
    reason: CorrectionReason,
}

impl Correction {
    pub fn try_new(
        last_input_sequence: u64,
        reason: CorrectionReason,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            last_input_sequence,
            reason,
        })
    }

    pub fn last_input_sequence(&self) -> u64 {
        self.last_input_sequence
    }

    pub fn reason(&self) -> CorrectionReason {
        self.reason
    }
}

/// The outcome of one inventory or placement interaction, with its actual
/// sequence. Command rejection and placement success are distinct outcomes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiOutcome {
    Rejected {
        sequence: u64,
        reason: domain::RejectReason,
    },
    PlacementAccepted {
        sequence: u64,
    },
}

/// One task observation: the accepted observation key, the companion it was
/// addressed to, the restated command and the lifecycle state. There is no
/// task id, no generation, no progress percentage and no pending/running
/// wire state, so none can be displayed.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskView {
    observation: ObservationKey,
    companion: domain::CompanionSpeaker,
    command: CommandText,
    state: TaskState,
}

impl TaskView {
    pub fn try_new(
        observation: ObservationKey,
        companion: domain::CompanionSpeaker,
        command: CommandText,
        state: TaskState,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            observation,
            companion,
            command,
            state,
        })
    }

    pub fn observation(&self) -> &ObservationKey {
        &self.observation
    }

    pub fn companion(&self) -> &domain::CompanionSpeaker {
        &self.companion
    }

    pub fn command(&self) -> &CommandText {
        &self.command
    }

    pub fn state(&self) -> &TaskState {
        &self.state
    }
}

/// The mirror-derived presentation of the current checked ray target and its
/// registered display name. It is a derived local value, explicitly not an
/// authoritative prompt packet.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    target: BlockPos,
    label: BoundedText,
}

impl PromptView {
    pub fn try_new(target: BlockPos, label: BoundedText) -> Result<Self, ClientError> {
        Ok(Self { target, label })
    }

    pub fn target(&self) -> BlockPos {
        self.target
    }

    pub fn label(&self) -> &BoundedText {
        &self.label
    }
}

/// The closed inventory UI view set. These variants wrap the accepted checked
/// domain payloads; no recipe result or equipped-armor field exists here.
#[derive(Clone, Debug, PartialEq)]
pub enum InventoryUiView {
    Inventory(InventoryState),
    Crafting(domain::CraftingState),
    Furnace(domain::FurnaceState),
    Chest(domain::ChestState),
    Closed(domain::ContainerRef),
    Rejected(domain::CommandRejection),
}

/// The closed world UI view set.
pub type EnvironmentView = WorldState;

pub type SurvivalView = SurvivalState;

#[derive(Clone, Debug, PartialEq)]
pub enum WorldUiView {
    Environment(EnvironmentView),
    Survival(SurvivalView),
    Chat(ChatEvent),
    Task(TaskView),
    Prompt(Option<PromptView>),
}

/// A registered audio cue identity. Only the cue ids the measured inventory
/// registered through its audio source are admitted: the seven pilot cues
/// (0..=6: UI click, mining complete, eating complete, damage, water splash,
/// combat hit, snow step).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, PartialOrd, Ord)]
pub struct CueId(u16);

impl CueId {
    /// The highest registered cue id of the measured inventory source.
    pub const MAX_REGISTERED: u16 = 6;

    pub fn try_new(value: u16) -> Result<Self, ClientError> {
        if value > Self::MAX_REGISTERED {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self(value))
    }

    pub fn get(self) -> u16 {
        self.0
    }
}

/// A finite gain in the closed 0..=1 range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FiniteUnit(f32);

impl FiniteUnit {
    pub fn try_new(value: f32) -> Result<Self, ClientError> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self(value))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// A finite strictly positive scalar, for playback pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FinitePositive(f32);

impl FinitePositive {
    pub fn try_new(value: f32) -> Result<Self, ClientError> {
        if !value.is_finite() || value <= 0.0 {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self(value))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

/// The closed resource key set of one lifecycle record's invalidation order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceKey {
    InputJournal,
    PreparationQueue,
    PresentationFrames,
    BridgeHandles,
    Feature(u64),
}

/// Reports one increment, saturating at `u64::MAX`. A saturated counter is
/// explicitly reported as incomplete evidence by the diagnostics contract,
/// never silent wrap.
pub(crate) fn bump(field: &mut u64) {
    *field = field.saturating_add(1);
}

/// The closed cue provenance. Confirmed cues exist even without a universal
/// event id, predicted cues carry their input sequence, and local cues carry
/// a native local event sequence and never claim server confirmation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CueProvenance {
    Confirmed {
        observation: ObservationKey,
        authoritative_event_id: Option<u64>,
    },
    Predicted {
        input_sequence: u64,
    },
    Local {
        local_event_sequence: u64,
    },
}
