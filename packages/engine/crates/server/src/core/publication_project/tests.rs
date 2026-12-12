use super::*;
use crate::core::companion_chat::{Addressed, parse_chat_address};

/// The derivation pins its exact form: the `companion-` prefix plus the
/// lowercase hex of the first eight identity bytes, canonical and far
/// inside the thirty-two scalar cap, and stable across calls.
#[test]
fn companion_name_derivation_is_canonical_and_bounded() {
    let mut bytes = [0u8; 16];
    bytes[0] = 0x0a;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = CompanionId::try_from_bytes(bytes).unwrap();
    let name = companion_display_name(id).unwrap();
    assert_eq!(name.as_str(), "companion-0a00000000004000");
    assert_eq!(name.as_str().len(), 26);
    assert!(name.as_str().chars().count() < 32);
    assert_eq!(companion_display_name(id).unwrap(), name);
}

/// The chat parser accepts the exact addressing shape and rejects every
/// malformed or unknown form.
#[test]
fn chat_addressing_parses_the_frozen_shape() {
    let mut names = BTreeMap::new();
    let mut bytes = [0u8; 16];
    bytes[0] = 1;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    let id = CompanionId::try_from_bytes(bytes).unwrap();
    let name = companion_display_name(id).unwrap();
    names.insert(name.as_str().to_owned(), id);
    let matched = parse_chat_address(&format!("@{} mine stone", name.as_str()), &names);
    match matched {
        Addressed::Matched {
            id: found, command, ..
        } => {
            assert_eq!(found, id);
            assert_eq!(command.as_str(), "mine stone");
        }
        other => panic!("unexpected parse: {other:?}"),
    }
    assert!(matches!(
        parse_chat_address("hello", &names),
        Addressed::Invalid
    ));
    assert!(matches!(
        parse_chat_address("@nobodyhere", &names),
        Addressed::Invalid
    ));
    assert!(matches!(
        parse_chat_address(&format!("@{} ", name.as_str()), &names),
        Addressed::Invalid
    ));
    match parse_chat_address("@nobody dig", &names) {
        Addressed::Unknown { name } => assert_eq!(name.as_str(), "nobody"),
        other => panic!("unexpected parse: {other:?}"),
    }
}
