use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::attack::LiveAttackState;
use super::model::{Effects, Hud, Indicator, Survival};
use super::paint::meters::HeartKind;
use super::settings::{
    HudSettings, HudSettingsSaver, format_settings, load_settings, parse_settings, save_settings,
    settings_path,
};
use super::{LiveHudExtras, apply_live_patch};
use domain::items::ITEM_IRON_SWORD;

#[derive(Default)]
pub(crate) struct HudModelHarness {
    view: Hud,
    effects: Effects,
}

impl HudModelHarness {
    pub(crate) fn apply(
        &mut self,
        inventory: Option<Option<super::model::Hotbar>>,
        survival: Option<Option<Survival>>,
        extras: Option<LiveHudExtras>,
    ) -> Result<Option<(f32, f32)>, ()> {
        let next = apply_live_patch(self.view.clone(), inventory, survival, extras).ok_or(())?;
        let pop = if self.view != next {
            let pop = self.effects.transition(&self.view, &next);
            self.view = next;
            pop.map(|sound| (sound.volume, sound.pitch))
        } else {
            None
        };
        Ok(pop)
    }

    pub(crate) fn live_extras(&self) -> LiveHudExtras {
        LiveHudExtras {
            third_person: self.view.extras.third_person,
            hide_hud: self.view.extras.hide_hud,
            underwater: self.view.extras.underwater,
            attack: self.view.extras.attack,
            attack_delay: self.view.extras.attack_delay,
            living_target: self.view.extras.living_target,
            indicator: self.view.extras.indicator,
            gui_scale: self.view.extras.gui_scale,
            frozen: self.view.vitals.heart == HeartKind::Frozen,
        }
    }

    pub(crate) fn effects_active(&self) -> bool {
        self.effects.active()
    }
}

pub(crate) fn test_survival(oxygen: u16) -> Survival {
    Survival {
        health: 20,
        hunger: 20,
        oxygen,
        armor: 0,
        saturation_zero: false,
    }
}

