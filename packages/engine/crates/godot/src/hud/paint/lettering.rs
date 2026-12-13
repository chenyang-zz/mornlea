use super::{Painter, atlas, rect};
use godot::prelude::*;

impl Painter<'_> {
    pub(super) fn label(&mut self, text: &str, x_center: f32, y_top: f32, color: Color) {
        if text.is_empty() || color.a <= 0. {
            return;
        }
        let width: f32 = text
            .chars()
            .map(|ch| f32::from(atlas::letter(ch).1) + 1.)
            .sum();
        let left = (x_center - (width - 1.) * 0.5).round();
        let shadow = Color::from_rgba(0.06, 0.06, 0.09, color.a);
        for (offset, ink) in [(1., shadow), (0., color)] {
            let mut x = left + offset;
            for ch in text.chars() {
                let (tile, width) = atlas::letter(ch);
                let width = f32::from(width);
                if let Some(tile) = tile {
                    let dest = rect(x, y_top + offset, width, atlas::LETTER_HEIGHT);
                    self.ink(tile, dest, ink);
                }
                x += width + 1.;
            }
        }
    }

    pub(super) fn number(&mut self, mut n: u16, right: f32, y: f32, color: Color) {
        let mut tiles = [atlas::DIGITS; 5];
        let mut len = 0;
        loop {
            tiles[len] += usize::from(n % 10);
            len += 1;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        let shadow = Color::from_rgba(0.06, 0.06, 0.09, color.a);
        let outline = Color::from_rgba(0., 0., 0., color.a);
        let offsets: &[(f32, f32, Color)] = if color == Color::WHITE {
            &[(1., 1., shadow), (0., 0., color)]
        } else {
            &[
                (-1., 0., outline),
                (0., -1., outline),
                (1., 0., outline),
                (0., 1., outline),
                (0., 0., color),
            ]
        };
        let width = atlas::DIGIT_WIDTH;
        let left = (right - width).round();
        for &(dx, dy, ink) in offsets {
            for (i, &tile) in tiles[..len].iter().enumerate() {
                let x = left - i as f32 * (width + 1.);
                self.ink(tile, rect(x + dx, y + dy, width, atlas::DIGIT_HEIGHT), ink);
            }
        }
    }

    fn ink(&mut self, tile: usize, dest: Rect2, ink: Color) {
        let glyph = &self.sprites.tiles[tile];
        self.canvas
            .draw_texture_rect_region_ex(
                &glyph.texture,
                dest,
                Rect2::new(glyph.region.position, dest.size),
            )
            .modulate(ink)
            .done();
    }
}
