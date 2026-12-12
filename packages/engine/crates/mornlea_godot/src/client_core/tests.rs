use super::{
    ClientHandle, CoreCalls, EXPORT_SYMBOLS, ProducerCore, ProducerVTable, PullOutcome, Status,
    status_text,
};
use crate::abi::{
    self, IDENTITY_HEADER_BYTES, STATUS_ABI_MISMATCH, STATUS_COUNT, STATUS_DISCONNECTED,
    STATUS_INPUT_REJECTED, STATUS_INSUFFICIENT_CAPACITY, STATUS_INTERNAL, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_HANDLE, STATUS_INVALID_STATE, STATUS_OK, STATUS_PANIC, STEP_REQUEST_BYTES,
};
use core::mem::{align_of, size_of};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const HEADER_TEXT: &str =
    include_str!("../../../../../client/cmd/mornlea-godot-core/include/mornlea_client_core.h");
const EXPORTS_GO: &str = include_str!("../../../../../client/cmd/mornlea-godot-core/exports.go");
const MODULE_SOURCE: &str = include_str!("../client_core.rs");
const PRODUCER_SOURCE: &str = include_str!("producer.rs");

/// Collapse every whitespace run to one space so tests can compare
/// source text and header comments without depending on wrapping.
fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse the `//export` symbol names from the producer's `exports.go` in
/// declaration order. The wrappers are the shared library's sole entry
/// points, so this list is the producer-side truth the extern block must
/// mirror.
fn exported_symbols() -> Vec<String> {
    let mut symbols = Vec::new();
    for raw in EXPORTS_GO.lines() {
        let Some(name) = raw.trim().strip_prefix("//export ") else {
            continue;
        };
        let name = name.trim();
        assert!(
            name.chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_'),
            "malformed export name {name}"
        );
        assert!(!symbols.contains(&name.to_string()), "export {name} twice");
        symbols.push(name.to_string());
    }
    assert!(!symbols.is_empty(), "exports were not parsed");
    symbols
}

/// Extract the declarations of the module's extern block from its own
/// source text, whitespace-normalized, in declaration order. Parsing the
/// module itself ties the pinned name list to the actual declarations:
/// a renamed, reordered, or re-typed extern item fails the pin instead of
/// passing vacuously against the constant alone.
fn extern_declarations() -> Vec<String> {
    let lines: Vec<&str> = MODULE_SOURCE.lines().collect();
    let openers: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == "unsafe extern \"C\" {")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        openers.len(),
        1,
        "the module must hold exactly one extern block"
    );
    let closer = lines[openers[0] + 1..]
        .iter()
        .position(|line| line.trim() == "}")
        .expect("extern block closer");
    let body: Vec<&str> = lines[openers[0] + 1..openers[0] + 1 + closer]
        .iter()
        .copied()
        .filter(|line| !line.trim().starts_with("//"))
        .collect();
    let joined = body.join("\n");
    let mut declarations = Vec::new();
    for segment in joined.split(';') {
        let normalized = normalize_whitespace(segment);
        if normalized.is_empty() {
            continue;
        }
        // Whitespace collapsing leaves spaces adjacent to the wrapping
        // punctuation rustfmt introduces (after the opening parenthesis,
        // before the closing one, and after a trailing argument comma);
        // drop those so the pin is formatting-independent.
        declarations.push(
            normalized
                .replace(", )", ")")
                .replace("( ", "(")
                .replace(" )", ")"),
        );
    }
    declarations
}

/// The name of one parsed extern declaration.
fn declaration_name(declaration: &str) -> &str {
    let without_prefix = declaration
        .strip_prefix("fn ")
        .expect("declaration starts with fn");
    &without_prefix[..without_prefix.find('(').expect("declaration argument list")]
}

