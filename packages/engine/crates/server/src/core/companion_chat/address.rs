use super::*;

/// One staged chat text's addressing outcome before the queue-full branch.
#[derive(Debug)]
pub(crate) enum Addressed {
    Invalid,
    Unknown {
        name: CompanionName,
    },
    Matched {
        id: CompanionId,
        name: CompanionName,
        command: CommandText,
    },
}

/// Parses one staged chat text against the configured companion names.
///
/// The shape is `@<name><separator><command>`: the name runs to the first
/// whitespace separator and the remainder is Go-trimmed before the checked
/// `CommandText` validation. Every malformed shape rejects as invalid
/// format; a well-formed name matching no configured companion rejects as
/// unknown.
pub(crate) fn parse_chat_address(text: &str, names: &BTreeMap<String, CompanionId>) -> Addressed {
    let Some(rest) = text.strip_prefix('@') else {
        return Addressed::Invalid;
    };
    let Some(separator) = rest.find(char::is_whitespace) else {
        return Addressed::Invalid;
    };
    let (name, remainder) = rest.split_at(separator);
    // Go TrimSpace on the command: both leading and trailing whitespace.
    let trimmed = remainder.trim_matches(char::is_whitespace);
    if trimmed.is_empty() {
        return Addressed::Invalid;
    }
    let Ok(name) = CompanionName::try_from_canonical(name.to_owned()) else {
        return Addressed::Invalid;
    };
    let Ok(command) = CommandText::try_from_canonical(trimmed.to_owned()) else {
        return Addressed::Invalid;
    };
    match names.get(name.as_str()) {
        Some(&id) => Addressed::Matched { id, name, command },
        None => Addressed::Unknown { name },
    }
}
