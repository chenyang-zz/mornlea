use super::*;

// ---------------------------------------------------------------------------
// Go-compatible canonical JSON.
// ---------------------------------------------------------------------------

/// Go `encoding/json` spelling of one finite `float32`: the shortest
/// round-trip digits rendered plain between `1e-6` and `1e21` and scientific
/// with a signed unpadded exponent outside that range. Negative zero renders
/// as `-0`. Shared with the MCP tools so tool text and digests spell floats
/// identically.
pub(crate) fn go_float_text(value: f32) -> Result<String, ServerError> {
    if !value.is_finite() {
        return Err(invalid("snapshot_float"));
    }
    if value == 0.0 {
        return Ok(if value.is_sign_negative() {
            "-0".to_owned()
        } else {
            "0".to_owned()
        });
    }
    // Rust `Display` is the shortest decimal expansion without an exponent;
    // the transform below only repositions the point Go-style.
    let plain = format!("{value}");
    let (negative, digits) = match plain.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, plain.as_str()),
    };
    let (int_part, frac_part) = match digits.split_once('.') {
        Some((int_part, frac_part)) => (int_part, frac_part),
        None => (digits, ""),
    };
    let mut significant = format!("{int_part}{frac_part}");
    let leading = significant.len() - significant.trim_start_matches('0').len();
    significant = significant.trim_start_matches('0').to_owned();
    while significant.ends_with('0') {
        significant.pop();
    }
    debug_assert!(!significant.is_empty());
    // Value is `0.D x 10^point` with `D` the significant digits.
    let point = int_part.len() as i64 - leading as i64;
    let magnitude = (f64::from(value)).abs();
    let scientific = !(1e-6..1e21).contains(&magnitude);
    let mut rendered = String::new();
    if negative {
        rendered.push('-');
    }
    if scientific {
        let exponent = point - 1;
        rendered.push(significant.remove(0));
        if !significant.is_empty() {
            rendered.push('.');
            rendered.push_str(&significant);
        }
        rendered.push('e');
        rendered.push(if exponent < 0 { '-' } else { '+' });
        rendered.push_str(&exponent.abs().to_string());
    } else if point <= 0 {
        rendered.push_str("0.");
        for _ in point..0 {
            rendered.push('0');
        }
        rendered.push_str(&significant);
    } else {
        let point = point as usize;
        if point < significant.len() {
            rendered.push_str(&significant[..point]);
            rendered.push('.');
            rendered.push_str(&significant[point..]);
        } else {
            rendered.push_str(&significant);
            for _ in significant.len()..point {
                rendered.push('0');
            }
        }
    }
    Ok(rendered)
}

pub(super) fn go_text_valid(value: &str, max_bytes: usize, require_non_empty: bool) -> bool {
    value.len() <= max_bytes
        && !value.chars().any(|ch| ch.is_control())
        && (!require_non_empty || !value.trim().is_empty())
}

pub(super) fn uuid_text(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}