/// Extract and normalize the block comment immediately preceding line
/// `define_index` of the header. The status defines each carry their
/// one-line meaning in an adjacent comment; the adjacency itself is
/// part of the contract, so a define without its comment fails here.
fn header_comment_text(lines: &[&str], define_index: usize) -> String {
    let previous = lines[define_index - 1].trim();
    assert!(
        previous.ends_with("*/"),
        "status define at line {} lacks an adjacent documenting comment",
        define_index + 1
    );
    let mut start = define_index - 1;
    while !lines[start].trim().starts_with("/*") {
        assert!(start > 0, "comment block has no opener");
        start -= 1;
    }
    let block = lines[start..define_index]
        .iter()
        .map(|line| line.trim())
        .collect::<Vec<_>>()
        .join("\n");
    let inner = block
        .strip_prefix("/*")
        .expect("comment opener")
        .strip_suffix("*/")
        .expect("comment closer");
    let text = inner
        .lines()
        .map(|line| line.trim().trim_start_matches('*').trim())
        .collect::<Vec<_>>()
        .join(" ");
    normalize_whitespace(&text)
}

/// Header defines that share the `MORNLEA_CLIENT_STATUS_` prefix but are
/// family vocabulary rather than status words: the status-family contract
/// version and the status-family header wire size. A new such define must
/// be listed here consciously, or the status parity check fails.
const NON_STATUS_PREFIX_DEFINES: [&str; 2] = [
    "MORNLEA_CLIENT_STATUS_VERSION",
    "MORNLEA_CLIENT_STATUS_HEADER_BYTES",
];

/// Parse every status-word define of the header into its value and
/// one-line comment text. Only the pinned status names, the count
/// sentinel, and the known non-status prefix defines are accepted, so a
/// newly added status word fails until this module learns its text; the
/// sentinel is a count, never a word a producer returns, so it carries no
/// diagnostic text.
fn header_status_defines() -> BTreeMap<String, (u32, String)> {
    let lines: Vec<&str> = HEADER_TEXT.lines().collect();
    let mut statuses = BTreeMap::new();
    for (index, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        let Some(rest) = trimmed.strip_prefix("#define MORNLEA_CLIENT_STATUS_") else {
            continue;
        };
        let mut fields = rest.split_whitespace();
        let suffix = fields.next().expect("status define name");
        let name = format!("MORNLEA_CLIENT_STATUS_{suffix}");
        if suffix == "COUNT" || NON_STATUS_PREFIX_DEFINES.contains(&name.as_str()) {
            continue;
        }
        let value = fields.next().expect("status define value");
        let value = value.strip_suffix('u').unwrap_or(value);
        assert!(
            value.len() == 1 || !value.starts_with('0'),
            "ambiguous literal {value}: decimal defines must not carry a leading zero"
        );
        let value: u32 = value.parse().expect("decimal status define value");
        let text = header_comment_text(&lines, index);
        assert!(
            statuses.insert(name.clone(), (value, text)).is_none(),
            "status {name} defined twice"
        );
    }
    assert_eq!(
        statuses.len(),
        STATUS_COUNT as usize,
        "the header must define exactly the pinned status words plus the count sentinel"
    );
    statuses
}

/// Blank out line comments, block comments, and string-literal bodies so
/// a line-by-line token scan sees only code. The scanner fails closed on
/// raw strings and multi-character escapes it cannot model.
fn strip_comments_and_string_bodies(source: &str) -> String {
    let characters: Vec<char> = source.chars().collect();
    let mut output = String::with_capacity(source.len());
    let mut index = 0;
    let mut in_string = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    while index < characters.len() {
        let character = characters[index];
        index += 1;
        if in_line_comment {
            if character == '\n' {
                in_line_comment = false;
                output.push('\n');
            } else {
                output.push(' ');
            }
        } else if in_block_comment {
            if character == '*' && characters.get(index) == Some(&'/') {
                index += 1;
                in_block_comment = false;
                output.push_str("  ");
            } else if character == '\n' {
                output.push('\n');
            } else {
                output.push(' ');
            }
        } else if in_string {
            output.push(' ');
            if character == '\\' {
                // Keep an escape and its escaped character out of the
                // scan; neither can close the literal.
                if index < characters.len() {
                    index += 1;
                    output.push(' ');
                }
            } else if character == '"' {
                in_string = false;
            }
        } else if character == 'r' {
            // Every raw-string opener (`r"`, `r#"`, `r##"`, and the
            // `br"`/`cr"` prefixed forms, whose prefix the loop already
            // consumed as code) defeats this scanner: a raw body may
            // contain backslashes the escape rule would swallow and the
            // hashes defeat the closer match, either way hiding live
            // tokens. Fail closed on each opener instead.
            let mut probe = index;
            while characters.get(probe) == Some(&'#') {
                probe += 1;
            }
            assert!(
                characters.get(probe) != Some(&'"'),
                "raw string literals need scanner support"
            );
            output.push(character);
        } else {
            match character {
                '/' => {
                    if characters.get(index) == Some(&'/') {
                        index += 1;
                        in_line_comment = true;
                        output.push_str("  ");
                    } else if characters.get(index) == Some(&'*') {
                        index += 1;
                        in_block_comment = true;
                        output.push_str("  ");
                    } else {
                        output.push(character);
                    }
                }
                '"' => {
                    in_string = true;
                    output.push(' ');
                }
                '\'' => {
                    let escaped = characters.get(index) == Some(&'\\');
                    let end = index + 1 + usize::from(escaped);
                    if characters.get(end) == Some(&'\'') {
                        output.extend(std::iter::repeat_n(' ', end - index + 2));
                        index = end + 1;
                    } else {
                        assert!(!escaped, "unsupported escape in character literal");
                        // Lifetime apostrophe.
                        output.push(character);
                    }
                }
                _ => output.push(character),
            }
        }
    }
    output
}

