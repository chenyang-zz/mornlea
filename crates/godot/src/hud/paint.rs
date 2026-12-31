pub(super) mod context;
mod lettering;
pub(super) mod meters;
mod reticle;
mod sprites;

use super::{
    atlas,
    model::{Effects, Extras, Hud, Indicator},
};
use context::{Bar, Mode};
use domain::items::{HOTBAR_SLOTS, ItemStack, durability_max};
use godot::classes::{Control, Texture2D};
use godot::prelude::*;
use sprites::Sprites;
const PITCH: f32 = 20.;
const WIDTH: f32 = PITCH * HOTBAR_SLOTS as f32 + 2.;

pub(super) struct Layout {
    origin: Vector2,
    scale: f32,
    gui: Vector2,
}

impl Layout {
    pub fn new(size: Vector2, settings: &Extras) -> Option<Self> {
        if size.x < 1. || size.y < 1. {
            return None;
        }
        let mut scale = (size.x / 320.).min(size.y / 240.).floor().max(1.);
        if settings.gui_scale != 0 {
            scale = scale.min(f32::from(settings.gui_scale));
        }
        if settings.force_unicode && scale % 2. != 0. {
            scale += 1.;
        }
        let gui = (size / scale).ceil();
        let origin = Vector2::new((gui.x / 2.).floor() - 91., gui.y - 22.) * scale;
        Some(Self { origin, gui, scale })
    }

    pub fn hit(&self, position: Vector2) -> Option<usize> {
        let local = (position - self.origin) / self.scale;
        if !(1.0..WIDTH - 1.).contains(&local.x) || !(1.0..21.).contains(&local.y) {
            return None;
        }
        Some(((local.x - 1.) / PITCH) as usize)
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

pub(super) struct Art {
    sheet: atlas::Sheet,
    sprites: Sprites,
    reticle_state: std::cell::Cell<Option<reticle::State>>,
}

struct Painter<'a> {
    canvas: &'a mut Gd<Control>,
    sheet: &'a Gd<Texture2D>,
    sprites: &'a Sprites,
}

impl Art {
    pub fn load() -> Option<Self> {
        Some(Self {
            sheet: atlas::Sheet::load()?,
            sprites: Sprites::default(),
            reticle_state: Default::default(),
        })
    }

    pub fn refresh_atlas(&self) -> bool {
        self.sheet.refresh()
    }

    pub fn install(&mut self, textures: &VarDictionary) -> bool {
        let Some(sprites) = Sprites::parse(textures) else {
            return false;
        };
        self.sprites = sprites;
        self.reticle_state.set(None);
        true
    }

