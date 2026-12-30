use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ::client::{
    ClientError, ConfirmedRevision, FamilyFrame, FamilyOperation, FamilyRecords, LightSummary,
    PreparedGeometry, PreparedResourceKey, PresentationFrame, RecordHeader, SectionKey,
    SessionEpoch, SessionPhase, SessionRecord, TerrainKey, TerrainMaterial, TerrainRecord,
    TerrainVisibility,
};
use domain::{ChunkPos, Dimension};

use super::{BridgeTerrain, TerrainInputs};
use crate::abi::boundary::CoreTokenValue;
use crate::mesh_worker::MeshWorker;
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::render_script::ScriptedBackend;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

fn inputs() -> TerrainInputs {
    TerrainInputs {
        opaque: "res://test/opaque.tres".into(),
        cutout: "res://test/cutout.tres".into(),
        water: "res://test/water.tres".into(),
        scenario: "/root/TerrainNear".into(),
    }
}

fn assembled() -> (BridgeTerrain, ScriptedBackend) {
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    (BridgeTerrain::assemble(stage, inputs()), script)
}

fn owner() -> CoreTokenValue {
    CoreTokenValue::new(1, 1).unwrap()
}

fn header(operation: FamilyOperation) -> RecordHeader {
    RecordHeader::try_new(
        SessionEpoch::try_new(1).unwrap(),
        ConfirmedRevision::new(1),
        None,
        operation,
    )
    .unwrap()
}

fn change(x: i32, operation: FamilyOperation) -> TerrainRecord {
    let header = header(operation);
    let dimension = Dimension::OVERWORLD;
    let key = TerrainKey::Section(SectionKey::try_new(ChunkPos::new(x, -2), 8).unwrap());
    let resource = (operation == FamilyOperation::Upsert)
        .then(|| PreparedResourceKey::try_new(header.epoch(), dimension, key, 1, 1, 1).unwrap());
    TerrainRecord::try_new(
        header,
        dimension,
        key,
        1,
        1,
        TerrainMaterial::Opaque,
        TerrainVisibility::Near,
        LightSummary::try_new(15, 0).unwrap(),
        resource,
    )
    .unwrap()
}

fn frame(index: u64, changes: Vec<TerrainRecord>) -> PresentationFrame {
    publication(1, index, SessionPhase::Admitted, changes)
}

fn publication(
    epoch: u64,
    index: u64,
    phase: SessionPhase,
    changes: Vec<TerrainRecord>,
) -> PresentationFrame {
    let header = RecordHeader::try_new(
        SessionEpoch::try_new(epoch).unwrap(),
        ConfirmedRevision::new(1),
        None,
        FamilyOperation::Upsert,
    )
    .unwrap();
    let status = SessionRecord::try_new(header, phase, None, None).unwrap();
    let families = [
        FamilyRecords::Session(vec![status]),
        FamilyRecords::Terrain(changes),
    ]
    .into_iter()
    .map(|records| FamilyFrame::try_new(records.key(), records).unwrap())
    .collect();
    PresentationFrame::try_new(header.epoch(), header.revision(), index, families).unwrap()
}

fn mesh(_: &PreparedResourceKey) -> Result<Arc<PreparedGeometry>, ClientError> {
    Ok(Arc::new(PreparedGeometry::Near(vec![Default::default()])))
}

fn wait_for_upload(terrain: &mut BridgeTerrain, mut index: u64) -> u64 {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while terrain.facts().live_sections == 0 {
        assert!(Instant::now() < deadline);
        thread::sleep(POLL_STEP);
        index += 1;
        let report = terrain
            .present(owner(), &frame(index, vec![]), mesh)
            .unwrap();
        assert_eq!(report.uploads.uploads_failed, 0);
    }
    index
}

#[test]
fn empty_sections_do_not_defer_a_real_drop() {
    let (mut terrain, script) = assembled();
    let initial = frame(1, vec![change(1, FamilyOperation::Upsert)]);
    terrain.present(owner(), &initial, mesh).unwrap();
    let index = wait_for_upload(&mut terrain, 1);
    let empty = (-100..=1)
        .map(|x| change(x, FamilyOperation::Upsert))
        .collect();
    let report = terrain
        .present(owner(), &frame(index + 1, empty), |_| {
            Ok(Arc::new(PreparedGeometry::Near(Vec::new())))
        })
        .unwrap();
    assert_eq!(report.ingest.drops_applied, 1);
    assert_eq!(report.ingest.deferred_pending, 0);
    assert_eq!(report.live_sections, 0);
    assert!(script.live_ids().is_empty());
}