/// (header define name, status word, one-line text) for every defined
/// status, pinned so the text table cannot drift from the header.
const STATUS_TEXT_PINS: [(&str, u32, &str); 10] = [
    (
        "MORNLEA_CLIENT_STATUS_OK",
        STATUS_OK,
        "The call succeeded and every committed output byte is valid.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INVALID_ARGUMENT",
        STATUS_INVALID_ARGUMENT,
        "Null, misaligned, overlapping, or oversized pointer and length arguments.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_ABI_MISMATCH",
        STATUS_ABI_MISMATCH,
        "Caller ABI major, magic, or record identity does not match the producer.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INPUT_REJECTED",
        STATUS_INPUT_REJECTED,
        "Readable buffer whose content violates the family domain; the whole batch is \
            rejected and no producer state is consumed.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INSUFFICIENT_CAPACITY",
        STATUS_INSUFFICIENT_CAPACITY,
        "Two-phase capacity signal: output buffer too small; the required byte count is \
            reported and nothing is written.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INVALID_HANDLE",
        STATUS_INVALID_HANDLE,
        "Unknown or wrong-type handle.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INVALID_STATE",
        STATUS_INVALID_STATE,
        "Correct handle in the wrong lifecycle phase or epoch.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_DISCONNECTED",
        STATUS_DISCONNECTED,
        "The session already reached its terminal disconnect.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_INTERNAL",
        STATUS_INTERNAL,
        "Producer-internal failure without a narrower stable classification.",
    ),
    (
        "MORNLEA_CLIENT_STATUS_PANIC",
        STATUS_PANIC,
        "A recovered panic converted at the ABI boundary; no output is written.",
    ),
];

/// The exact extern declaration of every export, normalized; each entry
/// mirrors the `//export` wrapper of the same name in `exports.go` (the
/// producer file holds the signature truth; its line numbers appear in
/// the module's per-export documentation). Any argument type, argument
/// order, or return-type drift fails this pin.
const PINNED_DECLARATIONS: [&str; 13] = [
    "fn mornlea_client_core_create(abi_major: u32, abi_minor: u32, requested_families: \
         *const u64, family_count: u32, out_handle: *mut ClientHandle) -> Status",
    "fn mornlea_client_core_destroy(handle: ClientHandle) -> Status",
    "fn mornlea_client_core_connect_begin(handle: ClientHandle, address: *const u8, \
         address_len: u32) -> Status",
    "fn mornlea_client_core_connect_poll(handle: ClientHandle, out_phase: *mut u32) -> Status",
    "fn mornlea_client_core_disconnect(handle: ClientHandle) -> Status",
    "fn mornlea_client_core_submit_input(handle: ClientHandle, buffer: *const u8, length: \
         u32) -> Status",
    "fn mornlea_client_core_step(handle: ClientHandle, request: *const u8, length: u32) \
         -> Status",
    "fn mornlea_client_core_world_pull(handle: ClientHandle, out: *mut u8, capacity: u32, \
         required_out: *mut u32) -> Status",
    "fn mornlea_client_core_frame_pull(handle: ClientHandle, out: *mut u8, capacity: u32, \
         required_out: *mut u32) -> Status",
    "fn mornlea_client_core_environment_pull(handle: ClientHandle, out: *mut u8, capacity: \
         u32, required_out: *mut u32) -> Status",
    "fn mornlea_client_core_status_pull(handle: ClientHandle, out: *mut u8, capacity: u32, \
         required_out: *mut u32) -> Status",
    "fn mornlea_client_core_status_identity(handle: ClientHandle, out: *mut u8, capacity: \
         u32, required_out: *mut u32) -> Status",
    "fn mornlea_client_core_abi_version() -> u64",
];

