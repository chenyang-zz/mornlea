use client::contracts::{
    ClientError, ClientLimits, ConfirmedRevision, FamilyOperation, ObservationKey, SessionEpoch,
};
use client::input::InputProjectionState;
use client::prediction::PlayerProjectionState;
use client::presentation::frame::WorldUiRecord;
use client::presentation::world_ui::chat::project_chat;
use client::presentation::{
    AcceptedObservation, AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
    LifecycleProjectionState, MovementIntent, OrderedRecord, Pose, ProducerIdentity,
    ProjectionOrder, ProjectionView, QueueCounters, StableRecordKey, WorldTopic, WorldUiView,
};
use client::session::ConfirmedMirror;
use client::session::mirror::MirrorProvider;
use domain::{
    ChatBody, ChatEvent, ChatEventParts, CommandRejection, CommandText, CompanionId, CompanionName,
    CompanionSpeaker, DisplayName, DomainError, Event, PlayerId, RejectReason, SpeechText,
};
use protocol::{KeepAlive, ProtocolError, ServerPacket};

const EPOCH: u64 = 21;

const CHAT_RING_CAPACITY: usize = 32;

fn player_id(first: u8) -> PlayerId {
    let mut bytes = [0u8; 16];
    bytes[0] = first;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    PlayerId::try_from_bytes(bytes).expect("checked uuid v4 player identity")
}

fn companion_id(last: u8) -> CompanionId {
    let mut bytes = [0u8; 16];
    bytes[0] = 0x12;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    bytes[15] = last;
    CompanionId::try_from_bytes(bytes).expect("checked uuid v4 companion identity")
}

fn companion_name(text: &str) -> CompanionName {
    CompanionName::try_from_canonical(text.to_owned()).expect("canonical companion name")
}

fn command_text(text: &str) -> CommandText {
    CommandText::try_from_canonical(text.to_owned()).expect("canonical command text")
}

fn speech_text(text: &str) -> SpeechText {
    SpeechText::try_from_canonical(text.to_owned()).expect("canonical speech text")
}

fn speaker(last: u8) -> CompanionSpeaker {
    CompanionSpeaker::new(companion_id(last), companion_name("阿木"))
}

fn chat_fact(event_id: u64, sender: PlayerId, name: &str, body: ChatBody) -> ChatEvent {
    ChatEvent::try_new(ChatEventParts {
        event_id,
        player_id: sender,
        player_name: DisplayName::try_from_canonical(name.to_owned())
            .expect("canonical player name"),
        body,
    })
    .expect("checked chat event")
}

fn accepted_fact(event_id: u64, sender: PlayerId, name: &str, command: &str) -> ChatEvent {
    chat_fact(
        event_id,
        sender,
        name,
        ChatBody::Accepted {
            companion: speaker(1),
            command: command_text(command),
        },
    )
}

fn invalid_format_fact(event_id: u64, sender: PlayerId) -> ChatEvent {
    chat_fact(event_id, sender, "Chen", ChatBody::InvalidFormat)
}

fn chat_event(fact: ChatEvent) -> Event {
    Event::Chat(fact)
}

fn command_rejected(sequence: u64) -> Event {
    Event::CommandRejected(CommandRejection::new(sequence, RejectReason::InvalidInput))
}

fn packet(event: Event) -> ServerPacket {
    ServerPacket::try_from(event).expect("publication converts to its packet")
}

fn admitted_mirror(epoch: u64) -> MirrorProvider {
    let epoch = SessionEpoch::try_new(epoch).expect("epoch");
    let mut provider =
        MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits")).expect("mirror");
    provider.admit().expect("admitted session");
    provider
}

fn commit(provider: &mut MirrorProvider, event: Event) -> ConfirmedRevision {
    let next = provider.mirror().revision().get() + 1;
    let key = ObservationKey::try_new(provider.mirror().epoch(), ConfirmedRevision::new(next), 0)
        .expect("staged key");
    let staged =
        AcceptedObservation::try_new(key, None, packet(event), Vec::new()).expect("staged");
    provider.commit(&staged).expect("committed observation")
}

