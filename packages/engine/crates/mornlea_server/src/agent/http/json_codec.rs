use super::*;

// ---------------------------------------------------------------------------
// Strict JSON value
// ---------------------------------------------------------------------------

/// Parsed JSON value restricted to the shapes the HTTP v1 contract uses: no
/// floating-point numbers and no duplicate object keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    U64(u64),
    I64(i64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Strict parse: valid UTF-8, no duplicate keys, no unpaired surrogates,
    /// no trailing content after the single top-level value.
    pub fn parse(bytes: &[u8]) -> Result<Json, ServerError> {
        let invalid = || invalid_json();
        let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
        let mut parser = Parser {
            input: text,
            pos: 0,
            depth: 0,
        };
        let value = parser.parse_value()?;
        parser.skip_whitespace();
        if parser.pos != text.len() {
            return Err(invalid());
        }
        Ok(value)
    }

    /// Serializes the value back to JSON bytes.
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_into(&mut out);
        out
    }

    fn write_into(&self, out: &mut Vec<u8>) {
        match self {
            Json::Null => out.extend_from_slice(b"null"),
            Json::Bool(true) => out.extend_from_slice(b"true"),
            Json::Bool(false) => out.extend_from_slice(b"false"),
            Json::U64(value) => out.extend_from_slice(value.to_string().as_bytes()),
            Json::I64(value) => out.extend_from_slice(value.to_string().as_bytes()),
            Json::Str(text) => write_json_string(text, out),
            Json::Array(items) => {
                out.push(b'[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    item.write_into(out);
                }
                out.push(b']');
            }
            Json::Object(entries) => {
                out.push(b'{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    write_json_string(key, out);
                    out.push(b':');
                    value.write_into(out);
                }
                out.push(b'}');
            }
        }
    }

    /// Order-insensitive structural equality for objects, so a canonical
    /// re-encode can be compared against a golden value.
    pub fn equivalent(&self, other: &Json) -> bool {
        match (self, other) {
            (Json::Object(left), Json::Object(right)) => {
                left.len() == right.len()
                    && left.iter().all(|(key, value)| {
                        right.iter().any(|(other_key, other_value)| {
                            key == other_key && value.equivalent(other_value)
                        })
                    })
            }
            (Json::Array(left), Json::Array(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right.iter())
                        .all(|(one, other)| one.equivalent(other))
            }
            _ => self == other,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Clones the object with one key's value replaced, preserving order.
    pub fn set(&self, key: &str, value: Json) -> Json {
        match self {
            Json::Object(entries) => Json::Object(
                entries
                    .iter()
                    .map(|(name, existing)| {
                        if name == key {
                            (name.clone(), value.clone())
                        } else {
                            (name.clone(), existing.clone())
                        }
                    })
                    .collect(),
            ),
            _ => self.clone(),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Json::Str(text) => text,
            _ => "",
        }
    }

    pub fn as_array(&self) -> &[Json] {
        match self {
            Json::Array(items) => items,
            _ => &[],
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Json::U64(value) => Some(*value),
            _ => None,
        }
    }

    pub(super) fn extend_object(&mut self, entries: &[(&str, Json)]) {
        if let Json::Object(existing) = self {
            existing.extend(
                entries
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone())),
            );
        }
    }
}

