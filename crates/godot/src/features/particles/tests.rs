use ::client::contracts::{
    ConfirmedRevision, FAMILY_AUDIO_CUES, FAMILY_PLAYER_VIEW, FAMILY_SESSION, FamilyKey,
    FamilyOperation, ObservationKey, RecordHeader, SessionEpoch, SessionPhase,
};
use ::client::prediction::MiningFeedback;
use ::client::presentation::frame::{
    AudioCueCategory, AudioCueRecord, FamilyFrame, FamilyRecords, PlayerViewRecord,
    PresentationFrame, SessionRecord,
};
use ::client::presentation::{
    CueId, CueProvenance, FinitePositive, FiniteUnit, MovementIntent, Pose,
};
use domain::{BlockPos, MiningState};

use super::{
    BurstKind, DEBRIS_BURST_COUNT, MAX_PARTICLES, ParticlePool, SPARK_BURST_COUNT,
    SPLASH_BURST_COUNT,
};

fn epoch() -> SessionEpoch {
    SessionEpoch::try_new(1).unwrap()
}

fn header(op: FamilyOperation) -> RecordHeader {
    RecordHeader::try_new(epoch(), ConfirmedRevision::new(1), Some(1), op).unwrap()
}

fn admitted_session_family() -> FamilyFrame {
    let record = SessionRecord::try_new(
        header(FamilyOperation::Upsert),
        SessionPhase::Admitted,
        None,
        None,
    )
    .unwrap();
    FamilyFrame::try_new(
        FamilyKey::try_new(FAMILY_SESSION).unwrap(),
        FamilyRecords::Session(vec![record]),
    )
    .unwrap()
}

fn frame_with(
    frame_index: u64,
    feedback: MiningFeedback,
    cues: Vec<AudioCueRecord>,
) -> PresentationFrame {
    let pose = Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).unwrap();
    let view = PlayerViewRecord::try_new(
        header(FamilyOperation::Upsert),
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

    let mut families = vec![
        admitted_session_family(),
        FamilyFrame::try_new(
            FamilyKey::try_new(FAMILY_PLAYER_VIEW).unwrap(),
            FamilyRecords::PlayerView(vec![view]),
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

fn cue_record(cue_id: u16, position: Option<[f64; 3]>) -> AudioCueRecord {
    AudioCueRecord::try_new(
        header(FamilyOperation::Upsert),
        CueId::try_new(cue_id).unwrap(),
        CueProvenance::Confirmed {
            observation: ObservationKey::try_new(epoch(), ConfirmedRevision::new(1), 1).unwrap(),
            authoritative_event_id: None,
        },
        AudioCueCategory::World,
        position,
        FiniteUnit::try_new(1.0).unwrap(),
        FinitePositive::try_new(1.0).unwrap(),
    )
    .unwrap()
}

#[test]
fn particle_pool_spawns_from_frame_events_dedups_and_expires() {
    let mut pool = ParticlePool::default();
    let target = BlockPos::new(10, 65, -4);
    let f1 = frame_with(
        1,
        MiningFeedback::Broken { target },
        vec![
            cue_record(4, Some([2.0, 63.0, 3.0])),
            cue_record(5, Some([5.0, 65.0, 6.0])),
        ],
    );
    pool.ingest_frame(&f1);
    assert_eq!(
        pool.len(),
        DEBRIS_BURST_COUNT + SPLASH_BURST_COUNT + SPARK_BURST_COUNT
    );

    // Repeating the same frame or persisting the same Broken target must not re-spawn debris.
    pool.ingest_frame(&f1);
    assert_eq!(
        pool.len(),
        DEBRIS_BURST_COUNT + SPLASH_BURST_COUNT + SPARK_BURST_COUNT
    );
    let f2 = frame_with(2, MiningFeedback::Broken { target }, vec![]);
    pool.ingest_frame(&f2);
    assert_eq!(
        pool.len(),
        DEBRIS_BURST_COUNT + SPLASH_BURST_COUNT + SPARK_BURST_COUNT
    );

    let initial_y = pool.particles()[0].position[1];
    pool.step(0.05);
    assert_ne!(pool.particles()[0].position[1], initial_y);

    for _ in 0..30 {
        pool.step(0.05);
    }
    assert_eq!(pool.len(), 0);
}

#[test]
fn particle_pool_enforces_fixed_capacity_ceiling() {
    let mut pool = ParticlePool::default();
    for i in 0..40 {
        pool.spawn_burst(BurstKind::BlockDebris, [i as f32, 64.0, 0.0]);
        assert!(pool.len() <= MAX_PARTICLES);
    }
    assert_eq!(pool.len(), MAX_PARTICLES);
}
