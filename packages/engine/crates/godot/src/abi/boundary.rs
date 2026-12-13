use ::client_core::contracts::CloseReason;
use ::client_core::contracts::InputReceipt;
use ::client_core::contracts::StepReport;
use ::client_core::contracts::{
    ClientError, ClientIdentity, ClientLimits, ClientWorkBudget, ConfirmedRevision, Endpoint,
    SessionEpoch,
};
use ::client_core::input::{
    ClientIntent, ClientIntentKind, ContainerToken, CraftingViewToken, InputAction, InputBatch,
};
use ::client_core::prediction::MiningFeedback;
use ::client_core::presentation::frame::{FamilyFrame, FamilyRecords, PresentationFrame};
use ::client_core::presentation::{CueProvenance, InputReceiptState, InventoryUiView, WorldUiView};
use domain::{
    ChatBody, ChatIntent, CommandText, ContainerKind, ContainerMove, ContainerRef, CraftingMove,
    CraftingSize, HeldActions, HotbarSlot, InventoryMove, ItemStack, LookAngles, MiningState,
    PartialMove, PlacementIntent, PlayerControl, PlayerControlParts, PlayerId, ResyncIntent,
    StackSource, StackView, TaskState,
};
use protocol::LoginStart;

// ------------------------------------------------------------------
// The engine-neutral value model
// ------------------------------------------------------------------

/// One host-owned boundary leaf, struct, vector or tagged union copied
/// out of the native marshalling before any decoding runs.
///
/// The closed leaf set is exactly what the facade contract admits:
/// booleans, checked integers (every signed or small unsigned field),
/// finite floats, text, vectors, struct field lists and tagged unions.
/// There is no null-int coercion and no absent-field default: `Null` is
/// the option marker only.
#[derive(Clone, Debug, PartialEq)]
pub enum BoundaryValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    List(Vec<BoundaryValue>),
    Fields(Vec<(String, BoundaryValue)>),
}

/// Bounds native input traversal before copying or recursing. These ceilings
/// cover the largest checked action with both optional token records;
/// output publications have their separate core-owned frame limits.
#[derive(Default)]
pub struct InputConversionBudget {
    nodes: usize,
    text_bytes: usize,
}

impl InputConversionBudget {
    pub const MAX_DEPTH: usize = 9;
    pub const MAX_NODES: usize = 3 + 128 * 30;
    pub const MAX_ARRAY: usize = 128;
    pub const MAX_DICTIONARY: usize = 12;
    pub const MAX_TEXT_BYTES: usize = 1024;
    pub const MAX_KEY_BYTES: usize = 32;
    // Each value has at most one dictionary key and one text payload.
    const MAX_TOTAL_TEXT_BYTES: usize =
        Self::MAX_NODES * (Self::MAX_TEXT_BYTES + Self::MAX_KEY_BYTES);

    pub fn node(&mut self, depth: usize) -> Result<(), ClientError> {
        if depth == 0 || depth > Self::MAX_DEPTH || self.nodes == Self::MAX_NODES {
            return Err(ClientError::InvalidInput);
        }
        self.nodes += 1;
        Ok(())
    }

    pub fn array(&self, len: usize) -> Result<(), ClientError> {
        if len > Self::MAX_ARRAY {
            Err(ClientError::InvalidInput)
        } else {
            Ok(())
        }
    }

    pub fn dictionary(&self, len: usize) -> Result<(), ClientError> {
        if len > Self::MAX_DICTIONARY {
            Err(ClientError::InvalidInput)
        } else {
            Ok(())
        }
    }

    pub fn text(&mut self, bytes: usize) -> Result<(), ClientError> {
        self.charge_text(bytes, Self::MAX_TEXT_BYTES)
    }

    pub fn key(&mut self, bytes: usize) -> Result<(), ClientError> {
        self.charge_text(bytes, Self::MAX_KEY_BYTES)
    }

    fn charge_text(&mut self, bytes: usize, maximum: usize) -> Result<(), ClientError> {
        if bytes > maximum || bytes > Self::MAX_TOTAL_TEXT_BYTES - self.text_bytes {
            return Err(ClientError::InvalidInput);
        }
        self.text_bytes += bytes;
        Ok(())
    }
}

