//! The public endpoint over the real bounded memory transport and wire codecs.

use std::{num::NonZeroU64, sync::Arc, time::Duration};

use client_core::{
    ClientConfig, ClientCore, ClientEndpoint, ClientIdentity, ClientLimits, ClientWorkBudget,
    ConnectorRegistry, Endpoint, SessionEpoch, StdMonotonicClock,
    session::io::{MemoryConnector, MemoryPeer},
};
use domain::{Dimension, Identities, PlayerId};
use protocol::{
    ClientPacket, ForgetChunks, KeepAlive, LoginStart, LoginSuccess, ServerHello, ServerPacket,
    State, read_frame_ref,
};

struct Connection {
    core: ClientCore,
    peer: MemoryPeer,
    epoch: SessionEpoch,
}

impl Connection {
    fn new() -> Self {
        Self::with_limits(ClientLimits::try_new().unwrap())
    }

    fn with_limits(limits: ClientLimits) -> Self {
        let id = NonZeroU64::new(1).unwrap();
        let (connector, peer) = MemoryConnector::pair(limits, id);
        let mut connectors = ConnectorRegistry::new();
        connectors.register(id, connector).unwrap();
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
            PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
                .unwrap();
        let identity =
            ClientIdentity::try_new(LoginStart::new(player, "live", 2).unwrap()).unwrap();
        let epoch = core
            .connect(Endpoint::Memory { connector_id: id }, identity)
            .unwrap();
        peer.drain_sent();
        let mut connection = Self { core, peer, epoch };
        connection.feed(ServerPacket::ServerHello(
            ServerHello::new(Identities::current().protocol).unwrap(),
        ));
        connection.step();
        connection.peer.drain_sent();
        connection.feed(ServerPacket::LoginSuccess(LoginSuccess::new(player, 42)));
        connection.step();
        connection
    }

    fn feed(&self, packet: ServerPacket) {
        let mut codec = protocol::ProtocolCodec::new().unwrap();
        let mut frame = vec![0; 2 << 20];
        let length = codec.encode_server_into(&packet, &mut frame).unwrap();
        self.peer
            .feed(&protocol::write_frame(packet.key().id, &frame[..length]).unwrap())
            .unwrap();
    }

    fn step(&mut self) {
        self.core
            .step(self.epoch, ClientWorkBudget::try_new(8, 0).unwrap())
            .unwrap();
    }
}

#[test]
fn real_login_publishes_the_complete_family_contract() {
    let connection = Connection::new();
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .families()
            .len(),
        10
    );
}

#[test]
fn real_play_events_advance_and_consume_distinct_confirmed_revisions() {
    let mut connection = Connection::new();
    for x in [0, 1] {
        connection.feed(ServerPacket::ForgetChunks(
            ForgetChunks::new(Dimension::OVERWORLD, vec![(x, 0)]).unwrap(),
        ));
    }
    connection.step();
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .confirmed_revision()
            .get(),
        2
    );
    let report = connection
        .core
        .step(connection.epoch, ClientWorkBudget::try_new(0, 0).unwrap())
        .unwrap();
    assert_eq!(report.pending_inbound(), 0);
    assert_eq!(report.confirmed_revision().get(), 2);
}

#[test]
fn real_keepalive_returns_a_codec_checked_reply() {
    let mut connection = Connection::new();
    connection.feed(ServerPacket::KeepAlive(KeepAlive::new(123).unwrap()));
    connection.step();
    connection.step();
    let frames = connection.peer.drain_sent();
    assert_eq!(frames.len(), 1);
    let frame = read_frame_ref(&frames[0]).unwrap();
    let reply = protocol::decode_client(State::Play, frame.packet_id, frame.payload).unwrap();
    assert!(matches!(reply, ClientPacket::KeepAliveReply(reply) if reply.token == 123));
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .confirmed_revision()
            .get(),
        0
    );
}

fn action(epoch: SessionEpoch) -> client_core::InputBatch {
    control(epoch, 1, 0.0, false)
}

fn control(epoch: SessionEpoch, move_x: i8, yaw: f32, primary: bool) -> client_core::InputBatch {
    use client_core::input::{ClientIntent, InputAction, InputBatch};
    use domain::{HeldActions, LookAngles, Movement, PlayerControl, PlayerControlParts};
    InputBatch::try_new(
        epoch,
        vec![InputAction {
            intent: ClientIntent::PlayerInput(PlayerControl::new(PlayerControlParts {
                movement: Movement {
                    move_x,
                    move_z: 0,
                    jump: false,
                },
                look: LookAngles::try_new(yaw, 0.0).unwrap(),
                actions: HeldActions {
                    primary,
                    eating: false,
                    sprinting: false,
                    sneaking: false,
                },
            })),
            container: None,
            crafting: None,
        }],
    )
    .unwrap()
}