struct ViewFixture {
    input: InputProjectionState,
    player: PlayerProjectionState,
    audio: AudioProjectionState,
    lifecycle: LifecycleProjectionState,
    diagnostics: DiagnosticProjectionState,
    limits: ClientLimits,
}

impl ViewFixture {
    fn new(epoch: SessionEpoch, revision: ConfirmedRevision) -> Self {
        Self {
            input: InputProjectionState::try_new(1).expect("input projection state"),
            player: PlayerProjectionState::try_new(client::prediction::PlayerProjectionParts {
                epoch,
                revision,
                confirmed_pose: Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).expect("finite pose"),
                predicted_pose: None,
                journal: Vec::new(),
                correction: None,
                look_ray: None,
                movement: MovementIntent::try_new(None, false).expect("movement intent"),
            })
            .expect("player projection state"),
            audio: AudioProjectionState::try_new().expect("audio projection state"),
            lifecycle: LifecycleProjectionState::try_new(1).expect("lifecycle projection state"),
            diagnostics: DiagnosticProjectionState::try_new(
                ProducerIdentity::try_new([0u8; 20], [0u8; 32]).expect("producer identity"),
                QueueCounters::default(),
                ErrorClassCounters::default(),
            )
            .expect("diagnostics projection state"),
            limits: ClientLimits::try_new().expect("limits"),
        }
    }

    fn view<'a>(
        &'a self,
        mirror: &'a ConfirmedMirror,
        observations: &'a [AcceptedObservation],
        epoch: SessionEpoch,
        revision: ConfirmedRevision,
    ) -> ProjectionView<'a> {
        ProjectionView::try_new(client::presentation::ProjectionViewParts {
            mirror,
            observations,
            input: &self.input,
            player: &self.player,
            audio: &self.audio,
            lifecycle: &self.lifecycle,
            diagnostics: &self.diagnostics,
            frame_epoch: epoch,
            frame_revision: revision,
            frame_index: 5,
            limits: &self.limits,
        })
        .expect("projection view")
    }

    fn view_of<'a>(&'a self, provider: &'a MirrorProvider) -> ProjectionView<'a> {
        let revision = ConfirmedRevision::new(provider.mirror().revision().get() + 1);
        self.view(
            provider.mirror(),
            provider.observations(),
            provider.mirror().epoch(),
            revision,
        )
    }
}

fn view_fixture() -> ViewFixture {
    ViewFixture::new(
        SessionEpoch::try_new(EPOCH).expect("epoch"),
        ConfirmedRevision::new(1),
    )
}

fn chat_view(entry: &OrderedRecord<WorldUiRecord>) -> &ChatEvent {
    match entry.record().view() {
        WorldUiView::Chat(event) => event,
        other => panic!("chat record carries a foreign view tag: {other:?}"),
    }
}

fn assert_stable_key(entry: &OrderedRecord<WorldUiRecord>, key: ObservationKey) {
    assert_eq!(
        *entry.stable_key(),
        StableRecordKey::World {
            topic: WorldTopic::Chat,
            identity: Some(key),
        }
    );
}

fn assert_confirmed_order(entry: &OrderedRecord<WorldUiRecord>, revision: u64, ordinal: u32) {
    match entry.order() {
        ProjectionOrder::Confirmed {
            observation,
            record_ordinal,
        } => {
            assert_eq!(observation.epoch().get(), EPOCH);
            assert_eq!(observation.confirmed_revision().get(), revision);
            assert_eq!(*record_ordinal, ordinal);
        }
        other => panic!("chat record is server-sourced: {other:?}"),
    }
}