/// The outer native guard includes conversion and output marshalling;
/// thread refusal must precede all engine-value traversal.
pub fn guard_native<T>(
    on_main_thread: bool,
    call: impl FnOnce() -> Result<T, ClientError>,
) -> Result<T, ClientError> {
    if !on_main_thread {
        return Err(ClientError::Internal);
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .unwrap_or(Err(ClientError::Internal))
}

/// Enforce batch ownership before any per-action decoding or allocation.
pub fn check_input_action_count(len: usize) -> Result<(), ClientError> {
    if len > ClientLimits::MAX_QUEUED_INPUT_EVENTS {
        Err(ClientError::Capacity)
    } else {
        Ok(())
    }
}

impl BoundaryValue {
    /// Builds a struct value from field pairs.
    pub fn fields<const N: usize>(pairs: [(&str, BoundaryValue); N]) -> Self {
        Self::Fields(
            pairs
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        )
    }

    /// Builds a tagged union value: exactly `tag` and `value`.
    pub fn tagged(tag: &str, value: BoundaryValue) -> Self {
        Self::fields([("tag", Self::Text(tag.to_string())), ("value", value)])
    }

    /// The named field of a struct value.
    pub fn field(&self, name: &str) -> Option<&BoundaryValue> {
        match self {
            Self::Fields(pairs) => pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The tag and payload of a tagged union value.
    pub fn tag(&self) -> Option<(&str, &BoundaryValue)> {
        self.exact_fields(&["tag", "value"]).ok()?;
        let tag = self.field("tag")?;
        let value = self.field("value")?;
        let tag = match tag {
            Self::Text(text) => text.as_str(),
            _ => return None,
        };
        Some((tag, value))
    }

    /// Rejects a struct value whose field set is not exactly `names`.
    pub fn exact_fields(&self, names: &[&str]) -> Result<(), ClientError> {
        let Self::Fields(pairs) = self else {
            return Err(ClientError::InvalidInput);
        };
        if pairs.len() != names.len() {
            return Err(ClientError::InvalidInput);
        }
        for name in names {
            if !pairs.iter().any(|(key, _)| key == name) {
                return Err(ClientError::InvalidInput);
            }
        }
        Ok(())
    }

    pub fn as_bool(&self) -> Result<bool, ClientError> {
        match self {
            Self::Bool(value) => Ok(*value),
            _ => Err(ClientError::InvalidInput),
        }
    }

    /// A checked integer leaf inside `min..=max`; booleans and floats
    /// never coerce to integers.
    pub fn as_int_in(&self, min: i64, max: i64) -> Result<i64, ClientError> {
        match self {
            Self::Int(value) if min <= *value && *value <= max => Ok(*value),
            _ => Err(ClientError::InvalidInput),
        }
    }

    /// A finite float leaf; NaN and infinities reject the whole batch.
    pub fn as_finite_float(&self) -> Result<f64, ClientError> {
        match self {
            Self::Float(value) if value.is_finite() => Ok(*value),
            _ => Err(ClientError::InvalidInput),
        }
    }

    pub fn as_text(&self) -> Result<&str, ClientError> {
        match self {
            Self::Text(value) => Ok(value.as_str()),
            _ => Err(ClientError::InvalidInput),
        }
    }

    pub fn as_list(&self) -> Result<&[BoundaryValue], ClientError> {
        match self {
            Self::List(items) => Ok(items.as_slice()),
            _ => Err(ClientError::InvalidInput),
        }
    }
}

/// A required struct field.
fn required<'a>(value: &'a BoundaryValue, name: &str) -> Result<&'a BoundaryValue, ClientError> {
    value.field(name).ok_or(ClientError::InvalidInput)
}

/// An optional field: present-and-null and absent are both `None` only
/// when the caller says null is legal; the facade carries every optional
/// field explicitly, so a missing key is a shape error.
fn optional<'a>(value: &'a BoundaryValue, name: &str) -> Result<&'a BoundaryValue, ClientError> {
    value.field(name).ok_or(ClientError::InvalidInput)
}

// ------------------------------------------------------------------
// Canonical text and hex codecs
// ------------------------------------------------------------------