fn authority(tick: u64, ack: u64, dimension: Dimension) -> ServerPacket {
    ServerPacket::PlayerState(
        protocol::PlayerState::new(
            tick,
            ack,
            dimension,
            [3.5, 2.0, 5.5],
            [0.0; 3],
            0.0,
            0.0,
            true,
            true,
            false,
            false,
            protocol::BlockPos::ZERO,
            0,
            0,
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
        )
        .unwrap(),
    )
}

#[test]
fn real_input_sends_once_zero_work_retains_and_authority_acknowledges() {
    use client_core::presentation::FamilyRecords;
    let mut connection = Connection::new();
    connection
        .core
        .submit_input(connection.epoch, action(connection.epoch))
        .unwrap();
    let report = connection
        .core
        .step(connection.epoch, ClientWorkBudget::try_new(0, 0).unwrap())
        .unwrap();
    assert_eq!(report.pending_input(), 1);
    assert!(connection.peer.drain_sent().is_empty());
    connection.step();
    let sent = connection.peer.drain_sent();
    assert_eq!(sent.len(), 1);
    let frame = read_frame_ref(&sent[0]).unwrap();
    assert!(
        matches!(protocol::decode_client(State::Play, frame.packet_id, frame.payload).unwrap(), ClientPacket::PlayerInput(input) if input.sequence == 1)
    );
    connection.feed(authority(1, 1, Dimension::DEPTHS));
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    assert!(frame.families().iter().any(|family| matches!(family.records(), FamilyRecords::PlayerView(records) if !records.is_empty())));
    connection.step();
    assert!(connection.peer.drain_sent().is_empty());
}

#[test]
fn future_acknowledgment_is_rejected_without_poisoning_the_next_frame() {
    let mut connection = Connection::new();
    connection.feed(authority(1, 1, Dimension::OVERWORLD));
    connection.step();
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .confirmed_revision()
            .get(),
        0
    );
    connection.feed(authority(1, 0, Dimension::OVERWORLD));
    connection.step();
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .confirmed_revision()
            .get(),
        1
    );
}

#[test]
fn real_acknowledgment_publishes_exact_receipts_once_without_confirming_chat() {
    use client_core::{
        ClientIntent, ClientIntentKind, FamilyRecords, InputAction, InputBatch, InputReceiptState,
    };
    use domain::{ChatIntent, CommandText, HotbarSlot};
    let mut connection = Connection::new();
    let movement = action(connection.epoch).actions()[0].clone();
    let actions = vec![
        movement,
        InputAction {
            intent: ClientIntent::SelectHotbar(HotbarSlot::new(2).unwrap()),
            container: None,
            crafting: None,
        },
        InputAction {
            intent: ClientIntent::Chat(
                ChatIntent::try_new(CommandText::try_from_canonical("hello".to_owned()).unwrap())
                    .unwrap(),
            ),
            container: None,
            crafting: None,
        },
    ];
    connection
        .core
        .submit_input(
            connection.epoch,
            InputBatch::try_new(connection.epoch, actions).unwrap(),
        )
        .unwrap();
    connection.step();
    connection.feed(authority(1, 2, Dimension::OVERWORLD));
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    let receipts: Vec<_> = frame
        .families()
        .iter()
        .flat_map(|family| match family.records() {
            FamilyRecords::Input(records) => records.as_slice(),
            _ => &[],
        })
        .collect();
    assert_eq!(receipts.len(), 2);
    for (record, (sequence, kind)) in receipts.iter().zip([
        (1, ClientIntentKind::PlayerInput),
        (2, ClientIntentKind::SelectHotbar),
    ]) {
        assert_eq!(record.local_sequence(), Some(sequence));
        assert_eq!(record.intent_kind(), kind);
        assert_eq!(
            record.receipt(),
            &InputReceiptState::Confirmed {
                server_tick: Some(1)
            }
        );
        assert_eq!(record.header().source_tick(), Some(1));
        assert_eq!(record.header().revision(), frame.confirmed_revision());
    }
    for tick in [1, 2] {
        connection.feed(authority(tick, 2, Dimension::OVERWORLD));
        connection.step();
        assert!(connection.core.snapshot(connection.epoch).unwrap().families().iter().all(|family| !matches!(family.records(), FamilyRecords::Input(records) if !records.is_empty())));
    }
}