#[test]
fn loaded_section_retires_on_empty_replacement_and_session_end() {
    use FamilyOperation::{Remove, Upsert};
    let (mut terrain, script) = assembled();
    let initial = frame(1, vec![change(1, Upsert)]);
    terrain.present(owner(), &initial, mesh).unwrap();
    let index = wait_for_upload(&mut terrain, 1);
    let section = terrain.section_summaries()[0];
    assert_eq!(
        (section.coord.x, section.coord.y, section.coord.z),
        (1, 8, -2)
    );
    assert_eq!(section.surfaces, 1);
    assert!(terrain.present(owner(), &initial, mesh).is_err());
    let wrong = CoreTokenValue::new(1, 2).unwrap();
    let replace = frame(index + 1, vec![change(1, Remove), change(1, Upsert)]);
    assert!(terrain.present(wrong, &replace, mesh).is_err());
    assert_eq!(script.live_ids().len(), 2);
    let empty = terrain
        .present(owner(), &replace, |_| {
            Ok(Arc::new(PreparedGeometry::Near(vec![])))
        })
        .unwrap();
    assert_eq!(empty.live_sections, 0);
    assert!(script.live_ids().is_empty());

    terrain
        .present(owner(), &frame(index + 2, vec![change(2, Upsert)]), mesh)
        .unwrap();
    let visible = wait_for_upload(&mut terrain, index + 2);
    let closing = publication(1, visible + 1, SessionPhase::Closing, vec![]);
    terrain.present(owner(), &closing, mesh).unwrap();
    assert!(script.live_ids().is_empty());
    assert_eq!(terrain.owner(), None);
}

#[test]
fn login_after_reset_starts_with_no_visible_or_pending_sections() {
    let (mut terrain, script) = assembled();
    let initial = frame(1, vec![change(1, FamilyOperation::Upsert)]);
    terrain.present(owner(), &initial, mesh).unwrap();
    wait_for_upload(&mut terrain, 1);
    let next = publication(2, 0, SessionPhase::Connecting, vec![]);
    assert!(terrain.present(owner(), &next, mesh).is_err());
    assert_eq!(script.live_ids().len(), 2);

    terrain.reset();
    let login = terrain.present(owner(), &next, mesh).unwrap();
    assert_eq!((login.live_sections, login.pending_uploads), (0, 0));
    assert!(script.live_ids().is_empty());
    assert!(terrain.present(owner(), &initial, mesh).is_err());
    let next = publication(2, 1, SessionPhase::Handshaking, vec![]);
    assert_eq!(
        terrain.present(owner(), &next, mesh).unwrap().live_sections,
        0
    );
}

#[test]
fn forget_fences_a_decode_already_in_flight() {
    let (send, receive) = mpsc::channel();
    let worker = MeshWorker::with_decode(Box::new(move |packed| {
        receive.recv_timeout(TEST_TIMEOUT).unwrap();
        crate::quad_decode::decode_section(packed)
    }))
    .unwrap();
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::with_worker(worker, renderer);
    let mut terrain = BridgeTerrain::assemble(stage, inputs());
    let upsert = frame(1, vec![change(1, FamilyOperation::Upsert)]);
    let forget = frame(2, vec![change(1, FamilyOperation::Remove)]);
    let first = terrain.present(owner(), &upsert, mesh).unwrap();
    assert_eq!(first.pending_uploads, 1);
    terrain.present(owner(), &forget, mesh).unwrap();
    send.send(()).unwrap();
    let deadline = Instant::now() + TEST_TIMEOUT;
    while terrain.pipeline.stage.worker_facts().completed_jobs == 0 {
        assert!(Instant::now() < deadline);
        thread::sleep(POLL_STEP);
    }
    let final_frame = terrain.present(owner(), &frame(3, vec![]), mesh).unwrap();
    assert_eq!(final_frame.uploads.uploads_discarded, 1);
    assert_eq!(final_frame.live_sections, 0);
    assert!(script.allocated().is_empty());
}