/// Decodes one canonical decimal `u64` text: nonempty, at most twenty
/// ASCII digits, no sign, and no leading zero unless the value is zero.
/// Everything else — including `u64::MAX + 1` — rejects the whole batch.
pub fn u64_from_text(value: &BoundaryValue) -> Result<u64, ClientError> {
    let text = value.as_text()?;
    if text.is_empty() || text.len() > 20 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ClientError::InvalidInput);
    }
    if text.len() > 1 && text.starts_with('0') {
        return Err(ClientError::InvalidInput);
    }
    text.parse::<u64>().map_err(|_| ClientError::InvalidInput)
}

/// Renders one `u64` as canonical decimal text; the rendering is
/// canonical by construction.
pub fn u64_text(value: u64) -> BoundaryValue {
    BoundaryValue::Text(value.to_string())
}

fn u8_from(value: &BoundaryValue) -> Result<u8, ClientError> {
    u8::try_from(value.as_int_in(0, i64::from(u8::MAX))?).map_err(|_| ClientError::InvalidInput)
}

fn u16_from(value: &BoundaryValue) -> Result<u16, ClientError> {
    u16::try_from(value.as_int_in(0, i64::from(u16::MAX))?).map_err(|_| ClientError::InvalidInput)
}

fn u32_from(value: &BoundaryValue) -> Result<u32, ClientError> {
    u32::try_from(value.as_int_in(0, i64::from(u32::MAX))?).map_err(|_| ClientError::InvalidInput)
}

fn i32_from(value: &BoundaryValue) -> Result<i32, ClientError> {
    i32::try_from(value.as_int_in(i64::from(i32::MIN), i64::from(i32::MAX))?)
        .map_err(|_| ClientError::InvalidInput)
}

fn i8_from(value: &BoundaryValue) -> Result<i8, ClientError> {
    i8::try_from(value.as_int_in(i64::from(i8::MIN), i64::from(i8::MAX))?)
        .map_err(|_| ClientError::InvalidInput)
}

/// Decodes one lowercase hex string of exactly `2 * N` digits into `N`
/// bytes. Uppercase digits, dashes, odd lengths and wrong lengths all
/// reject: the facade admits exactly one spelling.
fn hex_bytes<const N: usize>(value: &BoundaryValue) -> Result<[u8; N], ClientError> {
    let text = value.as_text()?;
    if text.len() != 2 * N {
        return Err(ClientError::InvalidInput);
    }
    let mut bytes = [0u8; N];
    for (index, pair) in text.as_bytes().chunks(2).enumerate() {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;
        bytes[index] = (high << 4) | low;
    }
    Ok(bytes)
}

fn hex_digit(byte: u8) -> Result<u8, ClientError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(ClientError::InvalidInput),
    }
}

/// Renders bytes as fixed-length lowercase hex.
pub fn hex_text(bytes: &[u8]) -> BoundaryValue {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0F)]));
    }
    BoundaryValue::Text(text)
}

/// A 32-digit lowercase-hex UUID identity.
pub fn uuid_from_hex(value: &BoundaryValue) -> Result<[u8; 16], ClientError> {
    hex_bytes::<16>(value)
}

// ------------------------------------------------------------------
// The core token and the closed failure envelope
// ------------------------------------------------------------------

/// The private core token: a nonzero arena slot plus its generation.
/// Tokens are values, never pointers, and a stale generation fails the
/// lookup before any core dereference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreTokenValue {
    slot: u32,
    generation: u64,
}

impl CoreTokenValue {
    pub fn new(slot: u32, generation: u64) -> Result<Self, ClientError> {
        if slot == 0 {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self { slot, generation })
    }

    pub fn slot(self) -> u32 {
        self.slot
    }

    pub fn generation(self) -> u64 {
        self.generation
    }

    pub fn to_boundary(self) -> BoundaryValue {
        BoundaryValue::fields([
            ("slot", BoundaryValue::Int(i64::from(self.slot))),
            ("generation", u64_text(self.generation)),
        ])
    }