#[test]
fn actual_placement_success_confirms_once_without_inventing_a_tick() {
    use client_core::{
        ClientIntent, ClientIntentKind, FamilyRecords, InputAction, InputBatch, InputReceiptState,
    };
    use domain::{LookAngles, PlacementIntent};
    let mut connection = Connection::new();
    let batch = InputBatch::try_new(
        connection.epoch,
        vec![InputAction {
            intent: ClientIntent::PlaceBlock(
                PlacementIntent::try_new(LookAngles::try_new(0.0, 0.0).unwrap(), 0).unwrap(),
            ),
            container: None,
            crafting: None,
        }],
    )
    .unwrap();
    connection
        .core
        .submit_input(connection.epoch, batch)
        .unwrap();
    connection.step();
    for _ in 0..2 {
        connection.feed(ServerPacket::PlaceBlockSucceeded(
            protocol::PlaceBlockSucceeded::new(1),
        ));
    }
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    let receipts: Vec<_> = frame
        .families()
        .iter()
        .flat_map(|family| match family.records() {
            FamilyRecords::Input(records) => records.as_slice(),
            _ => &[],
        })
        .collect();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].local_sequence(), Some(1));
    assert_eq!(receipts[0].intent_kind(), ClientIntentKind::PlaceBlock);
    assert_eq!(
        receipts[0].receipt(),
        &InputReceiptState::Confirmed { server_tick: None }
    );
    assert_eq!(receipts[0].header().source_tick(), None);
    connection.feed(authority(1, 1, Dimension::OVERWORLD));
    connection.step();
    assert!(connection.core.snapshot(connection.epoch).unwrap().families().iter().all(|family| !matches!(family.records(), FamilyRecords::Input(records) if !records.is_empty())));
}

#[test]
fn duplicate_rejection_does_not_stall_the_real_session() {
    let mut connection = Connection::new();
    connection
        .core
        .submit_input(connection.epoch, action(connection.epoch))
        .unwrap();
    connection.step();
    for _ in 0..2 {
        connection.feed(ServerPacket::CommandRejected(
            protocol::CommandRejected::new(1, 7).unwrap(),
        ));
        connection.step();
    }
    assert_eq!(
        connection
            .core
            .snapshot(connection.epoch)
            .unwrap()
            .confirmed_revision()
            .get(),
        2
    );
}

fn stone_snapshot(dimension: Dimension) -> ServerPacket {
    block_snapshot(dimension, 2)
}

fn block_snapshot(dimension: Dimension, block: u16) -> ServerPacket {
    use domain::{ChunkPos, ChunkSnapshot, ChunkSnapshotParts, Event, PalettedSection};
    let mut sections = Box::new(std::array::from_fn(|_| PalettedSection::single(0).unwrap()));
    let mut words = vec![0; 1024];
    let index = (8 * 16 + 8) * 16 + 8;
    words[index / 4] = u64::from(block) << ((index % 4) * 15);
    sections[4] = PalettedSection::direct(words.into_boxed_slice()).unwrap();
    ServerPacket::try_from(Event::ChunkSnapshot(
        ChunkSnapshot::try_new(ChunkSnapshotParts {
            dimension,
            chunk: ChunkPos::new(0, 0),
            revision: 1,
            sections,
        })
        .unwrap(),
    ))
    .unwrap()
}

