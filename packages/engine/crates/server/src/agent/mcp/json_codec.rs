use super::*;

// ---------------------------------------------------------------------------
// Minimal JSON value model with strict parsing and canonical output.
// ---------------------------------------------------------------------------

/// Strict JSON value: duplicate object keys, trailing data, and non-finite
/// numbers are refused at parse time. Numbers keep their literal text so a
/// canonical re-encode preserves the sender's spelling exactly like the Go
/// `json.Number` round trip.
#[derive(Clone, Debug)]
pub enum JsonVal {
    Null,
    Bool(bool),
    Number(JsonNumber),
    Str(String),
    Array(Vec<JsonVal>),
    Object(Vec<(String, JsonVal)>),
}

/// A validated JSON number literal with its integer value when the spelling
/// is a plain in-range integer.
#[derive(Clone, Debug)]
pub struct JsonNumber {
    text: String,
    int: Option<i64>,
}

impl JsonNumber {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn int(&self) -> Option<i64> {
        self.int
    }
}

struct JsonParser<'a> {
    input: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn error(&self) -> ServerError {
        invalid("mcp_json")
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(
            self.peek(),
            Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')
        ) {
            self.pos += 1;
        }
    }

    fn parse(&mut self) -> Result<JsonVal, ServerError> {
        self.skip_ws();
        let value = self.parse_value()?;
        self.skip_ws();
        if self.pos != self.input.len() {
            return Err(self.error());
        }
        Ok(value)
    }

    fn parse_value(&mut self) -> Result<JsonVal, ServerError> {
        self.depth += 1;
        if self.depth > 1024 {
            return Err(self.error());
        }
        let value = match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => Ok(JsonVal::Str(self.parse_string()?)),
            Some(b't') => self.parse_literal("true", JsonVal::Bool(true)),
            Some(b'f') => self.parse_literal("false", JsonVal::Bool(false)),
            Some(b'n') => self.parse_literal("null", JsonVal::Null),
            Some(b'-') | Some(b'0'..=b'9') => Ok(JsonVal::Number(self.parse_number()?)),
            _ => Err(self.error()),
        };
        self.depth -= 1;
        value
    }

    fn parse_literal(&mut self, word: &str, value: JsonVal) -> Result<JsonVal, ServerError> {
        if self.input[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(self.error())
        }
    }

    fn parse_object(&mut self) -> Result<JsonVal, ServerError> {
        self.pos += 1;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.error());
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.parse_value()?;
            if entries.iter().any(|(known, _)| *known == key) {
                return Err(self.error());
            }
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Object(entries));
                }
                _ => return Err(self.error()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonVal, ServerError> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Array(items));
                }
                _ => return Err(self.error()),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, ServerError> {
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self
                .input
                .get(self.pos)
                .copied()
                .ok_or_else(|| self.error())?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let escaped = self
                        .input
                        .get(self.pos)
                        .copied()
                        .ok_or_else(|| self.error())?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.parse_hex()?),
                        _ => return Err(self.error()),
                    }
                }
                0x00..=0x1f => return Err(self.error()),
                _ => {
                    let rest =
                        std::str::from_utf8(&self.input[self.pos..]).map_err(|_| self.error())?;
                    let ch = rest.chars().next().ok_or_else(|| self.error())?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex(&mut self) -> Result<char, ServerError> {
        let unit = self.parse_hex_unit()?;
        if (0xd800..0xdc00).contains(&unit) {
            if self.input.get(self.pos..self.pos + 2) != Some(b"\\u".as_slice()) {
                return Err(self.error());
            }
            self.pos += 2;
            let low = self.parse_hex_unit()?;
            if !(0xdc00..0xe000).contains(&low) {
                return Err(self.error());
            }
            let scalar = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
            return char::from_u32(scalar).ok_or_else(|| self.error());
        }
        if (0xdc00..0xe000).contains(&unit) {
            return Err(self.error());
        }
        char::from_u32(unit).ok_or_else(|| self.error())
    }

    fn parse_hex_unit(&mut self) -> Result<u32, ServerError> {
        if self.pos + 4 > self.input.len() {
            return Err(self.error());
        }
        let mut unit = 0u32;
        for byte in &self.input[self.pos..self.pos + 4] {
            let digit = match byte {
                b'0'..=b'9' => (byte - b'0') as u32,
                b'a'..=b'f' => (byte - b'a' + 10) as u32,
                b'A'..=b'F' => (byte - b'A' + 10) as u32,
                _ => return Err(self.error()),
            };
            unit = unit * 16 + digit;
        }
        self.pos += 4;
        Ok(unit)
    }

    fn parse_number(&mut self) -> Result<JsonNumber, ServerError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let int_start = self.pos;
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error()),
        }
        let mut is_int = true;
        if self.peek() == Some(b'.') {
            is_int = false;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_int = false;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.input[start..self.pos])
            .map_err(|_| self.error())?
            .to_owned();
        let _ = int_start;
        let int = if is_int {
            text.parse::<i64>().ok()
        } else {
            None
        };
        Ok(JsonNumber { text, int })
    }
}

impl JsonVal {
    /// Strictly parses one JSON document with no trailing data.
    pub fn parse(input: &[u8]) -> Result<JsonVal, ServerError> {
        std::str::from_utf8(input).map_err(|_| invalid("mcp_json"))?;
        JsonParser {
            input,
            pos: 0,
            depth: 0,
        }
        .parse()
    }

    pub fn get(&self, key: &str) -> Option<&JsonVal> {
        match self {
            JsonVal::Object(entries) => entries
                .iter()
                .find(|(known, _)| known == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonVal::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonVal::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JsonVal::Number(number) => number.int(),
            _ => None,
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        self.as_i64().and_then(|value| usize::try_from(value).ok())
    }

    pub fn as_array(&self) -> Option<&[JsonVal]> {
        match self {
            JsonVal::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, JsonVal)]> {
        match self {
            JsonVal::Object(entries) => Some(entries),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, JsonVal::Null)
    }

    /// Canonical encoding: object keys sorted, compact, Go string escaping,
    /// number literals preserved.
    pub fn write_sorted(&self) -> String {
        let mut out = Vec::new();
        self.write_into(&mut out);
        String::from_utf8(out).expect("canonical utf8")
    }

    fn write_into(&self, out: &mut Vec<u8>) {
        match self {
            JsonVal::Null => out.extend_from_slice(b"null"),
            JsonVal::Bool(true) => out.extend_from_slice(b"true"),
            JsonVal::Bool(false) => out.extend_from_slice(b"false"),
            JsonVal::Number(number) => out.extend_from_slice(number.text().as_bytes()),
            JsonVal::Str(value) => write_string(out, value),
            JsonVal::Array(items) => {
                out.push(b'[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    item.write_into(out);
                }
                out.push(b']');
            }
            JsonVal::Object(entries) => {
                let mut ordered: Vec<&(String, JsonVal)> = entries.iter().collect();
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
                out.push(b'{');
                for (index, (key, value)) in ordered.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    write_string(out, key);
                    out.push(b':');
                    value.write_into(out);
                }
                out.push(b'}');
            }
        }
    }
}
