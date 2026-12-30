use ::client::presentation::frame::{DiagnosticRecord, PlayerViewRecord};
use ::client::presentation::{ErrorClassCounters, QueueCounters};
use domain::{BiomeId, MiningState, PlayerPose, Season, Weather, WorldState};
use godot::classes::{Control, Font};
use godot::prelude::*;

use crate::terrain_bridge::RustTerrainReport;

const FONT_SIZE: i32 = 13;
const ROW_H: f32 = 17.0;
const GROUP_GAP: f32 = 8.0;
const MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerrainDebugStats {
    pub live_sections: usize,
    pub pending_uploads: usize,
    pub deferred_pending: usize,
    pub uploads_applied: usize,
    pub uploads_discarded: usize,
    pub uploads_failed: usize,
    pub upserts_submitted: usize,
}

impl TerrainDebugStats {
    pub(crate) fn from_report(report: &RustTerrainReport) -> Self {
        Self {
            live_sections: report.live_sections,
            pending_uploads: report.pending_uploads,
            deferred_pending: report.ingest.deferred_pending,
            uploads_applied: report.uploads.uploads_applied,
            uploads_discarded: report.uploads.uploads_discarded,
            uploads_failed: report.uploads.uploads_failed,
            upserts_submitted: report.ingest.upserts_submitted,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DebugSnapshot {
    pub fps: f32,
    pub frame_index: u64,
    pub confirmed_revision: u64,
    pub position: Option<[f64; 3]>,
    pub yaw: f64,
    pub pitch: f64,
    pub pose: PlayerPose,
    pub on_ground: bool,
    pub mining: Option<MiningState>,
    pub world: Option<WorldState>,
    pub biome: Option<BiomeId>,
    pub terrain: Option<TerrainDebugStats>,
    pub diagnostics: Option<(QueueCounters, ErrorClassCounters)>,
}

impl DebugSnapshot {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn record_delta(&mut self, delta_secs: f32) {
        if !delta_secs.is_finite() || delta_secs <= 0.0 {
            return;
        }
        let instant_fps = (1.0 / delta_secs).min(999.0);
        if self.fps <= 0.0 {
            self.fps = instant_fps;
        } else {
            self.fps = self.fps * 0.9 + instant_fps * 0.1;
        }
    }

    pub(crate) fn apply_player_view(&mut self, record: &PlayerViewRecord) {
        let pose = record.predicted_pose().unwrap_or(record.confirmed_pose());
        self.position = Some(pose.position());
        self.yaw = pose.yaw();
        self.pitch = pose.pitch();
        self.pose = record.pose();
        self.on_ground = record.movement().on_ground();
        self.mining = Some(*record.mining());
        self.biome = record.biome();
    }

    pub(crate) fn apply_diagnostics(&mut self, record: &DiagnosticRecord) {
        self.diagnostics = Some((*record.queue_high_water(), *record.rejected()));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DebugGroup {
    pub title: &'static str,
    pub accent_rgb: u32,
    pub rows: Vec<(String, String)>,
}

pub(crate) fn wrap_degrees(degrees: f64) -> f64 {
    let wrapped = degrees % 360.0;
    if wrapped >= 180.0 {
        wrapped - 360.0
    } else if wrapped < -180.0 {
        wrapped + 360.0
    } else {
        wrapped
    }
}

pub(crate) fn cardinal_from_yaw_degrees(yaw_deg: f64) -> &'static str {
    match ((yaw_deg / 90.0 + 0.5).floor() as i32) & 3 {
        0 => "south",
        1 => "west",
        2 => "north",
        _ => "east",
    }
}

fn pose_label(pose: PlayerPose) -> &'static str {
    match pose {
        PlayerPose::Standing => "Standing",
        PlayerPose::Crouching => "Crouching",
        PlayerPose::Swimming => "Swimming",
    }
}

fn mining_label(mining: MiningState) -> String {
    match mining {
        MiningState::Idle => "Idle".to_string(),
        MiningState::Cooldown(ticks) => format!("Cooldown ({ticks}t)"),
        MiningState::Active(active) => {
            let p = active.target();
            let pct = (active.progress() * 100.0).round() as i32;
            format!("{} {} {} ({pct}%)", p.x(), p.y(), p.z())
        }
    }
}

fn weather_label(weather: Weather) -> &'static str {
    match weather {
        Weather::Clear => "Clear",
        Weather::Rain => "Rain",
        Weather::Thunder => "Thunder",
    }
}

fn season_label(season: Season) -> &'static str {
    match season {
        Season::Spring => "Spring",
        Season::Summer => "Summer",
        Season::Autumn => "Autumn",
        Season::Winter => "Winter",
    }
}

pub(crate) fn build_columns(snapshot: &DebugSnapshot) -> (Vec<DebugGroup>, Vec<DebugGroup>) {
    let mut left = Vec::with_capacity(4);
    left.push(DebugGroup {
        title: "Frame",
        accent_rgb: 0x8ec5fc,
        rows: vec![
            ("FPS".to_string(), format!("{:.0}", snapshot.fps.round())),
            (
                "Frame".to_string(),
                format!(
                    "{} (rev {})",
                    snapshot.frame_index, snapshot.confirmed_revision
                ),
            ),
        ],
    });

    if let Some([x, y, z]) = snapshot.position {
        let bx = x.floor() as i32;
        let by = y.floor() as i32;
        let bz = z.floor() as i32;
        let cx = bx.div_euclid(16);
        let cz = bz.div_euclid(16);
        let rx = bx.rem_euclid(16);
        let rz = bz.rem_euclid(16);
        let yaw_deg = wrap_degrees(snapshot.yaw.to_degrees());
        let pitch_deg = wrap_degrees(snapshot.pitch.to_degrees());
        let cardinal = cardinal_from_yaw_degrees(yaw_deg);
        left.push(DebugGroup {
            title: "Position",
            accent_rgb: 0xffffff,
            rows: vec![
                ("XYZ".to_string(), format!("{x:.3} / {y:.3} / {z:.3}")),
                ("Block".to_string(), format!("{bx} {by} {bz}")),
                ("Chunk".to_string(), format!("{cx} {cz} [{rx:02} {rz:02}]")),
                (
                    "Facing".to_string(),
                    format!("{cardinal} ({yaw_deg:.1} / {pitch_deg:.1})"),
                ),
            ],
        });
    }

    let mut player_rows = vec![
        ("Pose".to_string(), pose_label(snapshot.pose).to_string()),
        (
            "Ground".to_string(),
            if snapshot.on_ground { "true" } else { "false" }.to_string(),
        ),
    ];
    if let Some(mining) = snapshot.mining {
        player_rows.push(("Mining".to_string(), mining_label(mining)));
    }
    left.push(DebugGroup {
        title: "Player",
        accent_rgb: 0x64e6d8,
        rows: player_rows,
    });

    if let Some(world) = snapshot.world {
        let day = world.world_time_ticks() / 24_000;
        let phase = world.day_phase_offset();
        let mut world_rows = vec![
            (
                "Time".to_string(),
                format!("{} (day {day}, {phase})", world.world_time_ticks()),
            ),
            (
                "Weather".to_string(),
                weather_label(world.weather()).to_string(),
            ),
            (
                "Season".to_string(),
                format!(
                    "{} ({}%)",
                    season_label(world.season()),
                    world.season_progress()
                ),
            ),
            ("Temp".to_string(), format!("{} C", world.temperature())),
        ];
        if let Some(biome) = snapshot.biome {
            world_rows.push(("Biome".to_string(), biome.display_name().to_string()));
        }
        left.push(DebugGroup {
            title: "World",
            accent_rgb: 0xffc857,
            rows: world_rows,
        });
    }

    let mut right = Vec::with_capacity(2);
    if let Some(terrain) = snapshot.terrain {
        let pending_text = if terrain.deferred_pending > 0 {
            format!(
                "{} (+{} deferred)",
                terrain.pending_uploads, terrain.deferred_pending
            )
        } else {
            terrain.pending_uploads.to_string()
        };
        right.push(DebugGroup {
            title: "Terrain",
            accent_rgb: 0xf0b0f0,
            rows: vec![
                ("Sections".to_string(), terrain.live_sections.to_string()),
                ("Pending".to_string(), pending_text),
                (
                    "Uploads".to_string(),
                    format!(
                        "{} ok / {} drop / {} err",
                        terrain.uploads_applied, terrain.uploads_discarded, terrain.uploads_failed
                    ),
                ),
                ("Upserts".to_string(), terrain.upserts_submitted.to_string()),
            ],
        });
    }

    if let Some((queues, rejected)) = snapshot.diagnostics {
        right.push(DebugGroup {
            title: "Diagnostics",
            accent_rgb: 0xff9b00,
            rows: vec![
                (
                    "Queues".to_string(),
                    format!(
                        "in:{} rx:{} tx:{} jrn:{} prep:{}",
                        queues.input(),
                        queues.inbound_records(),
                        queues.outbound_records(),
                        queues.journal(),
                        queues.preparation()
                    ),
                ),
                (
                    "Rejected".to_string(),
                    format!(
                        "inv:{} cap:{} stale:{} disc:{} io:{} int:{}",
                        rejected.invalid(),
                        rejected.capacity(),
                        rejected.stale(),
                        rejected.disconnected(),
                        rejected.io(),
                        rejected.internal()
                    ),
                ),
            ],
        });
    }

    (left, right)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, y), Vector2::new(w, h))
}