fn resource_keys(connection: &Connection) -> Vec<client_core::preparation::PreparedResourceKey> {
    use client_core::presentation::FamilyRecords;
    connection
        .core
        .snapshot(connection.epoch)
        .unwrap()
        .families()
        .iter()
        .flat_map(|family| {
            if let FamilyRecords::Terrain(records) = family.records() {
                records
                    .iter()
                    .filter_map(|record| record.resource().copied())
                    .collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[test]
fn live_mining_predicts_break_and_restores_confirmed_terrain_on_rejection() {
    use client_core::{
        ActorId, ActorKind, FamilyRecords, InventoryUiView, PresentationFrame, TerrainKey,
        prediction::MiningFeedback,
    };
    use domain::{BlockPos, ChunkPos, DropId, ItemStack, MiningState, items::ITEM_DIRT};
    let mut c = Connection::new();
    let target = BlockPos::new(8, 8, 8);
    let yaw = -std::f32::consts::FRAC_PI_2;
    let ServerPacket::PlayerState(mut state) = authority(1, 0, Dimension::OVERWORLD) else {
        unreachable!()
    };
    state.position = [3.5, 7.2, 8.5];
    state.yaw = yaw;
    state.mining_active = true;
    state.mining_target = protocol::BlockPos { x: 8, y: 8, z: 8 };
    state.mining_progress_ticks = 2;
    state.mining_required_ticks = 5;
    state.mining_harvestable = true;
    c.feed(block_snapshot(Dimension::OVERWORLD, 3));
    c.feed(ServerPacket::PlayerState(state));
    let crack = |stage| MiningFeedback::Crack { target, stage };
    let inventory_and_drops = |frame: &PresentationFrame| {
        let mut inventory = Vec::new();
        let mut drops = Vec::new();
        for family in frame.families() {
            match family.records() {
                FamilyRecords::InventoryUi(records) => {
                    inventory.extend(records.iter().filter_map(|record| match record.view() {
                        InventoryUiView::Inventory(state) => Some(state.backpack()[0]),
                        _ => None,
                    }));
                }
                FamilyRecords::Actors(records) => {
                    drops.extend(
                        records
                            .iter()
                            .filter(|record| record.kind() == ActorKind::Drop)
                            .map(|record| *record.id()),
                    );
                }
                _ => {}
            }
        }
        (inventory, drops)
    };
    let step = |c: &mut Connection, meshes, feedback, faces: Option<usize>| {
        c.core
            .step(c.epoch, ClientWorkBudget::try_new(8, meshes).unwrap())
            .unwrap();
        let frame = c.core.snapshot(c.epoch).unwrap();
        let player = frame
            .families()
            .iter()
            .find_map(|family| match family.records() {
                FamilyRecords::PlayerView(records) => records.first(),
                _ => None,
            })
            .unwrap();
        assert_eq!(player.mining_feedback(), feedback);
        assert!(matches!(player.mining(), MiningState::Active(a)
            if a.target() == target && a.progress() == 2 && a.required() == 5));
        assert_eq!(inventory_and_drops(&frame), (vec![], vec![]));
        if let Some(faces) = faces {
            let key = resource_keys(c).into_iter().find(|key|
                matches!(key.key(), TerrainKey::Section(section) if section.section() == 4)
            ).unwrap();
            assert_eq!(key.content_revision(), 1);
            assert_eq!(c.core.prepared_resource(&key).unwrap().quads(), faces);
        }
    };
    step(&mut c, 5, crack(4), Some(6));
    for (sequence, feedback, faces) in [
        (1, crack(6), None),
        (2, crack(8), None),
        (3, MiningFeedback::Broken { target }, Some(0)),
    ] {
        c.core
            .submit_input(c.epoch, control(c.epoch, 0, yaw, true))
            .unwrap();
        step(&mut c, u16::from(faces.is_some()), feedback, faces);
        let sent = c.peer.drain_sent();
        assert_eq!(sent.len(), 1);
        let wire = read_frame_ref(&sent[0]).unwrap();
        let packet = protocol::decode_client(State::Play, wire.packet_id, wire.payload).unwrap();
        assert!(
            matches!(packet, ClientPacket::PlayerInput(input) if input.sequence == sequence && input.mining)
        );
    }
    c.feed(ServerPacket::CommandRejected(
        protocol::CommandRejected::new(3, 7).unwrap(),
    ));
    step(&mut c, 1, crack(8), Some(6));

    let dirt = ItemStack::try_new(ITEM_DIRT, 1, 0).unwrap();
    let mut backpack = [ItemStack::EMPTY; domain::items::BACKPACK_SLOTS];
    backpack[0] = dirt;
    c.feed(ServerPacket::InventoryState(
        protocol::InventoryState::new(0, [ItemStack::EMPTY; domain::items::HOTBAR_SLOTS], backpack)
            .unwrap(),
    ));
    let drop = DropId::try_new(0, ChunkPos::new(0, 0), 0, 1).unwrap();
    c.feed(ServerPacket::ItemDropUpserts(
        protocol::ItemDropUpserts::new(
            2,
            vec![protocol::ItemDrop {
                id: drop,
                block_index: 0,
                item: ITEM_DIRT,
                count: 1,
                durability: 0,
            }],
        )
        .unwrap(),
    ));
    c.step();
    let frame = c.core.snapshot(c.epoch).unwrap();
    assert_eq!(
        inventory_and_drops(&frame),
        (vec![dirt], vec![ActorId::Drop(drop)])
    );
}

#[test]
fn scene_steps_only_prepare_near_sections_and_retire_unneeded_tiles() {
    use client_core::{ClientError, TerrainKey};

    let mut c = Connection::new();
    c.feed(stone_snapshot(Dimension::OVERWORLD));
    c.feed(authority(1, 0, Dimension::OVERWORLD));
    let full = ClientWorkBudget::try_new(8, 32).unwrap();
    let scene = full.with_far_terrain(false);
    let first = c.core.step(c.epoch, scene).unwrap();
    assert_eq!(first.pending_preparation(), 0);
    let near = resource_keys(&c)
        .into_iter()
        .find(|key| matches!(key.key(), TerrainKey::Section(s) if s.section() == 4))
        .unwrap();
    assert_eq!(c.core.prepared_resource(&near).unwrap().quads(), 6);
    assert_eq!(c.core.step(c.epoch, scene).unwrap().processed_meshes(), 0);

    let queued = c.core.step(c.epoch, full).unwrap();
    assert!(queued.pending_preparation() > 1);
    let partial = c
        .core
        .step(c.epoch, ClientWorkBudget::try_new(0, 1).unwrap())
        .unwrap();
    assert_eq!(partial.processed_meshes(), 1);
    assert!(partial.pending_preparation() > 0);
    let far = resource_keys(&c)
        .into_iter()
        .find(|key| matches!(key.key(), TerrainKey::LodTile(_)))
        .unwrap();
    assert!(c.core.prepared_resource(&far).unwrap().quads() > 0);

    let compact = c.core.step(c.epoch, scene).unwrap();
    assert_eq!(compact.processed_meshes(), 0);
    assert_eq!(compact.pending_preparation(), 0);
    assert_eq!(
        c.core.prepared_resource(&far).unwrap_err(),
        ClientError::InvalidInput
    );
    assert_eq!(c.core.prepared_resource(&near).unwrap().quads(), 6);

    assert_eq!(
        c.core.step(c.epoch, full).unwrap().pending_preparation(),
        queued.pending_preparation()
    );
    c.core.step(c.epoch, full).unwrap();
    let replacement = resource_keys(&c)
        .into_iter()
        .find(|key| key.key() == far.key())
        .unwrap();
    assert!(replacement.generation() > far.generation());
    assert!(c.core.prepared_resource(&replacement).unwrap().quads() > 0);
}

#[test]
fn public_core_owns_actual_near_and_far_geometry_and_retires_after_forget_reset() {
    use client_core::{ClientError, preparation::PreparedGeometry};
    let mut connection = Connection::new();
    connection.feed(stone_snapshot(Dimension::OVERWORLD));
    connection.feed(authority(1, 0, Dimension::OVERWORLD));
    let report = connection
        .core
        .step(connection.epoch, ClientWorkBudget::try_new(8, 24).unwrap())
        .unwrap();
    assert_eq!(report.processed_meshes(), 24);
    let near = resource_keys(&connection).into_iter().find(|key| {
        matches!(connection.core.prepared_resource(key).as_deref(), Ok(PreparedGeometry::Near(quads)) if !quads.is_empty())
    }).expect("real nonempty near geometry");
    assert_eq!(connection.core.prepared_resource(&near).unwrap().quads(), 6);
    for _ in 0..3 {
        connection
            .core
            .step(connection.epoch, ClientWorkBudget::try_new(0, 1).unwrap())
            .unwrap();
    }
    let far = resource_keys(&connection).into_iter().find(|key| {
        matches!(connection.core.prepared_resource(key).as_deref(), Ok(PreparedGeometry::Far(quads)) if !quads.is_empty())
    }).expect("real seed-derived far geometry");
    connection.feed(ServerPacket::ForgetChunks(
        ForgetChunks::new(Dimension::OVERWORLD, vec![(0, 0)]).unwrap(),
    ));
    connection.step();
    assert_eq!(
        connection.core.prepared_resource(&near).err(),
        Some(ClientError::InvalidInput)
    );
    let previous = connection.epoch;
    connection.epoch = connection.core.reset(previous).unwrap();
    assert_eq!(
        connection.core.prepared_resource(&far).err(),
        Some(ClientError::StaleEpoch)
    );
    assert_eq!(
        connection.core.snapshot(previous).err(),
        Some(ClientError::StaleEpoch)
    );
}

#[test]
fn control_and_input_share_the_selected_outbound_capacity() {
    let base = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        base.queued_input_events(),
        base.inbound_observations(),
        base.inbound_bytes(),
        1,
        base.outbound_bytes(),
        base.prediction_journal(),
        base.message_work(),
        base.mesh_work(),
        base.preparation_results(),
        base.preparation_bytes(),
        base.family_records(),
        base.frame_bytes(),
    )
    .unwrap();
    let mut connection = Connection::with_limits(limits);
    connection.feed(ServerPacket::KeepAlive(KeepAlive::new(7).unwrap()));
    connection.step();
    assert_eq!(
        connection
            .core
            .submit_input(connection.epoch, action(connection.epoch)),
        Err(client_core::ClientError::Capacity)
    );
    connection.step();
    assert!(matches!(
        connection
            .core
            .submit_input(connection.epoch, action(connection.epoch))
            .unwrap(),
        client_core::InputReceipt::Queued {
            first_sequence: Some(1),
            ..
        }
    ));
}

#[test]
fn active_dimension_retires_prior_geometry_without_waiting_for_a_forget() {
    let mut connection = Connection::new();
    connection.feed(stone_snapshot(Dimension::OVERWORLD));
    connection.feed(authority(1, 0, Dimension::OVERWORLD));
    connection
        .core
        .step(connection.epoch, ClientWorkBudget::try_new(8, 24).unwrap())
        .unwrap();
    let keys = resource_keys(&connection);
    assert!(!keys.is_empty());
    connection.feed(authority(2, 0, Dimension::DEPTHS));
    connection.step();
    assert!(
        keys.iter()
            .all(|key| connection.core.prepared_resource(key).is_err())
    );
}

#[test]
fn numeric_tcp_endpoint_uses_the_same_real_login_path() {
    use client_core::presentation::FamilyRecords;
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let player =
        PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).unwrap();
    let login = LoginStart::new(player, "tcp", 2).unwrap();
    let expected_login =
        protocol::write_frame(LoginStart::PACKET_ID, &login.encode().unwrap()).unwrap();
    let hello = protocol::ClientHello::new(Identities::current().protocol).unwrap();
    let expected_hello =
        protocol::write_frame(protocol::ClientHello::PACKET_ID, &hello.encode().unwrap()).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut bytes = vec![0; expected_hello.len()];
        stream.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, expected_hello);
        stream
            .write_all(&crate::support::frame_server_packet(
                &ServerPacket::ServerHello(
                    ServerHello::new(Identities::current().protocol).unwrap(),
                ),
            ))
            .unwrap();
        bytes.resize(expected_login.len(), 0);
        stream.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, expected_login);
        stream
            .write_all(&crate::support::frame_server_packet(
                &ServerPacket::LoginSuccess(LoginSuccess::new(player, 42)),
            ))
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
    });
    let config = ClientConfig::try_new(
        ClientLimits::try_new().unwrap(),
        Duration::from_secs(5),
        Duration::from_secs(5),
        Arc::new(StdMonotonicClock),
        Arc::new(ConnectorRegistry::new()),
    )
    .unwrap();
    let mut core = ClientCore::new(config).unwrap();
    let epoch = core
        .connect(
            Endpoint::Tcp(address),
            ClientIdentity::try_new(login).unwrap(),
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        core.step(epoch, ClientWorkBudget::try_new(8, 0).unwrap())
            .unwrap();
        let frame = core.snapshot(epoch).unwrap();
        if frame.families().iter().any(|family| matches!(family.records(), FamilyRecords::Session(records) if records.iter().any(|record| record.phase() == &client_core::SessionPhase::Admitted))) { break; }
        assert!(
            std::time::Instant::now() < deadline,
            "nonblocking TCP login deadline"
        );
        std::thread::yield_now();
    }
    core.close().unwrap();
    server.join().unwrap();
}

