use ::client::contracts::{
    ConfirmedRevision, FamilyOperation, ObservationKey, RecordHeader, SessionEpoch,
};
use ::client::presentation::frame::{DiagnosticRecord, PlayerViewRecord};
use ::client::presentation::{
    BoundedText, ErrorClassCounters, MovementIntent, Pose, ProducerIdentity, PromptView,
    QueueCounters, TaskView, TextKind,
};
use domain::{
    ActiveMining, ActiveMiningParts, BiomeId, BlockPos, CommandText, CompanionId, CompanionName,
    CompanionSpeaker, MiningState, PlayerPose, Season, TaskFailure, TaskState, Weather, WorldState,
    WorldStateParts,
};

use super::death::{DeathState, death_disconnect_rect};
use super::debug_f3::{
    DebugSnapshot, TerrainDebugStats, build_columns, cardinal_from_yaw_degrees, wrap_degrees,
};
use super::pause::{PauseAction, hit_test_pause, pause_buttons};
use super::prompt_task::{PromptTaskState, TERMINAL_TASK_LINGER_SECS};

fn header() -> RecordHeader {
    RecordHeader::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(12),
        Some(12),
        FamilyOperation::Upsert,
    )
    .unwrap()
}

fn companion(name: &str) -> CompanionSpeaker {
    let mut raw = [0u8; 16];
    raw[6] = 0x40;
    raw[8] = 0x80;
    raw[15] = 9;
    CompanionSpeaker::new(
        CompanionId::try_from_bytes(raw).unwrap(),
        CompanionName::try_from_canonical(name.to_string()).unwrap(),
    )
}

#[test]
fn pause_buttons_center_and_hit_test_without_overlap() {
    use crate::hud::model::Indicator;
    use crate::hud::settings::HudSettings;

    let settings = HudSettings {
        gui_scale: 2,
        indicator: Indicator::Bar,
    };
    let buttons = pause_buttons(1280.0, 720.0, settings);
    assert_eq!(buttons[0].action, PauseAction::Resume);
    assert_eq!(buttons[1].action, PauseAction::HudScale);
    assert_eq!(buttons[1].label, "HUD Scale: 2");
    assert_eq!(buttons[2].action, PauseAction::AttackIndicator);
    assert_eq!(buttons[2].label, "Attack Indicator: Hotbar");
    assert_eq!(buttons[3].action, PauseAction::TexturePacks);
    assert_eq!(buttons[4].action, PauseAction::Disconnect);
    assert_eq!(buttons[5].action, PauseAction::Quit);
    for (i, btn) in buttons.iter().enumerate() {
        let cx = btn.x + btn.w * 0.5;
        let cy = btn.y + btn.h * 0.5;
        assert_eq!(hit_test_pause(1280.0, 720.0, cx, cy), Some(btn.action));
        if i + 1 < buttons.len() {
            assert!(btn.y + btn.h < buttons[i + 1].y);
        }
    }
    assert_eq!(hit_test_pause(1280.0, 720.0, 10.0, 10.0), None);
}

#[test]
fn death_state_tracks_mortality_edges_and_button_bounds() {
    let mut death = DeathState::default();
    assert!(death.alive());
    death.on_survival_health(20);
    assert_eq!(death.take_pending_sync(), None);

    death.on_survival_health(0);
    assert!(!death.alive());
    assert_eq!(death.take_pending_sync(), Some(false));
    death.on_survival_health(0);
    assert_eq!(death.take_pending_sync(), None);

    death.on_survival_health(20);
    assert!(death.alive());
    assert_eq!(death.take_pending_sync(), Some(true));

    let btn = death_disconnect_rect(1280.0, 720.0);
    assert!(btn.contains(btn.x + btn.w * 0.5, btn.y + btn.h * 0.5));
    assert!(!btn.contains(0.0, 0.0));
}