fn write_json_string(text: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for character in text.chars() {
        match character {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\u{0008}' => out.extend_from_slice(b"\\b"),
            '\u{000c}' => out.extend_from_slice(b"\\f"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            character if (character as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", character as u32).as_bytes());
            }
            character => {
                let mut buffer = [0u8; 4];
                out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }
    out.push(b'"');
}

fn invalid_json() -> ServerError {
    ServerError::InvalidInput {
        field: "agent_json",
    }
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
    depth: usize,
}

/// Bounds recursive descent so a hostile body cannot exhaust the stack.
const MAX_JSON_DEPTH: usize = 128;

impl<'a> Parser<'a> {
    fn invalid(&self) -> ServerError {
        invalid_json()
    }

    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.input.as_bytes().get(self.pos) {
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<Json, ServerError> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => Ok(Json::Str(self.parse_string()?)),
            Some(b't') => self.parse_literal("true", Json::Bool(true)),
            Some(b'f') => self.parse_literal("false", Json::Bool(false)),
            Some(b'n') => self.parse_literal("null", Json::Null),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.parse_number(),
            _ => Err(self.invalid()),
        }
    }

    fn parse_literal(&mut self, literal: &str, value: Json) -> Result<Json, ServerError> {
        if self.input[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(value)
        } else {
            Err(self.invalid())
        }
    }

    fn parse_object(&mut self) -> Result<Json, ServerError> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(self.invalid());
        }
        self.pos += 1;
        let mut entries: Vec<(String, Json)> = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.invalid());
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.invalid());
            }
            self.pos += 1;
            let value = self.parse_value()?;
            if entries.iter().any(|(name, _)| *name == key) {
                return Err(self.invalid());
            }
            entries.push((key, value));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Object(entries));
                }
                _ => return Err(self.invalid()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, ServerError> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err(self.invalid());
        }
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.invalid()),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, ServerError> {
        self.pos += 1;
        let mut text = String::new();
        loop {
            let byte = self.peek().ok_or_else(|| self.invalid())?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(text);
                }
                b'\\' => {
                    self.pos += 1;
                    let escape = self.peek().ok_or_else(|| self.invalid())?;
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{0008}'),
                        b'f' => text.push('\u{000c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let high = self.parse_hex4()?;
                            let character = if (0xd800..0xdc00).contains(&high) {
                                // A high surrogate must pair with a low one.
                                if self.peek() != Some(b'\\')
                                    || self.input.as_bytes().get(self.pos + 1) != Some(&b'u')
                                {
                                    return Err(self.invalid());
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xdc00..0xe000).contains(&low) {
                                    return Err(self.invalid());
                                }
                                let combined = 0x1_0000 + ((high - 0xd800) << 10) + (low - 0xdc00);
                                char::from_u32(combined).ok_or_else(|| self.invalid())?
                            } else if (0xdc00..0xe000).contains(&high) {
                                return Err(self.invalid());
                            } else {
                                char::from_u32(high).ok_or_else(|| self.invalid())?
                            };
                            text.push(character);
                        }
                        _ => return Err(self.invalid()),
                    }
                }
                byte if byte < 0x20 => return Err(self.invalid()),
                _ => {
                    let character = self.input[self.pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| self.invalid())?;
                    text.push(character);
                    self.pos += character.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, ServerError> {
        let slice = self
            .input
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.invalid())?;
        let value = u32::from_str_radix(slice, 16).map_err(|_| self.invalid())?;
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Json, ServerError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(byte) if byte.is_ascii_digit()) {
            self.pos += 1;
        }
        let digit_count = self.pos - digits_start;
        if digit_count == 0 {
            return Err(self.invalid());
        }
        if digit_count > 1 && self.input.as_bytes()[digits_start] == b'0' {
            return Err(self.invalid());
        }
        // The HTTP v1 contract has no floating-point fields, so a fractional
        // or exponent form is refused instead of rounded.
        if matches!(self.peek(), Some(b'.') | Some(b'e') | Some(b'E')) {
            return Err(self.invalid());
        }
        let digits = &self.input[digits_start..self.pos];
        if self.input.as_bytes()[start] == b'-' {
            let magnitude: u64 = digits.parse().map_err(|_| self.invalid())?;
            if magnitude > i64::MAX as u64 {
                return Err(self.invalid());
            }
            Ok(Json::I64(-(magnitude as i64)))
        } else {
            let value: u64 = digits.parse().map_err(|_| self.invalid())?;
            Ok(Json::U64(value))
        }
    }
}