#[test]
fn missing_prepared_resource_rejects_the_whole_change_set() {
    let (mut terrain, _) = assembled();
    let changes = frame(
        1,
        vec![
            change(0, FamilyOperation::Upsert),
            change(1, FamilyOperation::Upsert),
        ],
    );
    let result = terrain.present(owner(), &changes, |key| match key.key() {
        TerrainKey::Section(section) if section.chunk().x() == 0 => mesh(key),
        _ => Err(ClientError::InvalidInput),
    });
    assert!(matches!(result, Err(ClientError::InvalidInput)));
    assert_eq!(terrain.facts().packed_input_bytes, 0);
    assert_eq!(terrain.owner(), None);
}

#[test]
fn architectural_sub_box_section_presents_without_panicking_and_tracks_sub_box_bytes() {
    use std::num::NonZeroU64;

    use ::client::session::io::MemoryConnector;
    use ::client::{
        ClientConfig, ClientCore, ClientEndpoint, ClientIdentity, ClientLimits, ClientWorkBudget,
        ConnectorRegistry, Endpoint, StdMonotonicClock,
    };
    use domain::blocks::{
        BlockId, BlockState, Connect4, HorizontalFacing, STONE, SlabType, StairShape, VerticalHalf,
    };
    use domain::{BiomeId, ChunkSnapshot, ChunkSnapshotParts, Event, PalettedSection, PlayerId};
    use protocol::{LoginStart, LoginSuccess, ProtocolCodec, ServerPacket};

    use crate::quad_decode::{QUAD_BYTES, SUB_BOX_QUAD_BYTES};
    use crate::terrain_resources::render_script::{SCRIPT_CUTOUT, SCRIPT_OPAQUE, ScriptEvent};

    let limits = ClientLimits::try_new().unwrap();
    let connector_id = NonZeroU64::new(1).unwrap();
    let (connector, peer) = MemoryConnector::pair(limits, connector_id);
    let mut connectors = ConnectorRegistry::new();
    connectors.register(connector_id, connector).unwrap();
    let config = ClientConfig::try_new(
        limits,
        Duration::from_secs(5),
        Duration::from_secs(10),
        Arc::new(StdMonotonicClock),
        Arc::new(connectors),
    )
    .unwrap();
    let mut core = ClientCore::new(config).unwrap();
    let player =
        PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).unwrap();
    let identity = ClientIdentity::try_new(LoginStart::new(player, "arch", 2).unwrap()).unwrap();
    let epoch = core
        .connect(Endpoint::Memory { connector_id }, identity)
        .unwrap();
    peer.drain_sent();

    let mut codec = ProtocolCodec::new().unwrap();
    let mut wire = vec![0u8; 2 << 20];
    let mut feed = |packet: ServerPacket| {
        let len = codec.encode_server_into(&packet, &mut wire).unwrap();
        peer.feed(&protocol::write_frame(packet.key().id, &wire[..len]).unwrap())
            .unwrap();
    };

    feed(ServerPacket::LoginSuccess(LoginSuccess::new(player, 42)));

    let mut sections = Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
    let mut words = vec![0u64; 1024];
    let mut set_block = |x: usize, y: usize, z: usize, block: u16| {
        let index = (y * 16 + z) * 16 + x;
        let shift = (index % 4) * 15;
        words[index / 4] &= !(0x7FFF_u64 << shift);
        words[index / 4] |= u64::from(block) << shift;
    };
    for x in 1..=7 {
        for z in 1..=5 {
            set_block(x, 0, z, STONE);
        }
    }
    let stairs = BlockState::stairs(
        BlockId::OakStairs,
        HorizontalFacing::North,
        VerticalHalf::Bottom,
        StairShape::Straight,
    )
    .unwrap()
    .id();
    let fence = BlockState::fence(Connect4::from_dirs(true, false, true, false)).id();
    let trapdoor = BlockState::trapdoor(HorizontalFacing::North, VerticalHalf::Bottom, false).id();
    let slab = BlockState::slab(BlockId::OakSlab, SlabType::Bottom)
        .unwrap()
        .id();
    set_block(2, 1, 2, stairs);
    set_block(4, 1, 2, fence);
    set_block(6, 1, 2, trapdoor);
    set_block(2, 1, 4, slab);
    sections[4] = PalettedSection::direct(words.into_boxed_slice()).unwrap();

    feed(
        ServerPacket::try_from(Event::ChunkSnapshot(
            ChunkSnapshot::try_new(ChunkSnapshotParts {
                dimension: Dimension::OVERWORLD,
                chunk: ChunkPos::new(0, 0),
                revision: 1,
                sections,
                biomes: domain::uniform_biome_column(BiomeId::PLAINS),
            })
            .unwrap(),
        ))
        .unwrap(),
    );
    feed(ServerPacket::PlayerState(
        protocol::PlayerState::new(
            1,
            0,
            Dimension::OVERWORLD,
            [4.5, 2.0, 4.5],
            [0.0; 3],
            0.0,
            0.0,
            true,
            true,
            false,
            false,
            protocol::BlockPos::ZERO,
            0.0,
            false,
            20,
            300,
            20,
            false,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        )
        .unwrap(),
    ));

    let target_key = TerrainKey::Section(SectionKey::try_new(ChunkPos::new(0, 0), 4).unwrap());
    let deadline = Instant::now() + TEST_TIMEOUT;
    let client_frame = loop {
        assert!(Instant::now() < deadline, "section 4 was never prepared");
        core.step(epoch, ClientWorkBudget::try_new(8, 8).unwrap())
            .unwrap();
        let snap = core.snapshot(epoch).unwrap();
        let ready = snap.families().iter().any(|family| match family.records() {
            FamilyRecords::Terrain(records) => records.iter().any(|record| {
                *record.key() == target_key
                    && record.header().operation() == FamilyOperation::Upsert
                    && record.resource().is_some()
            }),
            _ => false,
        });
        if ready {
            break snap;
        }
        thread::sleep(POLL_STEP);
    };

    let resource_key = client_frame
        .families()
        .iter()
        .find_map(|family| match family.records() {
            FamilyRecords::Terrain(records) => records.iter().find_map(|record| {
                (*record.key() == target_key)
                    .then_some(record.resource().copied())
                    .flatten()
            }),
            _ => None,
        })
        .expect("prepared resource key for section 4");
    let geometry = core.prepared_resource(&resource_key).unwrap();
    let PreparedGeometry::Near(quads) = geometry.as_ref() else {
        panic!("expected near geometry");
    };
    let sub_box_count = quads.iter().filter(|q| q.sub_bounds().is_some()).count();
    let packed_count = quads.len() - sub_box_count;
    assert!(sub_box_count > 0, "expected architectural sub-box quads");
    let expected_bytes = (packed_count * QUAD_BYTES + sub_box_count * SUB_BOX_QUAD_BYTES) as u64;
    assert!(expected_bytes > (quads.len() * QUAD_BYTES) as u64);

    let (mut terrain, script) = assembled();
    let first = terrain
        .present(owner(), &client_frame, |key| core.prepared_resource(key))
        .unwrap();
    assert_eq!(first.uploads.uploads_failed, 0);

    let mut next_index = client_frame.frame_index();
    let deadline = Instant::now() + TEST_TIMEOUT;
    while terrain.facts().live_sections == 0 {
        assert!(Instant::now() < deadline, "arch section never uploaded");
        thread::sleep(POLL_STEP);
        next_index += 1;
        let report = terrain
            .present(
                owner(),
                &publication(epoch.get(), next_index, SessionPhase::Admitted, vec![]),
                |key| core.prepared_resource(key),
            )
            .unwrap();
        assert_eq!(report.uploads.uploads_failed, 0);
    }

    assert_eq!(terrain.facts().packed_input_bytes, expected_bytes);
    let events = script.events();
    assert!(events.iter().any(|event| matches!(
        event,
        ScriptEvent::SurfaceAdded { material, vertices, .. }
            if *material == SCRIPT_OPAQUE && *vertices > 0
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ScriptEvent::SurfaceAdded { material, vertices, .. }
            if *material == SCRIPT_CUTOUT && *vertices > 0
    )));
}