/// The exact extern declarations of the dynamic-loader entry points the
/// production table resolves the producer library with, normalized; they
/// live in the same extern block as the export mirror.
const PINNED_LOADER_DECLARATIONS: [&str; 3] = [
    "fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void",
    "fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void",
    "fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int",
];

/// The producer vtable field for each export symbol, in
/// [`EXPORT_SYMBOLS`] order; the signature pin derives each field's
/// expected type from the matching pinned declaration.
const VTABLE_FIELD_SYMBOLS: [(&str, &str); 13] = [
    ("create", "mornlea_client_core_create"),
    ("destroy", "mornlea_client_core_destroy"),
    ("connect_begin", "mornlea_client_core_connect_begin"),
    ("connect_poll", "mornlea_client_core_connect_poll"),
    ("disconnect", "mornlea_client_core_disconnect"),
    ("submit_input", "mornlea_client_core_submit_input"),
    ("step", "mornlea_client_core_step"),
    ("world_pull", "mornlea_client_core_world_pull"),
    ("frame_pull", "mornlea_client_core_frame_pull"),
    ("environment_pull", "mornlea_client_core_environment_pull"),
    ("status_pull", "mornlea_client_core_status_pull"),
    ("status_identity", "mornlea_client_core_status_identity"),
    ("abi_version", "mornlea_client_core_abi_version"),
];

#[test]
fn client_core_export_symbols_match_the_go_producer() {
    let exported = exported_symbols();
    // Both directions and in order: a renamed, added, dropped, or
    // reordered producer export fails until this mirror is consciously
    // re-pinned with the same review as the header change.
    assert_eq!(EXPORT_SYMBOLS.len(), 13);
    assert_eq!(exported, EXPORT_SYMBOLS.to_vec());
}

#[test]
fn client_core_extern_block_pins_every_declaration() {
    let declarations = extern_declarations();
    assert_eq!(
        declarations.len(),
        PINNED_DECLARATIONS.len() + PINNED_LOADER_DECLARATIONS.len(),
        "the extern block holds the export mirror plus the loader entry points"
    );
    for (index, (declaration, pinned)) in declarations.iter().zip(PINNED_DECLARATIONS).enumerate() {
        assert_eq!(
            declaration,
            &normalize_whitespace(pinned),
            "extern declaration {index}"
        );
    }
    // The export names equal the pinned symbol list, which the symbol
    // parity test separately proves equal to the producer's exports.
    let names: Vec<&str> = declarations[..PINNED_DECLARATIONS.len()]
        .iter()
        .map(|item| declaration_name(item))
        .collect();
    assert_eq!(names, EXPORT_SYMBOLS.to_vec());
    for (declaration, pinned) in declarations[PINNED_DECLARATIONS.len()..]
        .iter()
        .zip(PINNED_LOADER_DECLARATIONS)
    {
        assert_eq!(declaration, &normalize_whitespace(pinned));
    }
}