#[test]
fn diagnostic_high_water_survives_successful_outbound_drain() {
    use client_core::presentation::FamilyRecords;
    let mut connection = Connection::new();
    connection
        .core
        .submit_input(connection.epoch, action(connection.epoch))
        .unwrap();
    connection.step();
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    let queues = frame
        .families()
        .iter()
        .find_map(|family| match family.records() {
            FamilyRecords::Diagnostics(records) => {
                records.first().map(|record| record.queue_high_water())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(queues.outbound_records(), 1);
    assert!(queues.outbound_bytes() > 0);
}

#[test]
fn live_prompt_uses_loaded_block_and_clears_when_forgotten() {
    use client_core::presentation::{FamilyRecords, WorldUiView};
    let mut connection = Connection::new();
    connection.feed(stone_snapshot(Dimension::DEPTHS));
    let ServerPacket::PlayerState(mut state) = authority(1, 0, Dimension::DEPTHS) else {
        unreachable!()
    };
    state.position = [3.5, 8.5, 8.5];
    state.yaw = -std::f32::consts::FRAC_PI_2;
    connection.feed(ServerPacket::PlayerState(state));
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    assert!(frame.families().iter().any(|family| matches!(family.records(), FamilyRecords::WorldUi(records) if records.iter().any(|record| matches!(record.view(), WorldUiView::Prompt(Some(prompt)) if prompt.label().as_str() == "石头")))));
    connection.feed(ServerPacket::ForgetChunks(
        ForgetChunks::new(Dimension::DEPTHS, vec![(0, 0)]).unwrap(),
    ));
    connection.step();
    let frame = connection.core.snapshot(connection.epoch).unwrap();
    assert!(frame.families().iter().any(|family| matches!(family.records(), FamilyRecords::WorldUi(records) if records.iter().any(|record| matches!(record.view(), WorldUiView::Prompt(None))))));
}
fn family_limits(cap: usize) -> ClientLimits {
    let b = ClientLimits::try_new().unwrap();
    ClientLimits::try_new_with(
        b.queued_input_events(),
        b.inbound_observations(),
        b.inbound_bytes(),
        b.outbound_commands(),
        b.outbound_bytes(),
        b.prediction_journal(),
        b.message_work(),
        b.mesh_work(),
        b.preparation_results(),
        b.preparation_bytes(),
        cap,
        b.frame_bytes(),
    )
    .unwrap()
}
fn capacity_chat(id: u64) -> ServerPacket {
    ServerPacket::ChatEvent(
        protocol::ChatEvent::new(protocol::ChatEvent {
            event_id: id,
            player_id: protocol::PlayerId::try_from_bytes([
                0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
            ])
            .unwrap(),
            player_name: "live".into(),
            companion_id: [0; 16],
            companion_name: String::new(),
            kind: 2,
            reject_reason: 1,
            command: String::new(),
            speech: String::new(),
        })
        .unwrap(),
    )
}
#[test]
fn retained_confirmations_share_input_admission_capacity() {
    use client_core::{ClientError, InputBatch};
    let mut c = Connection::with_limits(family_limits(3));
    c.core.submit_input(c.epoch, action(c.epoch)).unwrap();
    c.step();
    c.feed(authority(1, 1, Dimension::OVERWORLD));
    c.feed(capacity_chat(1));
    let visible = c.core.snapshot(c.epoch).unwrap();
    assert_eq!(
        c.core
            .step(c.epoch, ClientWorkBudget::try_new(8, 0).unwrap()),
        Err(ClientError::Capacity)
    );
    assert_eq!(c.core.snapshot(c.epoch).unwrap(), visible);
    let action = action(c.epoch).actions()[0].clone();
    let result = c.core.submit_input(
        c.epoch,
        InputBatch::try_new(c.epoch, vec![action.clone(); 3]).unwrap(),
    );
    assert_eq!(result, Err(ClientError::Capacity));
}
#[test]
fn rejected_backward_and_unissued_sources_never_confirm() {
    use client_core::{ClientError, FamilyRecords, InputBatch, InputReceiptState};
    let mut c = Connection::new();
    let item = action(c.epoch).actions()[0].clone();
    c.core
        .submit_input(
            c.epoch,
            InputBatch::try_new(c.epoch, vec![item; 2]).unwrap(),
        )
        .unwrap();
    c.step();
    c.feed(ServerPacket::CommandRejected(
        protocol::CommandRejected::new(1, 7).unwrap(),
    ));
    c.feed(authority(5, 2, Dimension::OVERWORLD));
    c.step();
    let frame = c.core.snapshot(c.epoch).unwrap();
    let records = frame
        .families()
        .iter()
        .find_map(|f| match f.records() {
            FamilyRecords::Input(v) => Some(v),
            _ => None,
        })
        .unwrap();
    assert!(records.iter().any(|r| r.local_sequence() == Some(1)
        && matches!(
            r.receipt(),
            InputReceiptState::Rejected {
                class: ClientError::InvalidInput
            }
        )));
    assert!(!records.iter().any(|r| r.local_sequence() == Some(1)
        && matches!(r.receipt(), InputReceiptState::Confirmed { .. })));
    assert_eq!(
        records
            .iter()
            .filter(|r| matches!(
                r.receipt(),
                InputReceiptState::Confirmed {
                    server_tick: Some(5)
                }
            ))
            .count(),
        1
    );
    for (tick, ack) in [(4, 2), (6, 1), (7, 2)] {
        c.feed(authority(tick, ack, Dimension::OVERWORLD));
        c.feed(ServerPacket::PlaceBlockSucceeded(
            protocol::PlaceBlockSucceeded::new(99),
        ));
        c.step();
        assert!(
            c.core
                .snapshot(c.epoch)
                .unwrap()
                .families()
                .iter()
                .all(|f| !matches!(f.records(),FamilyRecords::Input(v) if !v.is_empty()))
        );
    }
}

#[test]
fn confirmations_and_rejections_share_capacity_before_owner_mutation() {
    use client_core::{ClientError, CloseReason, InputBatch};
    let mut c = Connection::with_limits(family_limits(3));
    let item = action(c.epoch).actions()[0].clone();
    for _ in 0..2 {
        c.core
            .submit_input(
                c.epoch,
                InputBatch::try_new(c.epoch, vec![item.clone(); 2]).unwrap(),
            )
            .unwrap();
        c.step();
    }
    c.feed(authority(1, 2, Dimension::OVERWORLD));
    for sequence in [3, 4] {
        c.feed(ServerPacket::CommandRejected(
            protocol::CommandRejected::new(sequence, 7).unwrap(),
        ));
    }
    let before = c.core.snapshot(c.epoch).unwrap();
    let report = c
        .core
        .step(c.epoch, ClientWorkBudget::try_new(8, 0).unwrap())
        .unwrap();
    assert_eq!(report.terminal(), Some(&CloseReason::Capacity));
    assert_eq!(report.frame_index(), before.frame_index() + 1);
    let terminal = c.core.snapshot(c.epoch).unwrap();
    assert_eq!(
        c.core
            .step(c.epoch, ClientWorkBudget::try_new(0, 0).unwrap()),
        Err(ClientError::Disconnected)
    );
    assert_eq!(c.core.snapshot(c.epoch).unwrap(), terminal);
}

#[test]
fn freshness_live_stale_player_state_cannot_publish_survival_environment_or_acknowledgment() {
    use client_core::FamilyRecords;
    let mut connection = Connection::new();
    connection.feed(authority(12, 0, Dimension::OVERWORLD));
    connection.step();
    connection
        .core
        .submit_input(connection.epoch, action(connection.epoch))
        .unwrap();
    connection.step();
    for tick in [11, 12] {
        let mut packet = authority(tick, 1, Dimension::DEPTHS);
        if let ServerPacket::PlayerState(state) = &mut packet {
            state.health = 1;
        }
        connection.feed(packet);
        connection.step();
        let frame = connection.core.snapshot(connection.epoch).unwrap();
        assert_eq!(frame.confirmed_revision().get(), 1);
        assert!(frame.families().iter().all(|family| {
            match family.records() {
                FamilyRecords::WorldUi(records) => records
                    .iter()
                    .all(|record| record.header().source_tick() != Some(tick)),
                FamilyRecords::Input(records) => records
                    .iter()
                    .all(|record| record.header().source_tick() != Some(tick)),
                _ => true,
            }
        }));
    }
}

#[test]
fn freshness_live_stale_actor_state_cannot_publish_old_pose() {
    use client_core::FamilyRecords;
    use domain::HostileId;
    use protocol::{
        HOSTILE_KIND_NIGHTWALKER, HostileSpawn, HostileSpawnRecord, HostileState,
        HostileStateRecord,
    };
    let mut connection = Connection::new();
    let id = HostileId::try_new(1).unwrap();
    connection.feed(ServerPacket::HostileSpawn(
        HostileSpawn::new(
            10,
            vec![HostileSpawnRecord {
                id,
                dimension: Dimension::OVERWORLD,
                position: [2.0, 64.0, 2.0],
                yaw: 0.0,
                health: 20,
                kind: HOSTILE_KIND_NIGHTWALKER,
            }],
        )
        .unwrap(),
    ));
    connection.step();
    for tick in [12, 11, 12] {
        connection.feed(ServerPacket::HostileState(
            HostileState::new(
                tick,
                vec![HostileStateRecord {
                    id,
                    position: [tick as f32, 64.0, 2.0],
                    velocity: [0.0; 3],
                    yaw: 0.0,
                    health: 19,
                    kind: HOSTILE_KIND_NIGHTWALKER,
                }],
            )
            .unwrap(),
        ));
        connection.step();
        let frame = connection.core.snapshot(connection.epoch).unwrap();
        assert_eq!(frame.confirmed_revision().get(), 2);
        assert!(frame.families().iter().all(|family| !matches!(family.records(), FamilyRecords::Actors(records) if records.iter().any(|record| record.header().source_tick() == Some(11)))));
    }
}
