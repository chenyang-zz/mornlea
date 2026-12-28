use domain::{WorldGenSettings, WorldPreset};

use super::ServeError;

/// Explicit world creation options accepted by `--serve`. `None` means the
/// caller omitted the flag. Stored settings cannot be changed after creation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorldCreationOptions {
    pub seed: Option<i64>,
    pub preset: Option<WorldPreset>,
    pub generate_structures: Option<bool>,
    pub bonus_chest: Option<bool>,
}

impl WorldCreationOptions {
    pub fn resolve(self, fallback_seed: i64) -> WorldGenSettings {
        WorldGenSettings {
            seed: self.seed.unwrap_or(fallback_seed),
            preset: self.preset.unwrap_or_default(),
            generate_structures: self.generate_structures.unwrap_or(true),
            bonus_chest: self.bonus_chest.unwrap_or(false),
        }
    }

    pub fn validate_existing(self, stored: WorldGenSettings) -> Result<(), ServeError> {
        let checks: [(&'static str, bool); 4] = [
            ("seed", self.seed.is_some_and(|v| v != stored.seed)),
            (
                "world_preset",
                self.preset.is_some_and(|v| v != stored.preset),
            ),
            (
                "generate_structures",
                self.generate_structures
                    .is_some_and(|v| v != stored.generate_structures),
            ),
            (
                "bonus_chest",
                self.bonus_chest.is_some_and(|v| v != stored.bonus_chest),
            ),
        ];
        for (field, differs) in checks {
            if differs {
                return Err(ServeError::WorldCreationMismatch { field });
            }
        }
        Ok(())
    }
}

pub(super) fn random_world_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.finish() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_existing_reports_every_mismatched_field() {
        let stored = WorldGenSettings {
            seed: 42,
            preset: WorldPreset::Flat,
            generate_structures: false,
            bonus_chest: true,
        };
        assert!(
            WorldCreationOptions::default()
                .validate_existing(stored)
                .is_ok()
        );
        assert!(
            WorldCreationOptions {
                seed: Some(42),
                preset: Some(WorldPreset::Flat),
                generate_structures: Some(false),
                bonus_chest: Some(true),
            }
            .validate_existing(stored)
            .is_ok()
        );
        let cases = [
            (
                WorldCreationOptions {
                    seed: Some(7),
                    ..Default::default()
                },
                "seed",
            ),
            (
                WorldCreationOptions {
                    preset: Some(WorldPreset::Default),
                    ..Default::default()
                },
                "world_preset",
            ),
            (
                WorldCreationOptions {
                    generate_structures: Some(true),
                    ..Default::default()
                },
                "generate_structures",
            ),
            (
                WorldCreationOptions {
                    bonus_chest: Some(false),
                    ..Default::default()
                },
                "bonus_chest",
            ),
        ];
        for (options, expected_field) in cases {
            assert!(matches!(
                options.validate_existing(stored),
                Err(ServeError::WorldCreationMismatch { field }) if field == expected_field
            ));
        }
    }
}