/// The vtable the production table resolves at runtime must carry exactly
/// the declared signatures, because the extern block itself is never
/// linked (the producer is opened beside the extension at runtime). The
/// expected type text is derived from the pinned declarations, so a
/// signature change on either side fails this pin.
#[test]
fn client_core_vtable_pins_every_resolved_signature() {
    let body = vtable_struct_body();
    let names = VTABLE_FIELD_SYMBOLS.map(|(field, _)| field);
    for (index, field) in names.iter().enumerate() {
        let opener = format!("{field}:");
        let start = body
            .find(&opener)
            .unwrap_or_else(|| panic!("vtable field {field} is missing"))
            + opener.len();
        let end = names
            .get(index + 1)
            .and_then(|next| body.find(&format!("{next}:")))
            .unwrap_or(body.len());
        let declared = normalize_whitespace(&body[start..end]);
        let declared = declared.trim_end_matches(',');
        let expected = vtable_type_for_signature(PINNED_DECLARATIONS[index]);
        assert_eq!(declared, expected, "vtable field {field}");
    }
    // The field-to-symbol mapping itself projects onto the pinned export
    // order, so the loader resolves every field from the pinned list.
    let symbols: Vec<&str> = VTABLE_FIELD_SYMBOLS
        .iter()
        .map(|(_, symbol)| *symbol)
        .collect();
    assert_eq!(symbols, EXPORT_SYMBOLS.to_vec());
}

/// The source text of the producer vtable struct, whose fields the
/// signature pin reads in declaration order.
fn vtable_struct_body() -> String {
    let lines: Vec<&str> = PRODUCER_SOURCE.lines().collect();
    let opener = lines
        .iter()
        .position(|line| line.trim() == "pub(crate) struct ProducerVTable {")
        .expect("vtable struct opener");
    let closer = lines[opener + 1..]
        .iter()
        .position(|line| line.trim() == "}")
        .expect("vtable struct closer");
    lines[opener + 1..opener + 1 + closer]
        .join("\n")
        .replace("pub(super) ", "")
}

/// Derive the vtable field type for one pinned declaration: the same
/// signature with argument names dropped and the `unsafe extern "C"`
/// calling convention prefixed.
fn vtable_type_for_signature(declaration: &str) -> String {
    let signature = declaration
        .strip_prefix("fn ")
        .expect("declaration starts with fn");
    let arguments_open = signature.find('(').expect("argument list");
    let arguments_close = signature.rfind(')').expect("argument list closer");
    let argument_types: Vec<&str> = signature[arguments_open + 1..arguments_close]
        .split(", ")
        .filter(|argument| !argument.is_empty())
        .map(|argument| argument.split_once(": ").expect("typed argument").1)
        .collect();
    let return_type = signature[arguments_close + 1..]
        .trim()
        .trim_start_matches("-> ")
        .trim();
    format!(
        "unsafe extern \"C\" fn({}) -> {}",
        argument_types.join(", "),
        return_type
    )
}

#[test]
fn client_core_status_text_pins_every_defined_status() {
    for (name, word, text) in STATUS_TEXT_PINS {
        assert_eq!(status_text(word), Some(text), "status {name}");
    }
    // Contiguity: every word below the count sentinel decodes, the
    // sentinel and every word beyond it fail closed with no text.
    for word in 0..STATUS_COUNT {
        assert!(
            status_text(word).is_some(),
            "defined status word {word} has no text"
        );
        assert!(Status::from_word(word).is_some(), "word {word}");
    }
    for word in [STATUS_COUNT, STATUS_COUNT + 1, u32::MAX] {
        assert_eq!(status_text(word), None, "undefined status word {word}");
        assert!(Status::from_word(word).is_none(), "word {word}");
    }
    let mut words: Vec<u32> = STATUS_TEXT_PINS.iter().map(|pin| pin.1).collect();
    words.sort();
    words.dedup();
    assert_eq!(words.len(), STATUS_TEXT_PINS.len());
}

#[test]
fn client_core_status_text_matches_the_header_documentation() {
    let defines = header_status_defines();
    let pinned: BTreeMap<&str, (u32, &str)> = STATUS_TEXT_PINS
        .iter()
        .map(|(name, word, text)| (*name, (*word, *text)))
        .collect();
    // Both directions: a status the header gains without this table
    // fails, and a table entry the header lost fails, so the mapping
    // cannot drift on either side.
    for (name, (word, text)) in &defines {
        let Some((pinned_word, pinned_text)) = pinned.get(name.as_str()) else {
            panic!("header status {name} has no pinned text");
        };
        assert_eq!(word, pinned_word, "status {name} value");
        assert_eq!(
            status_text(*word),
            Some(normalize_whitespace(pinned_text).as_str()),
            "status {name} text"
        );
        assert_eq!(
            &normalize_whitespace(text),
            &normalize_whitespace(pinned_text)
        );
    }
    for name in pinned.keys() {
        assert!(
            defines.contains_key(*name),
            "pinned status {name} is not in the header"
        );
    }
}