    pub fn draw(
        &self,
        canvas: &mut Gd<Control>,
        layout: Layout,
        state: &Hud,
        fx: &Effects,
        blocked: bool,
    ) {
        self.reticle(canvas, &layout, state, blocked);
        if state.extras.hide_hud {
            return;
        }
        let sheet = self.sheet.texture();
        let mut p = Painter {
            canvas,
            sheet: &sheet,
            sprites: &self.sprites,
        };
        p.canvas
            .draw_set_transform_ex(layout.origin)
            .scale(Vector2::splat(layout.scale))
            .done();
        let spectator = state.context.mode == Mode::Spectator;
        let survival = state.context.mode == Mode::Survival;
        if spectator {
            p.spectator(state.context.spectator, &fx.menu);
        } else if let Some(bar) = &state.inventory {
            if !p.sprite("hotbar", rect(0., 0., WIDTH, 22.)) {
                p.panel(0., 0., WIDTH, 22.);
                for n in 0..HOTBAR_SLOTS {
                    p.inset(PITCH * n as f32 + 1., 1.);
                }
            }
            p.selection(bar.selected as f32 * PITCH - 1.);
            let left = state.extras.left_handed;
            let hand = state.extras.offhand.as_ref().filter(|s| s.item() != 0);
            let item_x = if left { WIDTH + 10. } else { -26. };
            if hand.is_some() {
                let (x, key) = if left {
                    (WIDTH, "hotbar_offhand_right")
                } else {
                    (-29., "hotbar_offhand_left")
                };
                if !p.sprite(key, rect(x, -1., 29., 24.)) {
                    p.panel(x, -1., 29., 24.);
                    p.inset(item_x - 2., 1.);
                }
            }
            for (i, stack) in bar.slots.iter().enumerate() {
                p.item(
                    stack,
                    3. + PITCH * i as f32,
                    fx.pop[i],
                    fx.cooldown_percent(stack),
                );
            }
            if let Some(stack) = hand {
                p.item(
                    stack,
                    item_x,
                    fx.pop[HOTBAR_SLOTS],
                    fx.cooldown_percent(stack),
                );
            }
            if let Some(charge) = state.extras.attack
                && charge < 1.
                && state.extras.indicator == Indicator::Bar
            {
                p.charge(if left { -22. } else { WIDTH + 6. }, charge);
            }
        }
        if survival && let Some(s) = state.survival {
            p.meters(s, &fx.pulse, state.extras.underwater, state.vitals);
        }
        let bar = state.context.bar(
            survival && state.extras.experience.is_some(),
            state.extras.recent_experience,
        );
        p.context_bar(&state.context, bar);
        if survival && let Some((level, progress)) = state.extras.experience {
            if bar == Bar::Experience {
                p.experience(progress);
            }
            if level > 0 {
                let width = (level.ilog10() * 6 + 5) as f32;
                let x = (layout.gui.x - width).div_euclid(2.) - (layout.gui.x / 2.).floor() + 91.;
                p.number(level, x + width, -13., tint(0x80ff20ff));
            }
        }
        if !blocked
            && !spectator
            && let Some(inv) = &state.inventory
            && fx.caption_alpha() > 0.
        {
            let name = inv.selected_name.as_ref().map_or_else(
                || atlas::item_name(inv.slots[inv.selected].item()),
                |name| name.text(),
            );
            p.label(
                name,
                91.,
                if survival { -37. } else { -23. },
                Color::from_rgba(1., 1., 1., fx.caption_alpha()),
            );
        }
    }
}

fn experience_bar_width(progress: f32) -> f32 {
    (183. * progress).floor().min(WIDTH)
}

fn charge_indicator_height(charge: f32) -> f32 {
    (19. * charge).floor().min(18.)
}

impl Painter<'_> {
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: u32) {
        self.canvas.draw_rect(rect(x, y, w, h), tint(rgba));
    }

    fn tile(&mut self, tile: usize, side: f32, dest: Rect2, color: Color) {
        if let Some(texture) = self.sprites.tiles.get(&tile) {
            self.canvas
                .draw_texture_rect_ex(texture, dest, false)
                .modulate(color)
                .done();
            return;
        }
        self.canvas
            .draw_texture_rect_region_ex(self.sheet, dest, rect(0., tile as f32 * 16., side, side))
            .modulate(color)
            .done();
    }

    fn panel(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.fill(x, y, w, h, 0x10121bd9);
        self.fill(x + 1., y + 1., w - 2., h - 2., 0x626678f2);
        self.fill(x + 1., y + 1., w - 2., 1., 0xb3b4b8ff);
    }

    fn inset(&mut self, x: f32, y: f32) {
        self.fill(x, y, 20., 20., 0x91939eff);
        self.fill(x, y, 19., 19., 0x151828ff);
        self.fill(x + 1., y + 1., 18., 18., 0x393e4eff);
        self.fill(x + 1., y + 1., 18., 1., 0x2a2e3cff);
    }

    fn selection(&mut self, x: f32) {
        if self.sprite("hotbar_selection", rect(x, -1., 24., 23.)) {
            return;
        }
        self.fill(x, -1., 24., 23., 0x2d2330ff);
        self.fill(x + 1., 0., 22., 21., 0xf3f4f6ff);
        self.fill(x + 2., 1., 20., 19., 0x9ca5b0ff);
        self.fill(x + 3., 2., 18., 17., 0x494e58ff);
        for dx in [1., 21.] {
            for y in [0., 19.] {
                self.fill(x + dx, y, 2., 2., 0xffffffff);
            }
        }
    }

    fn item(&mut self, stack: &ItemStack, x: f32, pop: f32, cooldown_percent: f32) {
        if stack.item() == 0 {
            return;
        }
        let width = 16. / (1. + pop * 4.);
        let height = 16. * (1. + pop * 2.);
        let dest = rect(x + 8. - width * 0.5, 15. - height * 0.75, width, height);
        self.tile(usize::from(stack.item()), 16., dest, Color::WHITE);
        if let Some(max) = durability_max(stack.item())
            && stack.durability() < max
        {
            let ratio = f32::from(stack.durability()) / f32::from(max);
            self.fill(x + 2., 16., 13., 2., 0x000000ff);
            let hue = Color::from_rgba((2. - 2. * ratio).min(1.), (2. * ratio).min(1.), 0., 1.);
            self.canvas
                .draw_rect(rect(x + 2., 16., (13. * ratio).round(), 1.), hue);
        }
        if cooldown_percent > 0.0 {
            let h = (16.0 * cooldown_percent.clamp(0.0, 1.0)).ceil().min(16.0);
            self.fill(x, 3.0 + (16.0 - h), 16.0, h, 0xffffff7f);
        }
        if stack.count() > 1 {
            self.number(u16::from(stack.count()), x + 17., 12., Color::WHITE);
        }
    }

    fn experience(&mut self, progress: f32) {
        if !self.sprite("experience_bar_background", rect(0., -7., WIDTH, 5.)) {
            self.fill(0., -7., WIDTH, 5., 0x161926ff);
            self.fill(1., -6., WIDTH - 2., 3., 0x394244ff);
        }
        let width = experience_bar_width(progress);
        if width > 0.
            && !self.partial(
                "experience_bar_progress",
                rect(0., -7., width, 5.),
                rect(0., 0., width / WIDTH, 1.),
            )
        {
            self.fill(0., -7., width, 5., 0x36671eff);
            self.fill(0., -6., width, 3., 0x67b73bff);
            self.fill(0., -6., width, 1., 0xc4f072ff);
            for i in 1..18 {
                if (i as f32 * 10.) < width {
                    self.fill(i as f32 * 10., -7., 1., 5., 0x1619248a);
                }
            }
        }
    }

    fn charge(&mut self, x: f32, charge: f32) {
        if !self.sprite("hotbar_attack_indicator_background", rect(x, 2., 18., 18.)) {
            self.fill(x, 2., 18., 18., 0x161925bb);
            self.fill(x + 1., 3., 16., 16., 0x434755ed);
        }
        let height = charge_indicator_height(charge);
        if height > 0.
            && !self.partial(
                "hotbar_attack_indicator_progress",
                rect(x, 20. - height, 18., height),
                rect(0., 1. - height / 18., 1., height / 18.),
            )
        {
            self.fill(x, 20. - height, 18., height, 0xe89d54ff);
        }
        for dy in [0., 1., 2., 3.] {
            self.fill(x + 8. - dy, 7. + dy, 2. + 2. * dy, 1., 0xfff3d9ff);
        }
        self.fill(x + 8., 11., 2., 4., 0xfff3d9ff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_to_gui_rounding_matches_reference_draw_list() {
        for (w, h, scale, x, y) in [
            (640., 360., 1., 229., 338.),
            (960., 540., 2., 298., 496.),
            (1024., 768., 3., 240., 702.),
            (1280., 720., 3., 366., 654.),
            (1281., 721., 3., 366., 657.),
            (1366., 768., 3., 411., 702.),
            (1600., 900., 3., 528., 834.),
            (1920., 1080., 4., 596., 992.),
        ] {
            let l = Layout::new(Vector2::new(w, h), &Extras::default()).unwrap();
            assert_eq!(l.scale, scale);
            assert_eq!(l.origin, Vector2::new(x, y));
            for i in 0..9 {
                let pos = l.origin + Vector2::new(i as f32 * 20. + 11., 11.) * scale;
                assert_eq!(l.hit(pos), Some(i));
            }
            assert_eq!(l.hit(l.origin), None);
        }
        assert!(Layout::new(Vector2::ZERO, &Extras::default()).is_none());
    }

    #[test]
    fn experience_and_charge_bars_clamp_at_upper_bound() {
        assert_eq!(experience_bar_width(1.0), WIDTH);
        assert_eq!(charge_indicator_height(1.0 - f32::EPSILON * 0.5), 18.0);
        assert_eq!(charge_indicator_height(1.0), 18.0);
    }
}
