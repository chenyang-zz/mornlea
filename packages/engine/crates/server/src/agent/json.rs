//! JSON string encoding shared by snapshot digests and MCP responses.

/// Append the server's Go-compatible JSON spelling of `value` to `out`.
pub(super) fn write_string(out: &mut Vec<u8>, value: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(b'"');
    for ch in value.chars() {
        match ch {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\u{2028}' => out.extend_from_slice(b"\\u2028"),
            '\u{2029}' => out.extend_from_slice(b"\\u2029"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(b"\\u00");
                out.push(HEX[(c as u8 >> 4) as usize]);
                out.push(HEX[(c as u8 & 0x0f) as usize]);
            }
            c => {
                let mut encoded = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut encoded).as_bytes());
            }
        }
    }
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::write_string;

    #[test]
    fn writes_go_compatible_strings_without_html_escaping() {
        let mut encoded = Vec::new();
        write_string(
            &mut encoded,
            "quote\" slash\\ line\nreturn\rtab\t nul\0 control\u{0001} \u{2028}\u{2029} <>& ☃",
        );

        assert_eq!(
            encoded,
            b"\"quote\\\" slash\\\\ line\\nreturn\\rtab\\t nul\\u0000 control\\u0001 \\u2028\\u2029 <>& \xe2\x98\x83\""
        );
    }
}