#[test]
fn valid_utf8_and_actual_sender_id_project_verbatim() {
    let first_sender = player_id(0x90);
    let second_sender = player_id(0x91);
    let first = accepted_fact(1, first_sender, "Chen", "挖石头");
    let second = chat_fact(
        2,
        second_sender,
        "阿木",
        ChatBody::Speech {
            companion: speaker(2),
            text: speech_text("你好，旅行者"),
        },
    );
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, chat_event(first.clone()));
    commit(&mut provider, chat_event(second.clone()));

    let fixture = view_fixture();
    let view = fixture.view_of(&provider);
    let records = project_chat(&view).expect("two chat records project");
    assert_eq!(records.len(), 2);

    let projected_first = chat_view(&records[0]);
    assert_eq!(projected_first, &first, "the first fact verbatim");
    assert_eq!(projected_first.event_id(), 1);
    assert_eq!(
        projected_first.player_id(),
        first_sender,
        "the actual sender identity carried verbatim"
    );
    assert_eq!(projected_first.player_name().as_str(), "Chen");
    assert_eq!(
        projected_first.body(),
        &ChatBody::Accepted {
            companion: speaker(1),
            command: command_text("挖石头"),
        },
        "the closed body union verbatim, valid UTF-8 end to end"
    );

    let projected_second = chat_view(&records[1]);
    assert_eq!(projected_second, &second, "the second fact verbatim");
    assert_eq!(
        projected_second.player_id(),
        second_sender,
        "each record carries its own actual sender"
    );

    let first_key = *view.observations()[0].key();
    let second_key = *view.observations()[1].key();
    assert_ne!(first_key, second_key, "distinct facts, distinct identities");
    assert_stable_key(&records[0], first_key);
    assert_stable_key(&records[1], second_key);
    assert_confirmed_order(&records[0], 1, 0);
    assert_confirmed_order(&records[1], 2, 0);
    assert!(
        records[0].order() < records[1].order(),
        "actual source order"
    );

    for entry in &records {
        assert_eq!(entry.record().header().operation(), FamilyOperation::Upsert);
        assert_eq!(
            entry.record().header().source_tick(),
            None,
            "chat carries no server tick and none is invented"
        );
        assert_eq!(entry.record().header().epoch().get(), EPOCH);
        assert_eq!(
            entry.record().header().revision(),
            view.frame_revision(),
            "headers are rebased onto the coherent candidate revision"
        );
    }
}

#[test]
fn accepted_text_caps_admit_and_plus_one_rejects_typed() {
    let name_cap = "a".repeat(32);
    let name_plus_one = "a".repeat(33);
    let name_byte_cap = "𐀀".repeat(32);
    assert_eq!(name_byte_cap.len(), 128, "32 four-byte scalars");
    let speech_cap = "c".repeat(256);
    let speech_plus_one = "c".repeat(257);
    let command_cap = "b".repeat(1024);
    let command_plus_one = "b".repeat(1025);

    assert!(
        DisplayName::try_from_canonical(name_cap.clone()).is_ok(),
        "the 32-scalar name admits exactly"
    );
    assert!(
        DisplayName::try_from_canonical(name_byte_cap).is_ok(),
        "the 128-byte name corner admits exactly"
    );
    assert_eq!(
        DisplayName::try_from_canonical(name_plus_one),
        Err(DomainError::InvalidText),
        "one scalar above the name cap refuses typed"
    );
    assert!(
        SpeechText::try_from_canonical(speech_cap.clone()).is_ok(),
        "the speech cap admits exactly"
    );
    assert_eq!(
        SpeechText::try_from_canonical(speech_plus_one),
        Err(DomainError::InvalidText),
        "one byte above the speech cap refuses typed"
    );
    assert!(
        CommandText::try_from_canonical(command_cap.clone()).is_ok(),
        "the command cap admits exactly"
    );
    assert_eq!(
        CommandText::try_from_canonical(command_plus_one),
        Err(DomainError::InvalidText),
        "one byte above the command cap refuses typed"
    );

    let capped_name_sender = player_id(0x92);
    let at_cap = chat_fact(
        3,
        capped_name_sender,
        &name_cap,
        ChatBody::Accepted {
            companion: speaker(3),
            command: CommandText::try_from_canonical(command_cap).expect("canonical command"),
        },
    );
    let capped_speech = chat_fact(
        4,
        capped_name_sender,
        "Chen",
        ChatBody::Speech {
            companion: speaker(4),
            text: SpeechText::try_from_canonical(speech_cap).expect("canonical speech"),
        },
    );
    let mut provider = admitted_mirror(EPOCH);
    commit(&mut provider, chat_event(at_cap.clone()));
    commit(&mut provider, chat_event(capped_speech.clone()));

    let fixture = view_fixture();
    let records = project_chat(&fixture.view_of(&provider)).expect("at-cap facts project");
    assert_eq!(records.len(), 2);
    assert_eq!(
        chat_view(&records[0]),
        &at_cap,
        "the capped name and command verbatim"
    );
    assert_eq!(
        chat_view(&records[1]),
        &capped_speech,
        "the capped speech verbatim"
    );
}

