use ::client::contracts::{
    ConfirmedRevision, FAMILY_AUDIO_CUES, FAMILY_PLAYER_VIEW, FAMILY_SESSION, FAMILY_WORLD_UI,
    FamilyKey, FamilyOperation, ObservationKey, RecordHeader, SessionEpoch, SessionPhase,
};
use ::client::prediction::MiningFeedback;
use ::client::presentation::frame::{
    AudioCueCategory, AudioCueRecord, FamilyFrame, FamilyRecords, PlayerViewRecord,
    PresentationFrame, SessionRecord, WorldUiRecord,
};
use ::client::presentation::{
    CueId, CueProvenance, FinitePositive, FiniteUnit, MovementIntent, Pose, WorldUiView,
};
use domain::{BlockPos, MiningState, SurvivalState, SurvivalStateParts};

use super::synth::{
    AudioFrameTracker, POOL_2D_SIZE, SoundEffect, VoiceAllocator, linear_attenuation_gain,
    linear_to_db, pcm_to_le_bytes, synthesize_pcm,
};

fn epoch() -> SessionEpoch {
    SessionEpoch::try_new(1).unwrap()
}

fn header() -> RecordHeader {
    RecordHeader::try_new(
        epoch(),
        ConfirmedRevision::new(1),
        Some(1),
        FamilyOperation::Upsert,
    )
    .unwrap()
}

fn make_frame(
    frame_index: u64,
    feedback: MiningFeedback,
    health: u8,
    cues: Vec<AudioCueRecord>,
) -> PresentationFrame {
    let session = SessionRecord::try_new(header(), SessionPhase::Admitted, None, None).unwrap();
    let pose = Pose::try_new([4.0, 64.0, 4.0], 0.0, 0.0).unwrap();
    let view = PlayerViewRecord::try_new(
        header(),
        pose,
        Some(pose),
        None,
        MovementIntent::try_new(None, true).unwrap(),
        None,
        MiningState::Idle,
    )
    .unwrap()
    .with_mining_feedback(feedback)
    .unwrap();
    let survival = SurvivalState::try_new(SurvivalStateParts {
        health,
        oxygen: 300,
        hunger: 20,
        saturation_zero: false,
        armor_points: 0,
    })
    .unwrap();
    let world_ui = WorldUiRecord::try_new(header(), WorldUiView::Survival(survival)).unwrap();

    let mut families = vec![
        FamilyFrame::try_new(
            FamilyKey::try_new(FAMILY_SESSION).unwrap(),
            FamilyRecords::Session(vec![session]),
        )
        .unwrap(),
        FamilyFrame::try_new(
            FamilyKey::try_new(FAMILY_PLAYER_VIEW).unwrap(),
            FamilyRecords::PlayerView(vec![view]),
        )
        .unwrap(),
        FamilyFrame::try_new(
            FamilyKey::try_new(FAMILY_WORLD_UI).unwrap(),
            FamilyRecords::WorldUi(vec![world_ui]),
        )
        .unwrap(),
    ];
    if !cues.is_empty() {
        families.push(
            FamilyFrame::try_new(
                FamilyKey::try_new(FAMILY_AUDIO_CUES).unwrap(),
                FamilyRecords::AudioCues(cues),
            )
            .unwrap(),
        );
    }
    PresentationFrame::try_new(epoch(), ConfirmedRevision::new(1), frame_index, families).unwrap()
}

fn cue_record(cue_id: u16, pos: Option<[f64; 3]>) -> AudioCueRecord {
    AudioCueRecord::try_new(
        header(),
        CueId::try_new(cue_id).unwrap(),
        CueProvenance::Confirmed {
            observation: ObservationKey::try_new(epoch(), ConfirmedRevision::new(1), 1).unwrap(),
            authoritative_event_id: None,
        },
        AudioCueCategory::World,
        pos,
        FiniteUnit::try_new(0.8).unwrap(),
        FinitePositive::try_new(1.1).unwrap(),
    )
    .unwrap()
}