    pub fn from_boundary(value: &BoundaryValue) -> Result<Self, ClientError> {
        value.exact_fields(&["slot", "generation"])?;
        let slot = u32_from(required(value, "slot")?)?;
        let generation = u64_from_text(required(value, "generation")?)?;
        Self::new(slot, generation)
    }
}

/// The closed failure class names, one per `ClientError` variant, in the
/// contract's declared vocabulary.
pub fn client_error_class(error: &ClientError) -> &'static str {
    match error {
        ClientError::InvalidInput => "InvalidInput",
        ClientError::IncompatibleVersion => "IncompatibleVersion",
        ClientError::InvalidState => "InvalidState",
        ClientError::StaleEpoch => "StaleEpoch",
        ClientError::Capacity => "Capacity",
        ClientError::Timeout => "Timeout",
        ClientError::Disconnected => "Disconnected",
        ClientError::Io => "Io",
        ClientError::Internal => "Internal",
    }
}

/// The `ErrorValue` of one failure: the closed class name beside null
/// detail slots. Capacity detail comes from the owning core; this
/// boundary never fabricates a resource, limit or observation value.
pub fn error_value(error: &ClientError) -> BoundaryValue {
    BoundaryValue::fields([
        (
            "class",
            BoundaryValue::Text(client_error_class(error).to_string()),
        ),
        ("resource", BoundaryValue::Null),
        ("limit", BoundaryValue::Null),
        ("observed", BoundaryValue::Null),
    ])
}

/// The closed method envelope: success carries `value` and a null
/// error; failure carries a null value and the `ErrorValue`.
pub fn outcome(result: Result<BoundaryValue, ClientError>) -> BoundaryValue {
    match result {
        Ok(value) => BoundaryValue::fields([
            ("ok", BoundaryValue::Bool(true)),
            ("value", value),
            ("error", BoundaryValue::Null),
        ]),
        Err(error) => BoundaryValue::fields([
            ("ok", BoundaryValue::Bool(false)),
            ("value", BoundaryValue::Null),
            ("error", error_value(&error)),
        ]),
    }
}

/// The marshalling admission of a two-argument facade call: the call may
/// dispatch only when every argument marshalled. Any refusal — including
/// a late one behind an already-marshalled first argument — joins into
/// one `Err`, so the bridge answers the closed invalid-input envelope
/// without invoking the routine and without ever dispatching on a
/// partially marshalled argument list. This decision is engine-free on
/// purpose: the bridge marshals the native variants and the engine-free
/// tests pin this exact admission, because no engine-free test can
/// construct the hostile native leaves themselves.
pub fn join_arguments2<E>(
    first: Result<BoundaryValue, E>,
    second: Result<BoundaryValue, E>,
) -> Result<(BoundaryValue, BoundaryValue), E> {
    match (first, second) {
        (Ok(first), Ok(second)) => Ok((first, second)),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

/// The three-argument marshalling admission: the same rule as
/// [`join_arguments2`] over three marshalled arguments.
pub fn join_arguments3<E>(
    first: Result<BoundaryValue, E>,
    second: Result<BoundaryValue, E>,
    third: Result<BoundaryValue, E>,
) -> Result<(BoundaryValue, BoundaryValue, BoundaryValue), E> {
    match (first, second, third) {
        (Ok(first), Ok(second), Ok(third)) => Ok((first, second, third)),
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
    }
}

// ------------------------------------------------------------------
// Method-argument decoding
// ------------------------------------------------------------------

/// The twelve limit fields of one checked `ClientLimits` value, in the
/// frozen constructor order.
const LIMIT_FIELDS: [&str; 12] = [
    "queued_input_events",
    "inbound_observations",
    "inbound_bytes",
    "outbound_commands",
    "outbound_bytes",
    "prediction_journal",
    "message_work",
    "mesh_work",
    "preparation_results",
    "preparation_bytes",
    "family_records",
    "frame_bytes",
];

#[path = "decode.rs"]
mod decode;
pub(super) use decode::render_close_reason;
#[cfg_attr(test, allow(unused_imports))]
pub use decode::*;
#[path = "render/mod.rs"]
mod render;
#[cfg_attr(test, allow(unused_imports))]
pub use render::render_frame;
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use render::{FrameProjection, render_projection};