#[test]
fn client_core_type_widths_and_abi_layouts_stay_pinned() {
    assert_eq!((size_of::<Status>(), align_of::<Status>()), (4, 4));
    assert_eq!(
        (size_of::<ClientHandle>(), align_of::<ClientHandle>()),
        (8, 8)
    );
    // The byte-buffer exports operate on the wire layouts mirrored in
    // `abi`; reusing those structs (no new mirrors) keeps the extern
    // disciplines and the layout pins on one definition.
    assert_eq!(size_of::<abi::StepRequest>(), STEP_REQUEST_BYTES);
    assert_eq!(size_of::<abi::IdentityHeader>(), IDENTITY_HEADER_BYTES);
    assert_eq!(align_of::<abi::StepRequest>(), abi::ABI_ALIGNMENT);
    assert_eq!(align_of::<abi::IdentityHeader>() * 2, abi::ABI_ALIGNMENT);
}

#[test]
fn client_core_status_and_handle_round_trip_their_words() {
    for (_, word, _) in STATUS_TEXT_PINS {
        let status = Status::from_word(word).expect("defined status word");
        assert_eq!(status.as_word(), word);
        assert_eq!(status.is_ok(), word == STATUS_OK);
    }
    assert!(Status::from_word(STATUS_COUNT).is_none());
    let handle = ClientHandle::from_word(u64::MAX);
    assert_eq!(handle.as_word(), u64::MAX);
    assert_eq!(ClientHandle::from_word(0).as_word(), 0);
}

/// Collect every `.rs` file under `directory`, recursing into
/// subdirectories and failing closed on any read error so the unsafe
/// confinement scan cannot silently skip a tree it could not open.
fn rust_sources_under(directory: &Path, sink: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read the source directory") {
        let path = entry.expect("source directory entry").path();
        if path.is_dir() {
            rust_sources_under(&path, sink);
            continue;
        }
        if path.extension().is_some_and(|extension| extension == "rs") {
            sink.push(path);
        }
    }
}

/// All client-core FFI unsafe code lives in the three pinned FFI source
/// files. The test-only producer probes in this file have their own exact
/// line pins, and the crate root's `unsafe impl ExtensionLibrary` is the
/// single Godot exception; any other `unsafe` token anywhere under `src/`
/// fails this scan, including files added later in nested subdirectories,
/// because the whole tree is enumerated at test time. Doc comments and
/// string bodies of the other files are stripped first so prose cannot hide
/// or fake an occurrence.
#[test]
fn client_core_unsafe_is_confined_to_the_ffi_module() {
    let source_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    rust_sources_under(&source_dir, &mut sources);
    sources.sort();
    assert!(
        sources.iter().any(|path| path
            .file_name()
            .is_some_and(|name| name == "client_core.rs")),
        "the FFI module source is missing from the scan"
    );
    for path in &sources {
        let relative = path
            .strip_prefix(&source_dir)
            .expect("source stays below the crate source directory");
        if [
            Path::new("client_core.rs"),
            Path::new("client_core/core_calls.rs"),
            Path::new("client_core/producer.rs"),
        ]
        .contains(&relative)
        {
            // These exact files are the FFI boundary's pinned source modules.
            continue;
        }
        let source = fs::read_to_string(path).expect("read the source file");
        let stripped = strip_comments_and_string_bodies(&source);
        for (index, line) in stripped.lines().enumerate() {
            if !line
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|token| token == "unsafe")
            {
                continue;
            }
            let test_probe = relative == Path::new("client_core/tests.rs")
                && (line.trim().starts_with("unsafe extern") && line.contains("fn probe_")
                    || line.trim() == "unsafe { *required = PROBE_REQUIRED };");
            let allowed = test_probe
                || relative == Path::new("lib.rs")
                    && line.trim() == "unsafe impl ExtensionLibrary for MornleaGodotExtension {";
            assert!(
                allowed,
                "unsafe code outside the client_core FFI module: {} line {}: {}",
                relative.display(),
                index + 1,
                line.trim()
            );
        }
    }
}