fn temp_dir(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mornlea-hud-settings-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn live_patch_applies_attack_frozen_indicator_scale_and_rejects_bad_survival() {
    let mut hud = HudModelHarness::default();
    let (attack, attack_delay) = LiveAttackState::indicator_for(6, ITEM_IRON_SWORD);
    let live = LiveHudExtras {
        underwater: true,
        attack,
        attack_delay,
        living_target: true,
        indicator: Indicator::Bar,
        gui_scale: 3,
        frozen: true,
        ..Default::default()
    };
    assert_eq!(
        hud.apply(None, Some(Some(test_survival(300))), None),
        Ok(None)
    );
    assert!(
        hud.apply(None, Some(Some(test_survival(271))), Some(live))
            .unwrap()
            .is_some()
    );
    assert!(
        hud.apply(
            None,
            Some(Some(test_survival(301))),
            Some(LiveHudExtras::default())
        )
        .is_err()
    );
    assert_eq!(hud.live_extras(), live);

    let thawed = LiveHudExtras {
        frozen: false,
        ..live
    };
    assert_eq!(hud.apply(None, None, Some(thawed)), Ok(None));
    assert_eq!(hud.live_extras(), thawed);
}

#[test]
fn hud_settings_cycles_labels_json_validation_and_persistence_round_trip() {
    let mut settings = HudSettings::default();
    assert_eq!(settings.gui_scale, 0);
    assert_eq!(settings.indicator, Indicator::Crosshair);
    assert_eq!(settings.gui_scale_label(), "HUD Scale: Auto");
    assert_eq!(settings.indicator_label(), "Attack Indicator: Crosshair");

    let expected_scales = [
        (1, "HUD Scale: 1"),
        (2, "HUD Scale: 2"),
        (3, "HUD Scale: 3"),
        (4, "HUD Scale: 4"),
        (0, "HUD Scale: Auto"),
    ];
    for (scale, label) in expected_scales {
        settings.cycle_gui_scale();
        assert_eq!(settings.gui_scale, scale);
        assert_eq!(settings.gui_scale_label(), label);
    }

    let expected_indicators = [
        (Indicator::Bar, "Attack Indicator: Hotbar"),
        (Indicator::Off, "Attack Indicator: Off"),
        (Indicator::Crosshair, "Attack Indicator: Crosshair"),
    ];
    for (indicator, label) in expected_indicators {
        settings.cycle_indicator();
        assert_eq!(settings.indicator, indicator);
        assert_eq!(settings.indicator_label(), label);
    }

    let custom = HudSettings {
        gui_scale: 3,
        indicator: Indicator::Bar,
    };
    assert_eq!(parse_settings(&format_settings(custom)), Some(custom));
    assert_eq!(
        parse_settings(
            "{\n  \"extra\": [1, true, {\"nested\": \"ok\"}],\n  \"attack_indicator\": \"off\",\n  \"gui_scale\": 4\n}"
        ),
        Some(HudSettings {
            gui_scale: 4,
            indicator: Indicator::Off,
        })
    );
    assert_eq!(
        parse_settings("{\"gui_scale\": 2}"),
        Some(HudSettings {
            gui_scale: 2,
            indicator: Indicator::Crosshair,
        })
    );
    for invalid in [
        "",
        "not json",
        "[]",
        "{\"gui_scale\": 5}",
        "{\"gui_scale\": -1}",
        "{\"gui_scale\": \"2\"}",
        "{\"attack_indicator\": \"unknown\"}",
        "{\"gui_scale\": 1, \"gui_scale\": 2}",
        "{\"gui_scale\": 1} trailing",
    ] {
        assert_eq!(parse_settings(invalid), None, "must reject {invalid:?}");
    }

    let dir = temp_dir("roundtrip");
    assert_eq!(load_settings(&dir), HudSettings::default());
    save_settings(&dir, custom).unwrap();
    assert_eq!(load_settings(&dir), custom);

    fs::write(settings_path(&dir), b"{broken").unwrap();
    assert_eq!(load_settings(&dir), HudSettings::default());

    let saver = HudSettingsSaver::spawn_with_error_handler(|err| panic!("save failed: {err}"));
    for scale in 1..=4 {
        assert!(saver.enqueue(
            dir.clone(),
            HudSettings {
                gui_scale: scale,
                indicator: Indicator::Off,
            }
        ));
    }
    drop(saver);
    assert_eq!(
        load_settings(&dir),
        HudSettings {
            gui_scale: 4,
            indicator: Indicator::Off,
        }
    );

    super::settings::start_saved_settings(dir.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !super::settings::poll() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        super::settings::current(),
        HudSettings {
            gui_scale: 4,
            indicator: Indicator::Off,
        }
    );
    assert_eq!(super::settings::cycle_gui_scale().gui_scale, 0);
    assert_eq!(
        super::settings::cycle_indicator().indicator,
        Indicator::Crosshair
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hotbar_populates_selected_item_name_and_clears_for_empty_slot() {
    use crate::features::hud_bar::hotbar_from_inventory;
    use crate::hud::model::Label as HudLabel;
    use domain::items::{HOTBAR_SLOTS, ItemStack};
    use domain::{HotbarSlot, InventoryState, InventoryStateParts, items};

    let mut hotbar = [ItemStack::EMPTY; HOTBAR_SLOTS];
    hotbar[0] = ItemStack::try_new(items::ITEM_STONE, 4, 0).unwrap();
    for (sel, want) in [(0, HudLabel::from_str("Stone")), (1, None)] {
        let state = InventoryState::try_new(InventoryStateParts {
            selected: HotbarSlot::new(sel).unwrap(),
            hotbar: hotbar.clone(),
            backpack: [ItemStack::EMPTY; items::BACKPACK_SLOTS],
            armor: [ItemStack::EMPTY; items::ARMOR_SLOTS],
            carried: ItemStack::EMPTY,
        })
        .unwrap();
        assert!(hotbar_from_inventory(&state).unwrap().selected_name == want);
    }
}

#[test]
fn underwater_tracker_tracks_dive_drowning_refill_partial_dive_and_reset() {
    use crate::hud::UnderwaterTracker;
    use domain::survival::MAX_AIR_SUPPLY;

    let max_air = MAX_AIR_SUPPLY as u16;
    let mut t = UnderwaterTracker::default();
    assert!(!t.is_underwater() && !t.observe(max_air));
    assert!((0..max_air).rev().all(|ox| t.observe(ox)));
    assert!((0..4).all(|_| t.observe(0)));
    assert!((4..=max_air).step_by(4).all(|ox| !t.observe(ox)));
    assert!([299, 250, 250].into_iter().all(|ox| t.observe(ox)));
    assert!(!t.observe(254) && t.observe(253));
    t.reset();
    assert!(!t.is_underwater() && !t.observe(250));
    assert!(t.observe(0));
}

#[test]
fn live_extras_transitions_update_hud_model_with_underwater_tracker() {
    use crate::hud::UnderwaterTracker;

    let (mut t, mut hud) = (UnderwaterTracker::default(), HudModelHarness::default());
    for (ox, third_person, hide_hud, pop, uw, active) in [
        (Some(300), false, false, false, false, false),
        (Some(271), false, false, true, true, false),
        (None, true, false, false, true, false),
        (Some(0), true, false, false, true, true),
        (None, true, true, false, true, false),
        (Some(4), false, false, false, false, false),
    ] {
        let underwater = ox.map_or(t.is_underwater(), |o| t.observe(o));
        let s = ox.map(|o| Some(test_survival(o)));
        let live = LiveHudExtras {
            third_person,
            hide_hud,
            underwater,
            ..Default::default()
        };
        assert_eq!(underwater, uw);
        assert_eq!(hud.apply(None, s, Some(live)).unwrap().is_some(), pop);
        assert_eq!(hud.live_extras(), live);
        assert_eq!(hud.effects_active(), active);
    }
}
