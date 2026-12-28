/// World generation preset fixed when a world is first created.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum WorldPreset {
    #[default]
    Default = 0,
    Flat = 1,
}

impl WorldPreset {
    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Default),
            1 => Some(Self::Flat),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Flat => "flat",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "default" => Some(Self::Default),
            "flat" => Some(Self::Flat),
            _ => None,
        }
    }
}

/// Immutable per-world generation choices fixed at world creation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorldGenSettings {
    pub seed: i64,
    pub preset: WorldPreset,
    pub generate_structures: bool,
    pub bonus_chest: bool,
}

impl WorldGenSettings {
    pub const fn with_defaults(seed: i64) -> Self {
        Self {
            seed,
            preset: WorldPreset::Default,
            generate_structures: true,
            bonus_chest: false,
        }
    }
}

/// Parses seed text using vanilla rules: trims characters `<= ' '`, treats empty
/// text as `None` (random seed), accepts signed decimal `i64`, and otherwise
/// hashes UTF-16 code units with the wrapping 32-bit polynomial (`h * 31 + u`).
pub fn parse_seed(text: &str) -> Option<i64> {
    let trimmed = text.trim_matches(|ch: char| ch <= ' ');
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = trimmed.parse::<i64>() {
        return Some(value);
    }
    let hash = trimmed.encode_utf16().fold(0i32, |acc, unit| {
        acc.wrapping_mul(31).wrapping_add(i32::from(unit))
    });
    Some(i64::from(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_preset_round_trips_id_and_name() {
        for (preset, id, name) in [
            (WorldPreset::Default, 0, "default"),
            (WorldPreset::Flat, 1, "flat"),
        ] {
            assert_eq!(preset.id(), id);
            assert_eq!(WorldPreset::from_id(id), Some(preset));
            assert_eq!(preset.name(), name);
            assert_eq!(WorldPreset::from_name(name), Some(preset));
        }
        assert_eq!(WorldPreset::from_id(2), None);
        assert_eq!(WorldPreset::from_name("Flat"), None);
        assert_eq!(WorldPreset::from_name("amplified"), None);
    }

    #[test]
    fn parse_seed_matches_vanilla_table() {
        let cases = [
            ("", None),
            ("  \t\r\n", None),
            ("42", Some(42)),
            (" -7 ", Some(-7)),
            ("9223372036854775807", Some(i64::MAX)),
            ("9223372036854775808", Some(-1_773_151_197)),
            ("hello", Some(99_162_322)),
            ("世界", Some(649_718)),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_seed(input), expected, "input={input:?}");
        }
    }
}
