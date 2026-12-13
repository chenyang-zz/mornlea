//! Contextual HUD data and drawing. Producers supply presentation values for
//! mount charge, camera-relative waypoints and spectator actions.

mod spectator;

use super::{Painter, WIDTH, rect};
use crate::hud::model::{field, key_text, ratio};
use godot::prelude::*;
pub(in crate::hud) use spectator::{SpectatorMenu, SpectatorPage};

const MAX_WAYPOINTS: usize = 32;
const BAR_TOP: f32 = -7.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::hud) enum Mode {
    #[default]
    Survival,
    Creative,
    Spectator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::hud) enum Bar {
    None,
    Experience,
    Jump,
    Locator,
}

#[derive(Clone, Copy, PartialEq)]
struct Jump {
    progress: f32,
    charging: bool,
    cooldown: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Pitch {
    Down,
    #[default]
    Level,
    Up,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Waypoint {
    yaw: f32,
    distance: f64,
    pitch: Pitch,
    color: u32,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Locator {
    markers: [Waypoint; MAX_WAYPOINTS],
    len: usize,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::hud) struct Context {
    pub mode: Mode,
    pub spectator_crosshair: bool,
    pub spectator: SpectatorPage,
    jump: Option<Jump>,
    locator: Locator,
}

impl Context {
    pub fn parse(group: &VarDictionary) -> Option<Self> {
        if group.len() > 5 {
            return None;
        }
        let mut next = Self::default();
        for (key, value) in group.iter_shared() {
            match key_text(key)?.as_str() {
                "mode" => {
                    let name = value.try_to::<GString>().ok()?;
                    if name.len() > "spectator".len() {
                        return None;
                    }
                    next.mode = match name.to_string().as_str() {
                        "survival" => Mode::Survival,
                        "creative" => Mode::Creative,
                        "spectator" => Mode::Spectator,
                        _ => return None,
                    };
                }
                "jump" => next.jump = Some(Jump::parse(&value.try_to().ok()?)?),
                "locator" => next.locator = Locator::parse(&value.try_to().ok()?)?,
                "spectator" => next.spectator = SpectatorPage::parse(&value.try_to().ok()?)?,
                "spectator_crosshair" => next.spectator_crosshair = value.try_to().ok()?,
                _ => return None,
            }
        }
        Some(next)
    }

    pub fn bar(&self, has_experience: bool, recent_experience: bool) -> Bar {
        let has_experience = has_experience && self.mode == Mode::Survival;
        let jump = self.jump.filter(|_| self.mode != Mode::Spectator);
        if self.locator.len != 0 {
            if jump.is_some_and(|jump| jump.charging || jump.cooldown) {
                Bar::Jump
            } else if has_experience && recent_experience {
                Bar::Experience
            } else {
                Bar::Locator
            }
        } else if jump.is_some() {
            Bar::Jump
        } else if has_experience {
            Bar::Experience
        } else {
            Bar::None
        }
    }
}

impl Jump {
    fn parse(value: &VarDictionary) -> Option<Self> {
        (value.len() == 3).then_some(())?;
        Some(Self {
            progress: ratio(value, "progress")?,
            charging: field(value, "charging")?,
            cooldown: field(value, "cooldown")?,
        })
    }
}

impl Locator {
    fn parse(value: &VarArray) -> Option<Self> {
        let len = value.len();
        if len > MAX_WAYPOINTS {
            return None;
        }
        let mut markers = [Waypoint::default(); MAX_WAYPOINTS];
        for (marker, cursor) in value.iter_shared().zip(&mut markers) {
            let marker = marker.try_to::<VarDictionary>().ok()?;
            if marker.len() != 4 {
                return None;
            }
            let yaw: f64 = field(&marker, "yaw")?;
            let distance: f64 = field(&marker, "distance")?;
            let color: u32 = field(&marker, "color")?;
            if !(-180. ..=180.).contains(&yaw)
                || !distance.is_finite()
                || distance < 0.
                || color > 0xffffff
            {
                return None;
            }
            let pitch = match field::<i8>(&marker, "pitch")? {
                -1 => Pitch::Down,
                0 => Pitch::Level,
                1 => Pitch::Up,
                _ => return None,
            };
            *cursor = Waypoint {
                yaw: yaw as f32,
                distance,
                pitch,
                color: color << 8 | 0xff,
            };
        }
        // Draw distant waypoints behind nearer ones when their bearings overlap.
        markers[..len].sort_by(|a, b| b.distance.total_cmp(&a.distance));
        Some(Self { markers, len })
    }
}

impl Painter<'_> {
    pub(in crate::hud) fn context_bar(&mut self, context: &Context, bar: Bar) {
        let panel = rect(0., BAR_TOP, WIDTH, 5.);
        match bar {
            Bar::Jump => {
                let Some(jump) = context.jump else { return };
                if !self.sprite("jump_bar_background", panel) {
                    self.fill(0., BAR_TOP, WIDTH, 5., 0x161926ff);
                    self.fill(1., BAR_TOP + 1., WIDTH - 2., 3., 0x46404aff);
                }
                if jump.cooldown {
                    if !self.sprite("jump_bar_cooldown", panel) {
                        self.fill(1., BAR_TOP + 1., WIDTH - 2., 3., 0xaa523dff);
                        for x in (4..WIDTH as i32 - 1).step_by(5) {
                            self.fill(x as f32, BAR_TOP + 1., 1., 3., 0xdb7951ff);
                        }
                    }
                } else if jump.progress > 0. {
                    let width = 1. + ((WIDTH - 1.) * jump.progress).floor();
                    if !self.partial(
                        "jump_bar_progress",
                        rect(0., BAR_TOP, width, 5.),
                        rect(0., 0., width / WIDTH, 1.),
                    ) {
                        self.fill(0., BAR_TOP, width, 5., 0x71442fff);
                        self.fill(0., BAR_TOP + 1., width, 3., 0xd89548ff);
                        self.fill(0., BAR_TOP + 1., width, 1., 0xffdb94ff);
                    }
                }
            }
            Bar::Locator => {
                if !self.sprite("locator_bar_background", panel) {
                    self.fill(0., BAR_TOP, WIDTH, 5., 0x161926ff);
                    self.fill(1., BAR_TOP + 1., WIDTH - 2., 3., 0x354858ff);
                    for x in [46., 91., 136.] {
                        self.fill(x, BAR_TOP + 1., 1., 3., 0x647683ff);
                    }
                }
                for &marker in &context.locator.markers[..context.locator.len] {
                    if marker.yaw > -60. && marker.yaw <= 60. {
                        self.waypoint(marker);
                    }
                }
            }
            Bar::None | Bar::Experience => {}
        }
    }

    fn waypoint(&mut self, marker: Waypoint) {
        let x = WIDTH / 2. + (marker.yaw * (173. / 120.)).floor();
        let mid = BAR_TOP + 2.;
        let radius: i32 = if marker.distance < 128. {
            3
        } else if marker.distance < 332. {
            2
        } else {
            1
        };
        for dy in -radius - 1..=radius + 1 {
            let w = (radius + 1 - dy.abs()) as f32;
            self.fill(x - w, mid + dy as f32, 2. * w + 1., 1., 0x121622ff);
        }
        for dy in -radius..=radius {
            let w = (radius - dy.abs()) as f32;
            self.fill(x - w, mid + dy as f32, 2. * w + 1., 1., marker.color);
        }
        let (y, step) = match marker.pitch {
            Pitch::Down => (BAR_TOP + 9., -1.),
            Pitch::Up => (BAR_TOP - 6., 1.),
            Pitch::Level => return,
        };
        for row in [0., 1., 2.] {
            self.fill(x - row, y + row * step, 2. * row + 1., 1., 0xf6ebd6ff);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locator_yields_to_an_active_jump_and_recent_survival_experience() {
        let mut context = Context::default();
        assert_eq!(context.bar(false, true), Bar::None);
        assert_eq!(context.bar(true, false), Bar::Experience);
        context.jump = Some(Jump {
            progress: 0.,
            charging: false,
            cooldown: false,
        });
        assert_eq!(context.bar(true, true), Bar::Jump);
        context.locator.len = 1;
        assert_eq!(context.bar(true, false), Bar::Locator);
        assert_eq!(context.bar(true, true), Bar::Experience);
        context.jump.as_mut().unwrap().charging = true;
        assert_eq!(context.bar(true, true), Bar::Jump);
        context.jump.as_mut().unwrap().charging = false;
        context.jump.as_mut().unwrap().cooldown = true;
        assert_eq!(context.bar(true, true), Bar::Jump);
        context.mode = Mode::Spectator;
        assert_eq!(context.bar(true, true), Bar::Locator);
        context.mode = Mode::Creative;
        context.jump = None;
        assert_eq!(context.bar(true, true), Bar::Locator);
        context.locator.len = 0;
        assert_eq!(context.bar(true, true), Bar::None);
    }
}