fn tint(rgba: u32) -> Color {
    let [r, g, b, a] = rgba.to_be_bytes();
    Color::from_rgba8(r, g, b, a)
}

fn tint_rgb(rgb: u32) -> Color {
    Color::from_rgba8(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
        255,
    )
}

pub(crate) fn draw_debug_overlay(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    viewport: Vector2,
    snapshot: &DebugSnapshot,
) {
    let (left_groups, right_groups) = build_columns(snapshot);
    draw_column(canvas, font, viewport, &left_groups, false);
    draw_column(canvas, font, viewport, &right_groups, true);
}

fn draw_column(
    canvas: &mut Gd<Control>,
    font: &Gd<Font>,
    viewport: Vector2,
    groups: &[DebugGroup],
    align_right: bool,
) {
    let ascent = font.get_ascent_ex().font_size(FONT_SIZE).done();
    let text_pad_y =
        ((ROW_H - font.get_height_ex().font_size(FONT_SIZE).done()) * 0.5).max(1.0) + ascent;
    let mut y = MARGIN;

    for group in groups {
        if y + ROW_H * 2.0 > viewport.y - MARGIN {
            break;
        }
        let mut max_key_w: f32 = 0.0;
        let mut max_val_w: f32 = 0.0;
        for (key, value) in &group.rows {
            let kw = font
                .get_string_size_ex(&format!("{key}:"))
                .font_size(FONT_SIZE)
                .done()
                .x;
            let vw = font.get_string_size_ex(value).font_size(FONT_SIZE).done().x;
            max_key_w = max_key_w.max(kw);
            max_val_w = max_val_w.max(vw);
        }
        let title_w = font
            .get_string_size_ex(group.title)
            .font_size(FONT_SIZE)
            .done()
            .x;
        let inner_w = (max_key_w + 8.0 + max_val_w).max(title_w) + 12.0;
        let box_w = inner_w.min(viewport.x * 0.46);
        let body_h = group.rows.len() as f32 * ROW_H + 4.0;
        let total_h = ROW_H + body_h;
        let x = if align_right {
            (viewport.x - MARGIN - box_w).floor()
        } else {
            MARGIN
        };

        canvas.draw_rect(rect(x, y, box_w, ROW_H), tint(0x222630b8));
        canvas.draw_rect(rect(x, y + ROW_H, box_w, body_h), tint(0x161922a6));
        let accent_x = if align_right { x + box_w - 2.0 } else { x };
        canvas.draw_rect(rect(accent_x, y, 2.0, total_h), tint_rgb(group.accent_rgb));

        canvas
            .draw_string_ex(font, Vector2::new(x + 7.0, y + text_pad_y), group.title)
            .font_size(FONT_SIZE)
            .modulate(Color::WHITE)
            .done();

        let mut row_y = y + ROW_H + 2.0;
        for (key, value) in &group.rows {
            let key_label = format!("{key}:");
            let kw = font
                .get_string_size_ex(&key_label)
                .font_size(FONT_SIZE)
                .done()
                .x;
            let key_x = x + 6.0 + (max_key_w - kw);
            let val_x = x + 6.0 + max_key_w + 8.0;
            canvas
                .draw_string_ex(font, Vector2::new(key_x, row_y + text_pad_y), &key_label)
                .font_size(FONT_SIZE)
                .modulate(tint(0xc4cad8ff))
                .done();
            canvas
                .draw_string_ex(font, Vector2::new(val_x, row_y + text_pad_y), value)
                .font_size(FONT_SIZE)
                .modulate(Color::WHITE)
                .done();
            row_y += ROW_H;
        }
        y += total_h + GROUP_GAP;
    }
}