/// Raw `out` pointer and `capacity` of the most recent pull-shaped probe
/// call, raw input pointer and length of the most recent input-shaped
/// probe call (connect begin / submit input), and raw request pointer and
/// count of the most recent create probe — all recorded by the scripted
/// vtable below so the pointer discipline of the production call paths
/// can be pinned without loading the producer library.
static PROBE_OUT: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_CAPACITY: AtomicU32 = AtomicU32::new(u32::MAX);
static PROBE_INPUT_PTR: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_INPUT_LEN: AtomicU32 = AtomicU32::new(u32::MAX);
static PROBE_CREATE_PTR: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_CREATE_COUNT: AtomicU32 = AtomicU32::new(u32::MAX);

/// The fixed requirement the pull probe reports, so the mapped outcome is
/// deterministic.
const PROBE_REQUIRED: u32 = 80;

/// One pull-shaped probe with the resolved vtable signature: records the
/// raw `out` and `capacity` it was called with and answers the two-phase
/// capacity signal.
unsafe extern "C" fn probe_pull(
    _handle: ClientHandle,
    out: *mut u8,
    capacity: u32,
    required: *mut u32,
) -> Status {
    PROBE_OUT.store(out.addr(), Ordering::SeqCst);
    PROBE_CAPACITY.store(capacity, Ordering::SeqCst);
    // Safety: the production pull path always passes a live `required`
    // out-parameter (`&mut required` in `pull_via`).
    unsafe { *required = PROBE_REQUIRED };
    Status::from_word(abi::STATUS_INSUFFICIENT_CAPACITY).expect("defined status word")
}

/// The internal status word, for the vtable stubs this test never drives.
fn internal_status() -> Status {
    Status::from_word(abi::STATUS_INTERNAL).expect("defined status word")
}

unsafe extern "C" fn probe_abi_version() -> u64 {
    (u64::from(abi::ABI_MAJOR) << 32) | u64::from(abi::ABI_MINOR)
}

/// One create-shaped probe: records the raw family-request pointer and
/// count it was called with. The pin only drives the empty-request path,
/// so the outcome is the internal status word.
unsafe extern "C" fn probe_create(
    _abi_major: u32,
    _abi_minor: u32,
    requested_families: *const u64,
    family_count: u32,
    _out_handle: *mut ClientHandle,
) -> Status {
    PROBE_CREATE_PTR.store(requested_families.addr(), Ordering::SeqCst);
    PROBE_CREATE_COUNT.store(family_count, Ordering::SeqCst);
    internal_status()
}

unsafe extern "C" fn probe_unused_handle(_handle: ClientHandle) -> Status {
    internal_status()
}

/// One input-shaped probe (the connect-begin and submit-input signature):
/// records the raw input pointer and length it was called with.
unsafe extern "C" fn probe_input(_handle: ClientHandle, buffer: *const u8, length: u32) -> Status {
    PROBE_INPUT_PTR.store(buffer.addr(), Ordering::SeqCst);
    PROBE_INPUT_LEN.store(length, Ordering::SeqCst);
    internal_status()
}

unsafe extern "C" fn probe_unused_phase(_handle: ClientHandle, _out_phase: *mut u32) -> Status {
    internal_status()
}

/// The step stub: the step record is a fixed-size slice, so it has no
/// empty-input case to pin.
unsafe extern "C" fn probe_unused_step(
    _handle: ClientHandle,
    _request: *const u8,
    _length: u32,
) -> Status {
    internal_status()
}

/// A resolved-signature vtable whose pull and input slots probe; the
/// remaining slots are unreachable stubs because the pinned paths only
/// pull and submit.
fn probe_vtable() -> ProducerVTable {
    ProducerVTable {
        environment_pull: probe_pull,
        create: probe_create,
        destroy: probe_unused_handle,
        connect_begin: probe_input,
        connect_poll: probe_unused_phase,
        disconnect: probe_unused_handle,
        submit_input: probe_input,
        step: probe_unused_step,
        world_pull: probe_pull,
        frame_pull: probe_pull,
        status_pull: probe_pull,
        status_identity: probe_pull,
        abi_version: probe_abi_version,
    }
}

