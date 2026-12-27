use super::*;

pub(super) fn base64url_unpadded(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let word = match chunk {
            [a, b, c] => (*a as u32) << 16 | (*b as u32) << 8 | *c as u32,
            [a, b] => (*a as u32) << 16 | (*b as u32) << 8,
            [a] => (*a as u32) << 16,
            _ => 0,
        };
        let width = match chunk.len() {
            3 => 4,
            2 => 3,
            _ => 2,
        };
        for index in 0..width {
            let sextet = ((word >> (18 - 6 * index)) & 0x3f) as usize;
            out.push(BASE64URL_ALPHABET[sextet] as char);
        }
    }
    out
}

pub(super) fn valid_persona(value: &str) -> bool {
    valid_memory_text(value, MAX_PERSONA_BYTES)
}

pub(super) fn valid_line(value: &str) -> bool {
    value.len() <= MAX_LINE_BYTES && valid_dialogue_line(value)
}