#[test]
fn debug_f3_formats_left_and_right_groups_with_negative_chunk_coords() {
    let mut snap = DebugSnapshot {
        frame_index: 42,
        confirmed_revision: 12,
        ..DebugSnapshot::default()
    };
    snap.record_delta(1.0 / 60.0);
    assert!((snap.fps - 60.0).abs() < 0.1);

    let mining = MiningState::Active(
        ActiveMining::try_new(ActiveMiningParts {
            target: BlockPos::new(-3, 64, 5),
            progress: 0.5,
            harvestable: true,
        })
        .unwrap(),
    );
    let pv = PlayerViewRecord::try_new(
        header(),
        Pose::try_new([-1.25, 64.5, 17.75], std::f64::consts::FRAC_PI_2, -0.25).unwrap(),
        None,
        None,
        MovementIntent::try_new(None, true).unwrap(),
        None,
        mining,
    )
    .unwrap()
    .with_pose(PlayerPose::Crouching);
    snap.apply_player_view(&pv);

    snap.world = Some(
        WorldState::try_new(WorldStateParts {
            day_phase_offset: 6000,
            world_time_ticks: 30_000,
            weather: Weather::Rain,
            season: Season::Autumn,
            season_progress: 55,
            temperature: 14,
        })
        .unwrap(),
    );
    snap.terrain = Some(TerrainDebugStats {
        live_sections: 18,
        pending_uploads: 2,
        deferred_pending: 1,
        uploads_applied: 40,
        uploads_discarded: 3,
        uploads_failed: 0,
        upserts_submitted: 5,
    });
    let diag = DiagnosticRecord::try_new(
        header(),
        ProducerIdentity::try_new([1u8; 20], [2u8; 32]).unwrap(),
        42,
        QueueCounters::try_new(1, 2, 3, 4, 5, 6, 7).unwrap(),
        ErrorClassCounters::try_new(0, 1, 2, 0, 0, 0).unwrap(),
    )
    .unwrap();
    snap.apply_diagnostics(&diag);

    let (left, right) = build_columns(&snap);
    assert_eq!(left.len(), 4);
    assert_eq!(right.len(), 2);

    let pos_group = &left[1];
    assert_eq!(pos_group.title, "Position");
    assert_eq!(pos_group.rows[1].1, "-2 64 17");
    assert_eq!(pos_group.rows[2].1, "-1 1 [14 01]");
    assert!(pos_group.rows[3].1.starts_with("west (90.0 /"));

    let player_group = &left[2];
    assert_eq!(player_group.rows[0].1, "Crouching");
    assert_eq!(player_group.rows[1].1, "true");
    assert_eq!(player_group.rows[2].1, "-3 64 5 (50%)");

    let world_group = &left[3];
    assert_eq!(world_group.rows.len(), 4);
    assert_eq!(world_group.rows[0].1, "30000 (day 1, 6000)");
    assert_eq!(world_group.rows[1].1, "Rain");
    assert_eq!(world_group.rows[2].1, "Autumn (55%)");
    assert_eq!(world_group.rows[3].1, "14 C");

    let pv_with_biome = pv.with_biome(Some(BiomeId::BIRCH_FOREST));
    snap.apply_player_view(&pv_with_biome);
    let (left_with_biome, _) = build_columns(&snap);
    let world_with_biome = &left_with_biome[3];
    assert_eq!(world_with_biome.rows.len(), 5);
    assert_eq!(
        world_with_biome.rows[4],
        ("Biome".to_string(), "Birch Forest".to_string())
    );

    let terrain_group = &right[0];
    assert_eq!(terrain_group.rows[0].1, "18");
    assert_eq!(terrain_group.rows[1].1, "2 (+1 deferred)");
    assert_eq!(terrain_group.rows[2].1, "40 ok / 3 drop / 0 err");

    let diag_group = &right[1];
    assert_eq!(diag_group.rows[0].1, "in:1 rx:2 tx:4 jrn:6 prep:7");
    assert_eq!(
        diag_group.rows[1].1,
        "inv:0 cap:1 stale:2 disc:0 io:0 int:0"
    );

    assert_eq!(cardinal_from_yaw_degrees(wrap_degrees(180.0)), "north");
    assert_eq!(cardinal_from_yaw_degrees(wrap_degrees(-90.0)), "east");
}

#[test]
fn prompt_and_task_state_shows_clears_and_expires_terminal_tasks() {
    let mut state = PromptTaskState::default();
    let label = BoundedText::try_new("Chest".to_string(), TextKind::Target).unwrap();
    let prompt = PromptView::try_new(BlockPos::new(1, 64, 2), label).unwrap();
    assert!(state.set_prompt(Some(&prompt)));
    assert_eq!(state.prompt(), Some("Chest"));
    assert!(!state.set_prompt(Some(&prompt)));
    assert!(state.set_prompt(None));
    assert_eq!(state.prompt(), None);

    let obs = ObservationKey::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(1),
        1,
    )
    .unwrap();
    let cmd = CommandText::try_from_canonical("chop oak".to_string()).unwrap();
    let active =
        TaskView::try_new(obs, companion("Nova"), cmd.clone(), TaskState::Progress).unwrap();
    assert!(state.on_task(&active));
    assert_eq!(
        state.task().unwrap().summary(),
        "Nova: chop oak · In progress"
    );
    assert!(!state.tick(30.0));
    assert!(state.task().is_some());

    let failed = TaskView::try_new(
        obs,
        companion("Nova"),
        cmd,
        TaskState::Failed(TaskFailure::PathUnreachable),
    )
    .unwrap();
    assert!(state.on_task(&failed));
    assert_eq!(
        state.task().unwrap().summary(),
        "Nova: chop oak · Path unreachable"
    );
    assert!(!state.tick(TERMINAL_TASK_LINGER_SECS - 0.5));
    assert!(state.task().is_some());
    assert!(state.tick(1.0));
    assert!(state.task().is_none());
}