/// The zero-capacity pull query must pass a null `out` pointer, never a
/// non-null placeholder such as `NonNull::<u8>::dangling()` (address 1).
/// All four pull families share `pull_via`, so each is driven through the
/// probe. The producer's cgo boundary stores `out` in Go pointer-typed
/// stack variables while the call runs, and the Go runtime's stack scan
/// aborts the whole process during garbage collection when a pointer-typed
/// slot holds any address below the runtime's minimum legal pointer (4096)
/// — even a buffer the call never dereferences. Null is the one
/// placeholder the boundary always tolerates, and every pull export
/// accepts it at capacity zero. The positive-capacity half pins that a
/// real buffer address is still passed when content can be written.
#[test]
fn producer_pulls_pass_null_out_for_zero_capacity_and_buffer_for_positive() {
    let core = ProducerCore {
        vtable: probe_vtable(),
    };
    let handle = ClientHandle::from_word(8);
    type PullFn = fn(&ProducerCore, ClientHandle, &mut [u8]) -> PullOutcome;
    let pulls: [PullFn; 4] = [
        |core, handle, buffer| core.world_pull(handle, buffer),
        |core, handle, buffer| core.frame_pull(handle, buffer),
        |core, handle, buffer| core.status_pull(handle, buffer),
        |core, handle, buffer| core.identity_pull(handle, buffer),
    ];
    let mut empty: [u8; 0] = [];
    for pull in pulls {
        let outcome = pull(&core, handle, &mut empty);
        assert_eq!(PROBE_OUT.load(Ordering::SeqCst), 0);
        assert_eq!(PROBE_CAPACITY.load(Ordering::SeqCst), 0);
        assert_eq!(
            outcome,
            PullOutcome::Capacity {
                required: PROBE_REQUIRED
            }
        );
    }

    let mut buffer = [0u8; 80];
    let buffer_address = buffer.as_mut_ptr().addr();
    for pull in pulls {
        let outcome = pull(&core, handle, &mut buffer);
        assert_eq!(PROBE_OUT.load(Ordering::SeqCst), buffer_address);
        assert_eq!(PROBE_CAPACITY.load(Ordering::SeqCst), 80);
        assert_eq!(
            outcome,
            PullOutcome::Capacity {
                required: PROBE_REQUIRED
            }
        );
    }
}

/// The input paths share the pull path's Go stack-scan constraint: an
/// empty connect address, input batch, or family-request slice owns no
/// allocation, so its pointer accessor yields a dangling aligned address
/// (8), which the producer's Go runtime rejects in pointer-typed stack
/// slots below its minimum legal pointer (4096) — aborting the process
/// during garbage collection even though the producer rejects a zero
/// length before reading any pointer. Each empty input must therefore
/// pass null; a non-empty batch still passes a real aligned pointer.
#[test]
fn producer_inputs_pass_null_for_empty_slices() {
    let core = ProducerCore {
        vtable: probe_vtable(),
    };
    let handle = ClientHandle::from_word(8);

    core.connect_begin(handle, &[]);
    assert_eq!(PROBE_INPUT_PTR.load(Ordering::SeqCst), 0);
    assert_eq!(PROBE_INPUT_LEN.load(Ordering::SeqCst), 0);

    core.submit_input(handle, &[]);
    assert_eq!(PROBE_INPUT_PTR.load(Ordering::SeqCst), 0);
    assert_eq!(PROBE_INPUT_LEN.load(Ordering::SeqCst), 0);

    let outcome = core.create_session(abi::ABI_MAJOR, abi::ABI_MINOR, &[]);
    assert_eq!(PROBE_CREATE_PTR.load(Ordering::SeqCst), 0);
    assert_eq!(PROBE_CREATE_COUNT.load(Ordering::SeqCst), 0);
    assert_eq!(outcome, Err(abi::STATUS_INTERNAL));

    let batch = [1u8, 2, 3, 4, 5, 6, 7, 8];
    core.submit_input(handle, &batch);
    let pointer = PROBE_INPUT_PTR.load(Ordering::SeqCst);
    assert_ne!(pointer, 0);
    assert_eq!(pointer % size_of::<u64>(), 0);
    assert_eq!(PROBE_INPUT_LEN.load(Ordering::SeqCst), 8);
}