#[test]
fn invalid_utf8_is_refused_typed_at_the_checked_boundary() {
    let fact = accepted_fact(9, player_id(0x93), "Chen", "挖石头");
    let wire = protocol::ChatEvent::try_from(fact).expect("wire record");
    let mut payload = wire.encode().expect("encoded chat event");
    let name = b"Chen";
    let position = payload
        .windows(name.len())
        .position(|window| window == name)
        .expect("encoded name bytes located");
    payload[position] = 0xFF;
    match protocol::ChatEvent::decode(&payload) {
        Err(ProtocolError::InvalidString) => {}
        other => panic!("invalid UTF-8 must refuse typed at the wire boundary: {other:?}"),
    }
}

#[test]
fn duplicate_and_stale_events_do_not_double_emit() {
    let sender = player_id(0x94);
    let mut provider = admitted_mirror(EPOCH);
    commit(
        &mut provider,
        chat_event(accepted_fact(5, sender, "Chen", "挖石头")),
    );
    commit(
        &mut provider,
        chat_event(accepted_fact(8, sender, "Chen", "挖石头")),
    );

    let fixture = view_fixture();
    let baseline = project_chat(&fixture.view_of(&provider)).expect("baseline projects");
    assert_eq!(baseline.len(), 2);
    assert_eq!(chat_view(&baseline[0]).event_id(), 5);
    assert_eq!(chat_view(&baseline[1]).event_id(), 8);

    commit(&mut provider, chat_event(invalid_format_fact(8, sender)));
    commit(&mut provider, chat_event(invalid_format_fact(7, sender)));
    assert_eq!(
        provider.observations().len(),
        4,
        "the mirror accepted both resends; suppression is the projection's window rule"
    );
    let after = project_chat(&fixture.view_of(&provider)).expect("projection still succeeds");
    let window = |records: &[OrderedRecord<WorldUiRecord>]| {
        records
            .iter()
            .map(|entry| {
                (
                    chat_view(entry).event_id(),
                    *entry.order(),
                    *entry.stable_key(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        window(&after),
        window(&baseline),
        "the duplicate and stale identities leave the projection unchanged"
    );

    commit(
        &mut provider,
        chat_event(accepted_fact(9, sender, "Chen", "挖石头")),
    );
    let resumed = project_chat(&fixture.view_of(&provider)).expect("newer identity projects");
    let ids: Vec<u64> = resumed
        .iter()
        .map(|entry| chat_view(entry).event_id())
        .collect();
    assert_eq!(ids, vec![5, 8, 9], "a strictly newer identity is admitted");
}

#[test]
fn ring_keeps_the_latest_thirty_two_in_source_order() {
    let sender = player_id(0x95);
    let mut provider = admitted_mirror(EPOCH);
    for event_id in 1..=40u64 {
        commit(
            &mut provider,
            chat_event(accepted_fact(event_id, sender, "Chen", "挖石头")),
        );
    }

    let fixture = view_fixture();
    let view = fixture.view_of(&provider);
    let records = project_chat(&view).expect("the window projects");
    assert_eq!(records.len(), CHAT_RING_CAPACITY);
    let ids: Vec<u64> = records
        .iter()
        .map(|entry| chat_view(entry).event_id())
        .collect();
    let expected: Vec<u64> = (9..=40).collect();
    assert_eq!(ids, expected, "the most recent 32 in source order");

    for (index, entry) in records.iter().enumerate() {
        assert_stable_key(entry, *view.observations()[index + 8].key());
        if index > 0 {
            assert!(
                records[index - 1].order() < entry.order(),
                "actual source order inside the window"
            );
        }
    }
    let mut keys: Vec<StableRecordKey> = Vec::new();
    for entry in &records {
        if keys.contains(entry.stable_key()) {
            panic!("two windowed records share one stable identity");
        }
        keys.push(*entry.stable_key());
    }

    commit(
        &mut provider,
        chat_event(accepted_fact(41, sender, "Chen", "挖石头")),
    );
    let slid = project_chat(&fixture.view_of(&provider)).expect("the slid window projects");
    assert_eq!(slid.len(), CHAT_RING_CAPACITY);
    let slid_ids: Vec<u64> = slid
        .iter()
        .map(|entry| chat_view(entry).event_id())
        .collect();
    assert_eq!(
        slid_ids,
        (10..=41).collect::<Vec<u64>>(),
        "eviction in order"
    );
}

#[test]
fn rejected_command_is_not_a_chat_event() {
    let sender = player_id(0x96);
    let mut provider = admitted_mirror(EPOCH);
    commit(
        &mut provider,
        chat_event(accepted_fact(1, sender, "Chen", "挖石头")),
    );
    commit(&mut provider, command_rejected(7));
    commit(
        &mut provider,
        chat_event(accepted_fact(2, sender, "Chen", "挖石头")),
    );

    let fixture = view_fixture();
    let view = fixture.view_of(&provider);
    let records = project_chat(&view).expect("the chat facts project");
    assert_eq!(
        records.len(),
        2,
        "the rejection is not a chat record and invents none"
    );
    assert_eq!(chat_view(&records[0]).event_id(), 1);
    assert_eq!(chat_view(&records[1]).event_id(), 2);
    assert_stable_key(&records[0], *view.observations()[0].key());
    assert_stable_key(&records[1], *view.observations()[2].key());
    assert_confirmed_order(&records[0], 1, 0);
    assert_confirmed_order(&records[1], 3, 0);
    assert!(records[0].order() < records[1].order());
}

#[test]
fn reset_clears_projection_and_stale_inputs_reject_whole() {
    let sender = player_id(0x97);
    let mut provider = admitted_mirror(EPOCH);
    commit(
        &mut provider,
        chat_event(accepted_fact(1, sender, "Chen", "挖石头")),
    );

    let next_epoch_value = EPOCH + 1;
    let reset_provider = admitted_mirror(next_epoch_value);
    let fixture = view_fixture();
    assert!(
        project_chat(&fixture.view_of(&reset_provider))
            .expect("empty queue projects")
            .is_empty(),
        "a reset epoch carries no previous-session chat"
    );

    let next_epoch = SessionEpoch::try_new(next_epoch_value).expect("next epoch");
    let old_epoch_observation = provider.observations()[0].clone();
    assert_eq!(
        project_chat(&fixture.view(
            reset_provider.mirror(),
            std::slice::from_ref(&old_epoch_observation),
            next_epoch,
            ConfirmedRevision::new(1)
        )),
        Err(ClientError::StaleEpoch),
        "an old-epoch observation never enters the new epoch's frame"
    );

    let mut fresh = admitted_mirror(next_epoch_value);
    commit(
        &mut fresh,
        chat_event(accepted_fact(2, sender, "Chen", "挖石头")),
    );
    let mixed = vec![fresh.observations()[0].clone(), old_epoch_observation];
    assert_eq!(
        project_chat(&fixture.view(
            fresh.mirror(),
            &mixed,
            next_epoch,
            ConfirmedRevision::new(2)
        )),
        Err(ClientError::StaleEpoch),
        "a mixed queue rejects whole, never a partial prefix"
    );

    let non_event = AcceptedObservation::try_new(
        ObservationKey::try_new(next_epoch, ConfirmedRevision::new(2), 0).expect("key"),
        None,
        ServerPacket::KeepAlive(KeepAlive::new(1).expect("checked keep-alive token")),
        Vec::new(),
    )
    .expect("staged with a non-publication packet");
    let with_non_event = vec![fresh.observations()[0].clone(), non_event];
    assert_eq!(
        project_chat(&fixture.view(
            fresh.mirror(),
            &with_non_event,
            next_epoch,
            ConfirmedRevision::new(2)
        )),
        Err(ClientError::InvalidInput),
        "a packet that is not an event publication rejects without a partial prefix"
    );
}
