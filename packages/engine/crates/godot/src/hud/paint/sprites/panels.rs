//! Mornlea's original panel art in logical pixels, baked once at HUD setup.

pub(super) const PANELS: &[(&str, u32, u32)] = &[
    ("hotbar", 182, 22),
    ("hotbar_selection", 24, 23),
    ("hotbar_offhand_left", 29, 24),
    ("hotbar_offhand_right", 29, 24),
    ("experience_bar_background", 182, 5),
    ("experience_bar_progress", 182, 5),
    ("hotbar_attack_indicator_background", 18, 18),
    ("hotbar_attack_indicator_progress", 18, 18),
    ("hotbar_attack_indicator_foreground", 18, 18),
    ("jump_bar_background", 182, 5),
    ("jump_bar_progress", 182, 5),
    ("jump_bar_cooldown", 182, 5),
    ("locator_bar_background", 182, 5),
    ("crosshair", 15, 15),
    ("crosshair_attack_indicator_full", 16, 16),
    ("crosshair_attack_indicator_background", 16, 4),
    ("crosshair_attack_indicator_progress", 16, 4),
];

// Bevels and gauge separators use the original composited RGBA8 palette.
// Each cell replaces the previous color, including its alpha.
pub(super) fn pixels(name: &str, width: u32, height: u32) -> Vec<u8> {
    let mut data = vec![0; (width * height * 4) as usize];
    let mut fill = |x: u32, y: u32, w: u32, h: u32, rgba: u32| {
        for row in y..y + h {
            let start = ((row * width + x) * 4) as usize;
            let end = start + (w * 4) as usize;
            for pixel in data[start..end].chunks_exact_mut(4) {
                pixel.copy_from_slice(&rgba.to_be_bytes());
            }
        }
    };
    match name {
        "hotbar" | "hotbar_offhand_left" | "hotbar_offhand_right" => {
            fill(0, 0, width, height, 0x10121bd9);
            fill(1, 1, width - 2, height - 2, 0x5f6274fd);
            fill(1, 1, width - 2, 1, 0xb3b4b8ff);
            let (start, y, slots) = match name {
                "hotbar" => (1, 1, 9),
                "hotbar_offhand_left" => (1, 2, 1),
                _ => (8, 2, 1),
            };
            for slot in 0..slots {
                let x = start + slot * 20;
                fill(x, y, 20, 20, 0x91939eff);
                fill(x, y, 19, 19, 0x151828ff);
                fill(x + 1, y + 1, 18, 18, 0x393e4eff);
                fill(x + 1, y + 1, 18, 1, 0x2a2e3cff);
            }
        }
        "hotbar_selection" => {
            fill(0, 0, 24, 23, 0x2d2330ff);
            fill(1, 1, 22, 21, 0xf3f4f6ff);
            fill(2, 2, 20, 19, 0x9ca5b0ff);
            fill(3, 3, 18, 17, 0x494e58ff);
            for x in [1, 21] {
                for y in [1, 20] {
                    fill(x, y, 2, 2, 0xffffffff);
                }
            }
        }
        "experience_bar_background" | "jump_bar_background" | "locator_bar_background" => {
            let interior = match name {
                "experience_bar_background" => 0x394244ff,
                "jump_bar_background" => 0x46404aff,
                _ => 0x354858ff,
            };
            fill(0, 0, width, height, 0x161926ff);
            fill(1, 1, width - 2, 3, interior);
            if name == "locator_bar_background" {
                for x in [46, 91, 136] {
                    fill(x, 1, 1, 3, 0x647683ff);
                }
            }
        }
        "experience_bar_progress" => {
            fill(0, 0, width, height, 0x36671eff);
            fill(0, 1, width, 3, 0x67b73bff);
            fill(0, 1, width, 1, 0xc4f072ff);
            for x in (10..180).step_by(10) {
                fill(x, 0, 1, height, 0x253d21ff);
                fill(x, 1, 1, 1, 0x667c48ff);
                fill(x, 2, 1, 2, 0x3b612eff);
            }
        }
        "jump_bar_progress" => {
            fill(0, 0, width, height, 0x71442fff);
            fill(0, 1, width, 3, 0xd89548ff);
            fill(0, 1, width, 1, 0xffdb94ff);
        }
        "jump_bar_cooldown" => {
            fill(1, 1, width - 2, 3, 0xaa523dff);
            for x in (4..width - 1).step_by(5) {
                fill(x, 1, 1, 3, 0xdb7951ff);
            }
        }
        "hotbar_attack_indicator_background" => {
            fill(0, 0, width, height, 0x161925bb);
            fill(1, 1, 16, 16, 0x414452fa);
        }
        "hotbar_attack_indicator_progress" => fill(0, 0, width, height, 0xe89d54ff),
        "hotbar_attack_indicator_foreground" => {
            for dy in 0..4 {
                fill(8 - dy, 5 + dy, 2 + 2 * dy, 1, 0xfff3d9ff);
            }
            fill(8, 9, 2, 4, 0xfff3d9ff);
        }
        "crosshair" => {
            fill(7, 0, 1, height, 0xffffffff);
            fill(0, 7, width, 1, 0xffffffff);
        }
        "crosshair_attack_indicator_full" => {
            for x in 1u32..=14 {
                fill(x, 10 - x.abs_diff(5), 1, 3, 0xffffffff);
            }
        }
        "crosshair_attack_indicator_background" => fill(0, 0, width, height, 0xffffff47),
        "crosshair_attack_indicator_progress" => fill(0, 0, width, height, 0xffffffff),
        _ => unreachable!("unregistered built-in panel"),
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_panels_have_visible_rgba8_content() {
        for &(name, width, height) in PANELS {
            let data = pixels(name, width, height);
            assert_eq!(data.len(), (width * height * 4) as usize);
            assert!(data.chunks_exact(4).any(|p| p[3] != 0), "{name}");
        }
    }

    #[test]
    fn bevels_dividers_and_reticle_keep_their_coverage() {
        let color = |name, x, y| {
            let &(_, w, h) = PANELS.iter().find(|p| p.0 == name).unwrap();
            let pos = ((y * w + x) * 4) as usize;
            u32::from_be_bytes(pixels(name, w, h)[pos..pos + 4].try_into().unwrap())
        };
        assert_eq!(color("hotbar_offhand_left", 1, 2), 0x151828ff);
        assert_eq!(color("hotbar_offhand_right", 1, 2), 0x5f6274fd);
        assert_eq!(color("hotbar_offhand_right", 8, 2), 0x151828ff);
        assert_eq!(color("experience_bar_progress", 10, 2), 0x3b612eff);
        assert_eq!(color("experience_bar_progress", 11, 2), 0x67b73bff);
        assert_eq!(color("crosshair", 6, 6), 0);
        assert_eq!(color("crosshair", 7, 6), 0xffffffff);
        assert_eq!(color("crosshair", 6, 7), 0xffffffff);
    }
}