#[test]
fn procedural_pcm_waveforms_are_distinct_deterministic_and_audible_for_all_cues() {
    let mut rendered: Vec<(SoundEffect, Vec<i16>)> = Vec::new();
    for effect in SoundEffect::ALL {
        let pcm = synthesize_pcm(effect);
        assert!(pcm.len() >= 900, "{effect:?} clip too short");
        assert_eq!(pcm, synthesize_pcm(effect), "{effect:?} not deterministic");
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 1500, "{effect:?} clip too quiet: peak={peak}");
        let bytes = pcm_to_le_bytes(&pcm);
        assert_eq!(bytes.len(), pcm.len() * 2);
        rendered.push((effect, pcm));
    }

    for i in 0..rendered.len() {
        for j in (i + 1)..rendered.len() {
            assert_ne!(
                rendered[i].1, rendered[j].1,
                "{:?} and {:?} must have distinct waveforms",
                rendered[i].0, rendered[j].0
            );
        }
    }

    for cue_id in 0..=6 {
        assert!(SoundEffect::from_cue_id(cue_id).is_some());
    }
    assert!(SoundEffect::from_cue_id(7).is_none());
}

#[test]
fn voice_allocator_and_linear_attenuation_enforce_pool_and_distance_bounds() {
    let mut alloc = VoiceAllocator::<POOL_2D_SIZE>::default();
    let mut playing = [false; POOL_2D_SIZE];
    for expected in 0..POOL_2D_SIZE {
        let slot = alloc.allocate(playing);
        assert_eq!(slot, expected);
        playing[slot] = true;
    }
    // Pool full: steals oldest voice (slot 0), then slot 1.
    assert_eq!(alloc.allocate(playing), 0);
    assert_eq!(alloc.allocate(playing), 1);

    let full = linear_attenuation_gain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0, 32.0);
    let mid = linear_attenuation_gain([0.0, 0.0, 0.0], [16.0, 0.0, 0.0], 1.0, 32.0);
    let far = linear_attenuation_gain([0.0, 0.0, 0.0], [40.0, 0.0, 0.0], 1.0, 32.0);
    assert!((full - 1.0).abs() < 1e-5);
    assert!((mid - 0.5).abs() < 1e-5);
    assert_eq!(far, 0.0);
    assert!(linear_to_db(1.0).abs() < 1e-4);
    assert!(linear_to_db(0.0) <= -80.0);
}

#[test]
fn audio_frame_tracker_synthesizes_local_mining_break_and_damage_cues_without_duplicates() {
    let mut tracker = AudioFrameTracker::default();
    let f1 = make_frame(1, MiningFeedback::Idle, 20, vec![cue_record(0, None)]);
    let cmds1 = tracker.ingest_frame(&f1);
    assert_eq!(cmds1.len(), 1);
    assert_eq!(cmds1[0].effect, SoundEffect::UiClick);

    // Mining break + health drop produce local CueId(1) and CueId(3) alongside server cues.
    let target = BlockPos::new(5, 64, 6);
    let f2 = make_frame(
        2,
        MiningFeedback::Broken { target },
        17,
        vec![cue_record(6, Some([4.0, 64.0, 4.0]))],
    );
    let cmds2 = tracker.ingest_frame(&f2);
    let effects2: Vec<SoundEffect> = cmds2.iter().map(|c| c.effect).collect();
    assert_eq!(
        effects2,
        vec![
            SoundEffect::SnowStep,
            SoundEffect::MiningBreak,
            SoundEffect::DamageThud
        ]
    );
    assert_eq!(cmds2[1].position, Some([5.5, 64.5, 6.5]));
    assert_eq!(cmds2[2].position, None);

    // Persisting Broken on the same block and steady health must not re-fire local cues.
    let f3 = make_frame(3, MiningFeedback::Broken { target }, 17, vec![]);
    assert!(tracker.ingest_frame(&f3).is_empty());

    // Server-provided CueId(3) prevents duplicate local DamageThud when health drops again.
    let f4 = make_frame(4, MiningFeedback::Idle, 14, vec![cue_record(3, None)]);
    let cmds4 = tracker.ingest_frame(&f4);
    assert_eq!(cmds4.len(), 1);
    assert_eq!(cmds4[0].effect, SoundEffect::DamageThud);
}
