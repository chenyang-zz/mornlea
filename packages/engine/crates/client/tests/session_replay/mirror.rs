//! The confirmed mirror cases: the sole owner of confirmed-revision
//! increments and actor identity resolution.
//!
//! The table drives the mirror under test through one shared driver surface —
//! commit one complete checked server packet for the current epoch and read
//! the confirmed mirror back — so the same assertions run against the real
//! mirror provider and, in the wrong-behavior artifact at the bottom, the
//! contract double it replaces. Every rejection row also asserts the whole
//! prior mirror is unchanged: a duplicate, backward, malformed, old-epoch or
//! old-generation observation never publishes a partial mirror or a partial
//! revision.

use crate::support::{DoubleMode, ReplayHarness};
use client::ClientIdentity;
use client::contracts::{
    ClientError, ClientLimits, ClientWorkBudget, ConfirmedRevision, ObservationKey, SessionEpoch,
    StepReport,
};
use client::presentation::{
    AcceptedObservation, ActorId, ActorKind, PublicationConsumption, ResolvedActor,
};
use client::session::mirror::MirrorProvider;
use client::session::{ConfirmedMirror, ConfirmedMirrorParts};
use domain::{
    ChunkPos, CompanionId, CraftingSize, Dimension, DropId, HostileId, PassiveId, PlayerId,
    ProjectileId,
};
use protocol::{
    BlockChange, BlockChanges, CHAT_EVENT_REJECTED, CHAT_REJECT_INVALID_FORMAT, CHEST_SLOTS,
    CONTAINER_KIND_CHEST, CONTAINER_KIND_FURNACE, CRAFTING_GRID_SIZE_PERSONAL, ChatEvent,
    ChestState, ChunkSnapshot, CompanionDespawn, CompanionSpawn, CompanionState, CompanionStates,
    ContainerClosed, ContainerRef, CraftingState, ForgetChunks, FurnaceState,
    HOSTILE_KIND_NIGHTWALKER, HostileDespawn, HostileSpawn, HostileSpawnRecord, HostileState,
    HostileStateRecord, ItemDrop, ItemDropRemoves, ItemDropUpserts, ItemStack, KeepAlive,
    LoginStart, MIN_Y, PASSIVE_DESPAWN_VANISHED, PROJECTILE_KIND_SHARD, PassiveDespawn,
    PassiveDespawnRecord, PassiveSpawn, PassiveSpawnRecord, PassiveState, PassiveStateRecord,
    PlayerState, ProjectileDespawn, ProjectileSpawn, ProjectileSpawnRecord, ProjectileState,
    ProjectileStateRecord, RemotePlayerDespawn, RemotePlayerSpawn, RemotePlayerState,
    RemotePlayerStates, SectionData, ServerPacket,
};

/// Air, the empty single-storage section block; the registered numbering
/// lives in `protocol::block` beside the world geometry.
const BLOCK_AIR: u16 = 0;
/// Stone, the fixture block of the frozen golden payloads.
const BLOCK_STONE: u16 = 2;

/// Which mirror implementation the table drives.
enum Driver {
    /// The contract landing's deterministic double, whose mirror behavior is
    /// the recorded wrong behavior the real provider replaces.
    Double,
    /// The real confirmed mirror provider.
    Provider,
}

/// The mirror implementation the named cases run against. The red run of
/// this table drove `Double` — the only mirror behavior that existed at the
/// contract landing — and its recorded wrong behavior is kept executable by
/// the artifact case below.
const DRIVER: Driver = Driver::Provider;

/// The mirror under test beside its deterministic session harness.
struct UnderTest {
    driver: Driver,
    harness: ReplayHarness,
    epoch: SessionEpoch,
    provider: Option<MirrorProvider>,
    /// The login-style staged-observation ordinal counter.
    staged: u32,
}

impl UnderTest {
    fn new() -> Self {
        match DRIVER {
            Driver::Double => Self::double(),
            Driver::Provider => Self::provider(),
        }
    }

    /// The contract double's mirror path: the staged-observation and step
    /// surfaces of the landed deterministic consumer.
    fn double() -> Self {
        let mut harness = ReplayHarness::new(DoubleMode::Contract).expect("harness");
        let epoch = harness
            .connect(identity("mirror", 3))
            .expect("pending epoch");
        harness.double.admit().expect("admitted double");
        Self {
            driver: Driver::Double,
            harness,
            epoch,
            provider: None,
            staged: 0,
        }
    }

    /// The real mirror provider over its own epoch, admitted before play.
    fn provider() -> Self {
        let harness = ReplayHarness::new(DoubleMode::Contract).expect("harness");
        let epoch = SessionEpoch::try_new(1).expect("provider epoch");
        let mut provider = MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits"))
            .expect("pending mirror");
        provider.admit().expect("admitted mirror");
        Self {
            driver: Driver::Provider,
            harness,
            epoch,
            provider: Some(provider),
            staged: 0,
        }
    }

    /// Commits one complete checked server packet for the session's own
    /// epoch and reports the confirmed revision the commit produced.
    fn commit(&mut self, packet: ServerPacket) -> Result<ConfirmedRevision, ClientError> {
        self.commit_from_epoch(self.epoch, packet)
    }

    /// Commits one complete checked server packet staged under `epoch`, which
    /// the old-epoch row uses to present a foreign epoch's observation.
    fn commit_from_epoch(
        &mut self,
        epoch: SessionEpoch,
        packet: ServerPacket,
    ) -> Result<ConfirmedRevision, ClientError> {
        match self.driver {
            Driver::Double => {
                self.harness
                    .double
                    .stage_observation(epoch, packet)
                    .expect("staged");
                let report: StepReport = self
                    .harness
                    .step(epoch, ClientWorkBudget::try_new(1, 0).expect("budget"))?;
                Ok(report.confirmed_revision())
            }
            Driver::Provider => {
                let staged = self.stage(epoch, packet);
                self.staged += 1;
                self.provider
                    .as_mut()
                    .expect("provider driver")
                    .commit(&staged)
            }
        }
    }

    /// Builds one structurally staged observation the way the login provider
    /// stages decoded play packets: the next expected revision, the FIFO
    /// ordinal, no tick and no resolution entries.
    fn stage(&self, epoch: SessionEpoch, packet: ServerPacket) -> AcceptedObservation {
        let provider = self.provider.as_ref().expect("provider driver");
        let next = provider.mirror().revision().get() + 1;
        let key =
            ObservationKey::try_new(epoch, ConfirmedRevision::new(next), self.staged).expect("key");
        AcceptedObservation::try_new(key, None, packet, Vec::new()).expect("staged")
    }

    /// The confirmed mirror of the implementation under test.
    fn mirror(&self) -> ConfirmedMirror {
        match self.driver {
            Driver::Double => self.harness.double.mirror().expect("mirror").clone(),
            Driver::Provider => self
                .provider
                .as_ref()
                .expect("provider driver")
                .mirror()
                .clone(),
        }
    }

    fn revision(&self) -> u64 {
        self.mirror().revision().get()
    }
}

fn identity(name: &str, byte: u8) -> ClientIdentity {
    let login = LoginStart::new(player(byte), name, 8).expect("login");
    ClientIdentity::try_new(login).expect("identity")
}

fn player(byte: u8) -> PlayerId {
    PlayerId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, byte])
        .expect("uuid v4")
}

fn companion(byte: u8) -> CompanionId {
    CompanionId::try_from_bytes([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, byte])
        .expect("uuid v4")
}

/// Asserts one rejected commit left the whole prior mirror unchanged.
fn assert_rejected_unchanged(test: &mut UnderTest, before: ConfirmedMirror, packet: ServerPacket) {
    let error = test
        .commit(packet)
        .expect_err("the malformed observation is rejected");
    assert_eq!(error, ClientError::InvalidInput);
    assert_eq!(
        test.mirror(),
        before,
        "the prior accepted state is preserved"
    );
}

/// `mirror::snapshot_block_change_forget`: a snapshot establishes one chunk
/// at its own content revision, a block-change batch continues exactly that
/// history, and a forget retires the chunk — one confirmed revision per
/// complete observation throughout.
#[test]
fn snapshot_block_change_forget() {
    let mut test = UnderTest::new();
    assert_eq!(test.revision(), 0, "no observation before play");

    let revision = test
        .commit(snapshot(Dimension::OVERWORLD, 1, 2, 7))
        .expect("the snapshot establishes the chunk");
    assert_eq!(revision.get(), 1);
    assert_eq!(
        test.mirror().world().chunks(),
        &chunk_map(vec![((1, 2), 7)]),
        "the chunk is held at the snapshot revision"
    );

    let revision = test
        .commit(block_changes(Dimension::OVERWORLD, 1, 2, 7, BLOCK_STONE))
        .expect("the batch continues the stored history");
    assert_eq!(revision.get(), 2);
    assert_eq!(
        test.mirror().world().chunks(),
        &chunk_map(vec![((1, 2), 8)]),
        "the stored content revision is exactly the batch's new revision"
    );

    let revision = test
        .commit(forget(Dimension::OVERWORLD, vec![(1, 2)]))
        .expect("the forget retires the chunk");
    assert_eq!(revision.get(), 3);
    assert_eq!(
        test.mirror().world().chunk_count(),
        0,
        "the forgotten chunk is no longer confirmed"
    );
}

/// `mirror::actor_spawn_update_despawn_reuse`: every actor kind walks spawn,
/// update, despawn and reuse; removal precedes reuse of the same stable
/// identity, and a spawn naming an already-live identity rejects.
#[test]
fn actor_spawn_update_despawn_reuse() {
    let mut test = UnderTest::new();

    // Remote players: a dimensioned spawn, a dimensioned state update, a
    // dimensionless despawn, then reuse of the same identity.
    let peer = player(9);
    test.commit(remote_spawn(peer, 5))
        .expect("the peer becomes visible");
    assert_eq!(
        test.mirror().actors().remote_players(),
        &[(peer, Dimension::OVERWORLD)]
    );
    test.commit(remote_states(6, peer, Dimension::OVERWORLD))
        .expect("the peer update matches the confirmed identity");
    test.commit(remote_despawn(peer))
        .expect("the peer despawn resolves one live identity");
    assert_eq!(test.mirror().actors().remote_players(), &[]);
    test.commit(remote_spawn(peer, 9))
        .expect("removal precedes reuse of the same identity");
    assert_eq!(
        test.mirror().actors().remote_players(),
        &[(peer, Dimension::OVERWORLD)]
    );

    // Companions: overworld dimensioned spawn, state update, despawn, reuse.
    let buddy = companion(11);
    test.commit(companion_spawn(buddy, 5))
        .expect("companion visible");
    assert_eq!(
        test.mirror().actors().companions(),
        &[(buddy, Dimension::OVERWORLD)]
    );
    test.commit(companion_states(6, buddy))
        .expect("the companion update matches the confirmed identity");
    test.commit(companion_despawn(buddy))
        .expect("the companion despawn resolves one live identity");
    assert_eq!(test.mirror().actors().companions(), &[]);
    test.commit(companion_spawn(buddy, 9))
        .expect("removal precedes reuse of the same companion identity");
    assert_eq!(
        test.mirror().actors().companions(),
        &[(buddy, Dimension::OVERWORLD)]
    );

    // Hostiles: dimensioned spawn, dimensionless state, dimensionless
    // despawn, then reuse of the same stable id.
    let hostile = HostileId::try_new(1).expect("nonzero");
    test.commit(hostile_spawn(7, hostile))
        .expect("hostile visible");
    assert_eq!(
        test.mirror().actors().hostiles(),
        &[(hostile, Dimension::OVERWORLD)]
    );
    test.commit(hostile_state(8, hostile))
        .expect("the dimensionless state resolves one live identity");
    test.commit(hostile_despawn(9, hostile))
        .expect("the dimensionless despawn resolves one live identity");
    assert_eq!(test.mirror().actors().hostiles(), &[]);
    test.commit(hostile_spawn(10, hostile))
        .expect("removal precedes reuse of the same hostile identity");
    assert_eq!(
        test.mirror().actors().hostiles(),
        &[(hostile, Dimension::OVERWORLD)]
    );

    // Passives: the same walk with a despawn reason record.
    let passive = PassiveId::try_new(2).expect("nonzero");
    test.commit(passive_spawn(7, passive))
        .expect("passive visible");
    test.commit(passive_state(8, passive))
        .expect("the dimensionless state resolves one live identity");
    test.commit(passive_despawn(9, passive))
        .expect("the dimensionless despawn resolves one live identity");
    assert_eq!(test.mirror().actors().passives(), &[]);
    test.commit(passive_spawn(10, passive))
        .expect("removal precedes reuse of the same passive identity");

    // Projectiles: the same walk for the third dimensionless kind.
    let projectile = ProjectileId::try_new(3).expect("nonzero");
    test.commit(projectile_spawn(7, projectile))
        .expect("projectile visible");
    test.commit(projectile_state(8, projectile))
        .expect("the dimensionless state resolves one live identity");
    test.commit(projectile_despawn(9, projectile))
        .expect("the dimensionless despawn resolves one live identity");
    assert_eq!(test.mirror().actors().projectiles(), &[]);
    test.commit(projectile_spawn(10, projectile))
        .expect("removal precedes reuse of the same projectile identity");

    // Drops: an upsert adds or wholly replaces, a remove retires, and a
    // later upsert reuses the same identity.
    let drop = DropId::try_new(0, ChunkPos::new(1, 2), 3, 1).expect("drop identity");
    test.commit(drop_upserts(11, drop)).expect("drop visible");
    assert_eq!(test.mirror().actors().drops(), &[drop]);
    test.commit(drop_upserts(12, drop))
        .expect("a repeated upsert replaces, never duplicates");
    assert_eq!(test.mirror().actors().drops(), &[drop]);
    test.commit(drop_removes(13, drop))
        .expect("the remove names one live identity");
    assert_eq!(test.mirror().actors().drops(), &[]);
    test.commit(drop_upserts(14, drop))
        .expect("removal precedes reuse of the same drop identity");
    assert_eq!(test.mirror().actors().drops(), &[drop]);

    // A spawn naming an already-live identity is not reuse: it rejects
    // without a despawn first, and the live identity is preserved.
    let before = test.mirror();
    assert_rejected_unchanged(&mut test, before, hostile_spawn(15, hostile));
}

/// `mirror::duplicate_backwards_and_control_unchanged`: a control-family
/// packet is not a semantic observation, so it rejects and preserves the
/// prior accepted state; the driver-level duplicate and backward staged
/// revisions are pinned by the provider's own key row below.
#[test]
fn duplicate_backwards_and_control_unchanged() {
    let mut test = UnderTest::new();
    test.commit(snapshot(Dimension::OVERWORLD, 0, 0, 1))
        .expect("one complete observation");
    let before = test.mirror();
    assert_eq!(before.revision().get(), 1);

    // A keepalive is a transport fact, never a semantic observation.
    let error = test
        .commit(ServerPacket::KeepAlive(
            KeepAlive::new(44).expect("keepalive"),
        ))
        .expect_err("the control family is not a semantic observation");
    assert_eq!(error, ClientError::InvalidInput);
    assert_eq!(
        test.mirror(),
        before,
        "the prior accepted state is preserved"
    );
}

/// `mirror::tickless_forget_increments_once_without_tick`: a `ForgetChunks`
/// packet carries no source tick, and committing it increments the confirmed
/// revision exactly once without inventing one.
#[test]
fn tickless_forget_increments_once_without_tick() {
    let mut test = UnderTest::new();
    test.commit(snapshot(Dimension::OVERWORLD, 4, 5, 3))
        .expect("the chunk is established");
    assert_eq!(test.revision(), 1);

    let revision = test
        .commit(forget(Dimension::OVERWORLD, vec![(4, 5)]))
        .expect("the tickless forget commits");
    assert_eq!(revision.get(), 2, "exactly one increment");
    assert_eq!(
        test.revision(),
        2,
        "the increment is committed exactly once"
    );
    assert_eq!(test.mirror().world().chunk_count(), 0);
}

/// `mirror::reset_old_epoch_unchanged`: an observation staged under a foreign
/// epoch never enters this epoch's mirror, however valid its packet is.
#[test]
fn reset_old_epoch_unchanged() {
    let mut test = UnderTest::new();
    test.commit(snapshot(Dimension::OVERWORLD, 0, 0, 1))
        .expect("one complete observation");
    let before = test.mirror();

    let old = SessionEpoch::try_new(test.epoch.get() + 1).expect("foreign epoch");
    let error = test
        .commit_from_epoch(old, snapshot(Dimension::OVERWORLD, 8, 8, 1))
        .expect_err("an old-epoch observation never enters this mirror");
    assert_eq!(error, ClientError::StaleEpoch);
    assert_eq!(
        test.mirror(),
        before,
        "the prior accepted state is preserved"
    );
}

/// `mirror::identity_resolution_rejects_orphans`: a dimensionless state or
/// despawn packet that names no live typed identity rejects, and so does a
/// dimensioned state whose record dimension disagrees with the confirmed
/// identity's dimension.
#[test]
fn identity_resolution_rejects_orphans() {
    let mut test = UnderTest::new();
    let hostile = HostileId::try_new(1).expect("nonzero");
    test.commit(hostile_spawn(5, hostile))
        .expect("hostile visible");
    let drop = DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).expect("drop identity");
    test.commit(drop_upserts(5, drop)).expect("drop visible");
    let peer = player(9);
    test.commit(remote_spawn(peer, 5)).expect("peer visible");
    let buddy = companion(11);
    test.commit(companion_spawn(buddy, 5))
        .expect("companion visible");
    let before = test.mirror();

    // Orphan dimensionless state and despawn records name no live identity.
    let stranger = HostileId::try_new(77).expect("nonzero");
    assert_rejected_unchanged(&mut test, before.clone(), hostile_state(6, stranger));
    assert_rejected_unchanged(&mut test, before.clone(), hostile_despawn(6, stranger));
    let unknown_drop = DropId::try_new(0, ChunkPos::new(0, 0), 2, 1).expect("drop identity");
    assert_rejected_unchanged(&mut test, before.clone(), drop_removes(6, unknown_drop));
    assert_rejected_unchanged(&mut test, before.clone(), remote_despawn(player(99)));
    assert_rejected_unchanged(&mut test, before.clone(), companion_despawn(companion(99)));

    // A dimensioned state record that disagrees with the confirmed
    // dimension of the live identity rejects.
    assert_rejected_unchanged(
        &mut test,
        before.clone(),
        remote_states(6, peer, Dimension::DEPTHS),
    );

    // A despawn of an already-despawned identity cannot resurrect it.
    test.commit(hostile_despawn(7, hostile))
        .expect("the live hostile despawns");
    let after_despawn = test.mirror();
    assert_rejected_unchanged(&mut test, after_despawn, hostile_despawn(8, hostile));
}

/// `mirror::old_generation_rejected`: a block-change batch that does not
/// continue the stored chunk history and a snapshot at or below the stored
/// content revision are old-generation observations, and a replaced
/// container generation cannot come back.
#[test]
fn old_generation_rejected() {
    let mut test = UnderTest::new();
    test.commit(snapshot(Dimension::OVERWORLD, 1, 1, 5))
        .expect("the chunk is established at revision 5");
    test.commit(block_changes(Dimension::OVERWORLD, 1, 1, 5, BLOCK_STONE))
        .expect("the batch continues the stored history");
    let before = test.mirror();
    assert_eq!(before.world().chunks(), &chunk_map(vec![((1, 1), 6)]));

    // The same batch again is an old-generation duplicate.
    assert_rejected_unchanged(
        &mut test,
        before.clone(),
        block_changes(Dimension::OVERWORLD, 1, 1, 5, BLOCK_STONE),
    );
    // A batch ahead of the stored history is not a continuation either.
    assert_rejected_unchanged(
        &mut test,
        before.clone(),
        block_changes(Dimension::OVERWORLD, 1, 1, 7, BLOCK_STONE),
    );
    // A snapshot at or below the stored content revision cannot replace it.
    assert_rejected_unchanged(
        &mut test,
        before.clone(),
        snapshot(Dimension::OVERWORLD, 1, 1, 6),
    );
    // A newer snapshot replaces the stored generation wholesale.
    test.commit(snapshot(Dimension::OVERWORLD, 1, 1, 40))
        .expect("a newer snapshot replaces the generation");
    assert_eq!(
        test.mirror().world().chunks(),
        &chunk_map(vec![((1, 1), 40)])
    );

    // A replaced container generation cannot come back: generation two
    // replaces generation one at the same position, and the retired
    // generation's state is an old-generation observation.
    let position = (3, 3, CONTAINER_KIND_CHEST, 4);
    test.commit(chest(position, 1))
        .expect("the first chest view");
    test.commit(chest(position, 2))
        .expect("the replaced chest view");
    let held = test.mirror();
    assert_eq!(
        held.inventory().container_count(),
        1,
        "exactly one view per container position"
    );
    assert_rejected_unchanged(&mut test, held, chest(position, 1));
}

/// `mirror::invented_dimension_rejected`: a block-change batch for a chunk
/// the mirror does not hold has no history to continue, so it rejects
/// instead of inventing world state in a dimension never established.
#[test]
fn invented_dimension_rejected() {
    let mut test = UnderTest::new();
    test.commit(snapshot(Dimension::OVERWORLD, 0, 0, 1))
        .expect("one overworld chunk");
    let before = test.mirror();

    assert_rejected_unchanged(
        &mut test,
        before.clone(),
        block_changes(Dimension::OVERWORLD, 9, 9, 1, BLOCK_STONE),
    );
    assert_rejected_unchanged(
        &mut test,
        before,
        block_changes(Dimension::DEPTHS, 0, 0, 1, BLOCK_STONE),
    );
}

/// `mirror::whole_observation_atomic`: a multi-record packet whose later
/// record names an unknown identity rejects as a whole — no partial mirror,
/// no partial revision.
#[test]
fn whole_observation_atomic() {
    let mut test = UnderTest::new();
    let known = HostileId::try_new(1).expect("nonzero");
    test.commit(hostile_spawn(5, known))
        .expect("hostile visible");
    let before = test.mirror();
    assert_eq!(before.revision().get(), 1);

    let unknown = HostileId::try_new(88).expect("nonzero");
    let mixed = HostileDespawn::new(6, vec![known, unknown]).expect("sorted ids");
    let error = test
        .commit(ServerPacket::HostileDespawn(mixed))
        .expect_err("the whole batch rejects");
    assert_eq!(error, ClientError::InvalidInput);
    assert_eq!(test.mirror(), before, "the known identity is still live");
    assert_eq!(
        test.mirror().actors().hostiles(),
        &[(known, Dimension::OVERWORLD)]
    );
}

/// `mirror::container_lifecycle`: a container view is confirmed at the
/// observation's revision, a matching close retires it, a close naming an
/// unheld container changes nothing, and a crafting view follows the same
/// confirmed-revision attribution.
#[test]
fn container_lifecycle() {
    let mut test = UnderTest::new();
    let position = (2, 2, CONTAINER_KIND_CHEST, 1);

    let revision = test
        .commit(chest(position, 4))
        .expect("the chest view is confirmed");
    assert_eq!(revision.get(), 1);
    let reference = domain_container_ref(position, 4);
    assert_eq!(
        test.mirror().inventory().container_revision(&reference),
        Some(ConfirmedRevision::new(1)),
        "the view is attributed to its confirmed revision"
    );

    // A close naming an unheld container is tolerated and changes nothing.
    let before = test.mirror();
    let revision = test
        .commit(closed((9, 9, CONTAINER_KIND_CHEST, 1), 7))
        .expect("an unrelated close changes no view");
    assert_eq!(revision.get(), 2);
    assert_eq!(
        test.mirror().inventory(),
        before.inventory(),
        "an unrelated close changes no confirmed view"
    );

    // The matching close retires the confirmed view.
    test.commit(closed(position, 4))
        .expect("the matching close retires the view");
    assert_eq!(
        test.mirror().inventory().container_revision(&reference),
        None,
        "the confirmed view is retired"
    );

    // A crafting view is attributed the same way, one view per size.
    let revision = test
        .commit(crafting(CRAFTING_GRID_SIZE_PERSONAL))
        .expect("the crafting view is confirmed");
    assert_eq!(revision.get(), 4);
    assert_eq!(
        test.mirror()
            .inventory()
            .crafting_revision(CraftingSize::Personal),
        Some(ConfirmedRevision::new(4)),
        "the crafting view carries its confirmed revision"
    );

    // A furnace view is confirmed beside the chest path, keyed by its own
    // reference.
    let furnace_position = (2, 3, CONTAINER_KIND_FURNACE, 0);
    let revision = test
        .commit(furnace(furnace_position, 2))
        .expect("the furnace view is confirmed");
    assert_eq!(revision.get(), 5);
    assert_eq!(
        test.mirror()
            .inventory()
            .container_revision(&domain_container_ref(furnace_position, 2)),
        Some(ConfirmedRevision::new(5)),
        "the furnace view carries its confirmed revision"
    );

    // One confirmed chat fact is kept in arrival order.
    let revision = test.commit(chat(21)).expect("the chat fact is confirmed");
    assert_eq!(revision.get(), 6);
    assert_eq!(
        test.mirror().world_ui().chat().len(),
        1,
        "the confirmed chat fact is kept"
    );
    assert_eq!(
        test.mirror().world_ui().chat()[0].event_id(),
        21,
        "the chat fact is preserved unchanged"
    );
}

/// `mirror::chat_window_bounded`: the confirmed chat store keeps exactly the
/// newest 32 accepted chat facts in source order — appending the 33rd evicts
/// the oldest, the measured chat ring capacity — and reset still clears the
/// store wholesale, because the controller replaces the mirror owner with a
/// fresh epoch whose chat store starts empty.
#[test]
fn chat_window_bounded() {
    let mut test = UnderTest::provider();
    for event_id in 1..=33u64 {
        test.commit(chat(event_id))
            .expect("every chat fact is confirmed");
    }
    let mirror = test.mirror();
    let retained = mirror.world_ui().chat();
    assert_eq!(
        retained.len(),
        32,
        "exactly the chat window capacity is kept"
    );
    let ids: Vec<u64> = retained.iter().map(|fact| fact.event_id()).collect();
    let newest: Vec<u64> = (2..=33).collect();
    assert_eq!(
        ids, newest,
        "the newest 32 facts in source order, the oldest evicted"
    );

    // Reset clears wholesale: a fresh epoch's mirror holds no chat facts, so
    // no retained window ever crosses an epoch boundary.
    let epoch = SessionEpoch::try_new(test.epoch.get() + 1).expect("fresh epoch");
    let mut fresh = MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits"))
        .expect("pending mirror");
    fresh.admit().expect("admitted mirror");
    assert_eq!(
        fresh.mirror().world_ui().chat().len(),
        0,
        "a fresh epoch holds no confirmed chat facts"
    );
}

/// The wrong-behavior artifact: the contract double's mirror path — the
/// behavior the real provider replaces — keeps no chunk facts, commits
/// invented-dimension block deltas, commits stale duplicate deltas,
/// resurrects despawned identities and appends duplicate live identities.
#[test]
fn wrong_double_mirror_rejected() {
    // Missing world facts: the double's mirror holds no chunk at all.
    let mut test = UnderTest::double();
    test.commit(snapshot(Dimension::OVERWORLD, 1, 2, 7))
        .expect("the double accepts the snapshot");
    assert_eq!(
        test.mirror().world().chunk_count(),
        0,
        "the double keeps no chunk facts"
    );

    // Invented dimension: a delta for a never-established chunk commits.
    let mut test = UnderTest::double();
    let revision = test
        .commit(block_changes(Dimension::DEPTHS, 9, 9, 1, BLOCK_STONE))
        .expect("the double commits the invented-dimension delta");
    assert_eq!(revision.get(), 1, "the wrong double advances the revision");

    // Stale resurrection: the same despawn commits twice.
    let mut test = UnderTest::double();
    let hostile = HostileId::try_new(1).expect("nonzero");
    test.commit(hostile_spawn(5, hostile))
        .expect("the double accepts the spawn");
    test.commit(hostile_despawn(6, hostile))
        .expect("the double accepts the despawn");
    test.commit(hostile_despawn(7, hostile))
        .expect("the double commits the despawn again");

    // Partial mirror: a duplicate spawn appends the identity twice.
    let mut test = UnderTest::double();
    test.commit(hostile_spawn(5, hostile))
        .expect("the double accepts the spawn");
    test.commit(hostile_spawn(6, hostile))
        .expect("the double accepts the duplicate spawn");
    assert_eq!(
        test.mirror().actors().hostiles().len(),
        2,
        "the same live identity is appended twice"
    );
}

/// `mirror::observation_key_discipline_unchanged`: a staged key naming the
/// current revision (a duplicate), one behind it (backward) or one ahead of
/// the sequence (a gap) is a malformed observation identity; each rejects
/// and preserves the prior accepted state.
#[test]
fn observation_key_discipline_unchanged() {
    let mut test = UnderTest::provider();
    test.commit(snapshot(Dimension::OVERWORLD, 0, 0, 1))
        .expect("one complete observation");
    let before = test.mirror();

    for revision in [1u64, 0, 3] {
        let key =
            ObservationKey::try_new(test.epoch, ConfirmedRevision::new(revision), test.staged)
                .expect("key");
        let staged = AcceptedObservation::try_new(
            key,
            None,
            snapshot(Dimension::OVERWORLD, 8, 8, 1),
            Vec::new(),
        )
        .expect("staged");
        let provider = test.provider.as_mut().expect("provider driver");
        let error = provider
            .commit(&staged)
            .expect_err("the malformed staged key rejects");
        assert_eq!(error, ClientError::InvalidInput);
        assert_eq!(
            provider.mirror(),
            &before,
            "the prior accepted state is preserved"
        );
        assert_eq!(provider.observations().len(), 1, "nothing is retained");
    }
}

/// `mirror::unadmitted_mirror_rejects_commit`: nothing is confirmed before
/// the login exchange completes, and admission opens exactly once.
#[test]
fn unadmitted_mirror_rejects_commit() {
    let epoch = SessionEpoch::try_new(5).expect("epoch");
    let mut provider = MirrorProvider::new(epoch, ClientLimits::try_new().expect("limits"))
        .expect("pending mirror");
    let staged = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key"),
        None,
        snapshot(Dimension::OVERWORLD, 0, 0, 1),
        Vec::new(),
    )
    .expect("staged");
    assert_eq!(
        provider.commit(&staged),
        Err(ClientError::InvalidState),
        "a pending mirror confirms nothing"
    );
    provider.admit().expect("admission opens the mirror");
    assert_eq!(
        provider.admit(),
        Err(ClientError::InvalidState),
        "admission happens exactly once"
    );
    assert_eq!(
        provider
            .commit(&staged)
            .expect("the admitted mirror commits")
            .get(),
        1
    );
}

/// `mirror::ambiguous_identity_rejected`: an adopted mirror that holds the
/// same live identity twice cannot resolve a dimensionless record to exactly
/// one identity, so the observation rejects without changing either entry.
#[test]
fn ambiguous_identity_rejected() {
    let epoch = SessionEpoch::try_new(6).expect("epoch");
    let hostile = HostileId::try_new(1).expect("nonzero");
    let actors = client::session::ActorConfirmed::try_new()
        .expect("empty actors")
        .with_hostile(hostile, Dimension::OVERWORLD)
        .with_hostile(hostile, Dimension::DEPTHS);
    let mut provider = MirrorProvider::from_parts(
        ConfirmedMirrorParts {
            epoch,
            revision: ConfirmedRevision::new(0),
            phase: client::contracts::SessionPhase::Admitted,
            world: None,
            actors: Some(actors),
            inventory: None,
            world_ui: None,
        },
        ClientLimits::try_new().expect("limits"),
    )
    .expect("adopted mirror");
    let before = provider.mirror().clone();
    let staged = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key"),
        None,
        hostile_state(8, hostile),
        Vec::new(),
    )
    .expect("staged");
    assert_eq!(
        provider.commit(&staged),
        Err(ClientError::InvalidInput),
        "an ambiguous identity never resolves"
    );
    assert_eq!(
        &before,
        provider.mirror(),
        "both live entries are preserved"
    );
}

/// `mirror::projection_context_keys_ticks_resolution`: every committed
/// observation keeps its issued key, the packet's own optional tick and the
/// resolutions of its dimensionless records, in actual source order.
#[test]
fn projection_context_keys_ticks_resolution() {
    let mut test = UnderTest::provider();
    let hostile = HostileId::try_new(1).expect("nonzero");
    let drop = DropId::try_new(0, ChunkPos::new(0, 0), 1, 1).expect("drop identity");

    test.commit(snapshot(Dimension::OVERWORLD, 1, 1, 5))
        .expect("revision 1");
    test.commit(hostile_spawn(7, hostile)).expect("revision 2");
    test.commit(hostile_state(8, hostile)).expect("revision 3");
    test.commit(hostile_despawn(9, hostile))
        .expect("revision 4");
    test.commit(drop_upserts(10, drop)).expect("revision 5");
    test.commit(drop_removes(11, drop)).expect("revision 6");
    test.commit(forget(Dimension::OVERWORLD, vec![(1, 1)]))
        .expect("revision 7");
    test.commit(player_state(12)).expect("revision 8");

    let provider = test.provider.as_ref().expect("provider driver");
    let observations = provider.observations();
    assert_eq!(observations.len(), 8, "actual source order is retained");
    for (index, observation) in observations.iter().enumerate() {
        let key = ObservationKey::try_new(
            test.epoch,
            ConfirmedRevision::new(u64::try_from(index + 1).expect("revision")),
            u32::try_from(index).expect("ordinal"),
        )
        .expect("key");
        assert_eq!(*observation.key(), key, "the issued key is the staged key");
    }

    // The packet's own optional tick is preserved and never invented.
    assert_eq!(observations[1].source_tick(), Some(7), "the spawn tick");
    assert_eq!(observations[2].source_tick(), Some(8), "the state tick");
    assert_eq!(observations[3].source_tick(), Some(9), "the despawn tick");
    assert_eq!(observations[5].source_tick(), Some(11), "the remove tick");
    assert_eq!(
        observations[6].source_tick(),
        None,
        "a tickless forget invents no tick"
    );
    assert_eq!(
        observations[7].source_tick(),
        Some(12),
        "the private body observation keeps its tick"
    );

    // Dimensionless records resolve to exactly one live typed identity.
    let resolution = ResolvedActor::try_new(
        ActorKind::Hostile,
        ActorId::Hostile(hostile),
        Dimension::OVERWORLD,
    )
    .expect("resolution");
    assert_eq!(
        observations[2].resolved(),
        &[resolution],
        "the dimensionless state resolution"
    );
    assert_eq!(
        observations[3].resolved(),
        &[resolution],
        "the dimensionless despawn resolution"
    );
    for (index, observation) in observations.iter().enumerate() {
        if index != 2 && index != 3 {
            assert!(
                observation.resolved().is_empty(),
                "dimensioned and world observations resolve nothing"
            );
        }
    }
}

/// `mirror::bounded_history_and_consumption`: the committed observation
/// queue is bounded by the frozen inbound observation limit, a full queue
/// refuses before any mutation, and only the publication consumption cursor
/// retires consumed observations.
#[test]
fn bounded_history_and_consumption() {
    let epoch = SessionEpoch::try_new(7).expect("epoch");
    let frozen = ClientLimits::try_new().expect("frozen limits");
    let tight = ClientLimits::try_new_with(
        frozen.queued_input_events(),
        1,
        frozen.inbound_bytes(),
        frozen.outbound_commands(),
        frozen.outbound_bytes(),
        frozen.prediction_journal(),
        frozen.message_work(),
        frozen.mesh_work(),
        frozen.preparation_results(),
        frozen.preparation_bytes(),
        frozen.family_records(),
        frozen.frame_bytes(),
    )
    .expect("tighter configuration");
    let mut provider = MirrorProvider::new(epoch, tight).expect("pending mirror");
    provider.admit().expect("admitted mirror");

    let first = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(1), 0).expect("key"),
        None,
        snapshot(Dimension::OVERWORLD, 0, 0, 1),
        Vec::new(),
    )
    .expect("staged");
    assert_eq!(
        provider
            .commit(&first)
            .expect("the first observation commits")
            .get(),
        1
    );
    assert_eq!(provider.observations().len(), 1);

    let second = AcceptedObservation::try_new(
        ObservationKey::try_new(epoch, ConfirmedRevision::new(2), 1).expect("key"),
        None,
        snapshot(Dimension::OVERWORLD, 0, 0, 2),
        Vec::new(),
    )
    .expect("staged");
    let before = provider.mirror().clone();
    assert_eq!(
        provider.commit(&second),
        Err(ClientError::Capacity),
        "a full queue refuses before any mutation"
    );
    assert_eq!(&before, provider.mirror(), "the mirror is unchanged");
    assert_eq!(provider.observations().len(), 1, "nothing is retained");

    // The publication cursor retires exactly the consumed prefix.
    provider
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).expect("cursor"))
        .expect("consumed");
    assert_eq!(provider.observations().len(), 0);
    assert_eq!(
        provider.commit(&second).expect("the retry commits").get(),
        2,
        "the refused observation stays retry-owned"
    );

    // An over-long cursor consumes nothing.
    assert_eq!(
        provider.consume(&PublicationConsumption::try_new(2, 0, 0, 0).expect("cursor")),
        Err(ClientError::InvalidInput)
    );
    assert_eq!(provider.observations().len(), 1);
}

// --- fixtures ---

/// The overworld world-store key map of the given chunk positions.
fn chunk_map(chunks: Vec<((i32, i32), u64)>) -> std::collections::BTreeMap<(u8, i64, i64), u64> {
    let mut held = std::collections::BTreeMap::new();
    for ((x, z), revision) in chunks {
        held.insert((0u8, i64::from(x), i64::from(z)), revision);
    }
    held
}

fn snapshot(dimension: Dimension, chunk_x: i32, chunk_z: i32, revision: u64) -> ServerPacket {
    let sections = (0..24).map(|y| SectionData::single(y, BLOCK_AIR)).collect();
    ServerPacket::ChunkSnapshot(
        ChunkSnapshot::new(dimension, chunk_x, chunk_z, revision, sections).expect("snapshot"),
    )
}

fn block_changes(
    dimension: Dimension,
    chunk_x: i32,
    chunk_z: i32,
    base_revision: u64,
    block: u16,
) -> ServerPacket {
    ServerPacket::BlockChanges(
        BlockChanges::new(
            dimension,
            chunk_x,
            chunk_z,
            base_revision,
            base_revision + 1,
            vec![BlockChange {
                x: chunk_x << 4,
                y: MIN_Y,
                z: chunk_z << 4,
                block,
            }],
        )
        .expect("block changes"),
    )
}

fn forget(dimension: Dimension, chunks: Vec<(i32, i32)>) -> ServerPacket {
    ServerPacket::ForgetChunks(ForgetChunks::new(dimension, chunks).expect("forget"))
}

/// One private body observation with a known tick; every field sits at its
/// empty or boundary-safe value so the packet's own validation admits it.
fn player_state(tick: u64) -> ServerPacket {
    ServerPacket::PlayerState(
        PlayerState::new(
            tick,
            0,
            Dimension::OVERWORLD,
            [0.0, 64.0, 0.0],
            [0.0, 0.0, 0.0],
            0.0,
            0.0,
            true,
            false,
            false,
            false,
            protocol::BlockPos::ZERO,
            0.0,
            false,
            20,
            0,
            0,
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
        )
        .expect("player state"),
    )
}

fn remote_spawn(peer: PlayerId, tick: u64) -> ServerPacket {
    ServerPacket::RemotePlayerSpawn(
        RemotePlayerSpawn::new(
            peer,
            "pilot".to_string(),
            tick,
            Dimension::OVERWORLD,
            [0.0, 64.0, 0.0],
            0.0,
            0.0,
        )
        .expect("remote spawn"),
    )
}

fn remote_states(tick: u64, peer: PlayerId, dimension: Dimension) -> ServerPacket {
    ServerPacket::RemotePlayerStates(
        RemotePlayerStates::new(
            tick,
            vec![RemotePlayerState {
                player_id: peer,
                dimension,
                position: [0.0, 64.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                reset: false,
            }],
        )
        .expect("remote states"),
    )
}

fn remote_despawn(peer: PlayerId) -> ServerPacket {
    ServerPacket::RemotePlayerDespawn(RemotePlayerDespawn::new(peer))
}

fn companion_spawn(buddy: CompanionId, tick: u64) -> ServerPacket {
    ServerPacket::CompanionSpawn(
        CompanionSpawn::new(
            buddy,
            "buddy".to_string(),
            tick,
            Dimension::OVERWORLD,
            [1.0, 64.0, 1.0],
            0.0,
            0.0,
        )
        .expect("companion spawn"),
    )
}

fn companion_states(tick: u64, buddy: CompanionId) -> ServerPacket {
    ServerPacket::CompanionStates(
        CompanionStates::new(
            tick,
            vec![CompanionState {
                companion_id: buddy,
                dimension: Dimension::OVERWORLD,
                position: [1.0, 64.0, 1.0],
                yaw: 0.0,
                pitch: 0.0,
                reset: false,
            }],
        )
        .expect("companion states"),
    )
}

fn companion_despawn(buddy: CompanionId) -> ServerPacket {
    ServerPacket::CompanionDespawn(CompanionDespawn::new(buddy))
}

fn hostile_spawn(tick: u64, id: HostileId) -> ServerPacket {
    ServerPacket::HostileSpawn(
        HostileSpawn::new(
            tick,
            vec![HostileSpawnRecord {
                id,
                dimension: Dimension::OVERWORLD,
                position: [2.0, 64.0, 2.0],
                yaw: 0.0,
                health: 20,
                kind: HOSTILE_KIND_NIGHTWALKER,
            }],
        )
        .expect("hostile spawn"),
    )
}

fn hostile_state(tick: u64, id: HostileId) -> ServerPacket {
    ServerPacket::HostileState(
        HostileState::new(
            tick,
            vec![HostileStateRecord {
                id,
                position: [2.0, 64.0, 2.0],
                velocity: [0.0, 0.0, 0.0],
                yaw: 0.0,
                health: 19,
                kind: HOSTILE_KIND_NIGHTWALKER,
            }],
        )
        .expect("hostile state"),
    )
}

fn hostile_despawn(tick: u64, id: HostileId) -> ServerPacket {
    ServerPacket::HostileDespawn(HostileDespawn::new(tick, vec![id]).expect("hostile despawn"))
}

fn passive_spawn(tick: u64, id: PassiveId) -> ServerPacket {
    ServerPacket::PassiveSpawn(
        PassiveSpawn::new(
            tick,
            vec![PassiveSpawnRecord {
                id,
                dimension: Dimension::OVERWORLD,
                position: [3.0, 64.0, 3.0],
                yaw: 0.0,
                health: 10,
            }],
        )
        .expect("passive spawn"),
    )
}

fn passive_state(tick: u64, id: PassiveId) -> ServerPacket {
    ServerPacket::PassiveState(
        PassiveState::new(
            tick,
            vec![PassiveStateRecord {
                id,
                position: [3.0, 64.0, 3.0],
                velocity: [0.0, 0.0, 0.0],
                yaw: 0.0,
                health: 9,
                grazing: 1,
            }],
        )
        .expect("passive state"),
    )
}

fn passive_despawn(tick: u64, id: PassiveId) -> ServerPacket {
    ServerPacket::PassiveDespawn(
        PassiveDespawn::new(
            tick,
            vec![PassiveDespawnRecord {
                id,
                reason: PASSIVE_DESPAWN_VANISHED,
            }],
        )
        .expect("passive despawn"),
    )
}

fn projectile_spawn(tick: u64, id: ProjectileId) -> ServerPacket {
    ServerPacket::ProjectileSpawn(
        ProjectileSpawn::new(
            tick,
            vec![ProjectileSpawnRecord {
                id,
                kind: PROJECTILE_KIND_SHARD,
                dimension: Dimension::OVERWORLD,
                position: [4.0, 64.0, 4.0],
                velocity: [0.0, 0.0, 0.0],
            }],
        )
        .expect("projectile spawn"),
    )
}

fn projectile_state(tick: u64, id: ProjectileId) -> ServerPacket {
    ServerPacket::ProjectileState(
        ProjectileState::new(
            tick,
            vec![ProjectileStateRecord {
                id,
                position: [4.0, 64.0, 4.0],
            }],
        )
        .expect("projectile state"),
    )
}

fn projectile_despawn(tick: u64, id: ProjectileId) -> ServerPacket {
    ServerPacket::ProjectileDespawn(
        ProjectileDespawn::new(tick, vec![id]).expect("projectile despawn"),
    )
}

fn drop_upserts(tick: u64, id: DropId) -> ServerPacket {
    ServerPacket::ItemDropUpserts(
        ItemDropUpserts::new(
            tick,
            vec![ItemDrop {
                id,
                block_index: 0,
                item: 1,
                count: 1,
                durability: 0,
            }],
        )
        .expect("drop upserts"),
    )
}

fn drop_removes(tick: u64, id: DropId) -> ServerPacket {
    ServerPacket::ItemDropRemoves(ItemDropRemoves::new(tick, vec![id]).expect("drop removes"))
}

/// One chest view for a `(chunk_x, chunk_z, kind, slot)` position and
/// generation.
fn chest(position: (i32, i32, u8, u8), generation: u32) -> ServerPacket {
    ServerPacket::ChestState(
        ChestState::new(
            container_ref(position, generation),
            [ItemStack::EMPTY; CHEST_SLOTS],
        )
        .expect("chest state"),
    )
}

/// One idle furnace view for a position and generation.
fn furnace(position: (i32, i32, u8, u8), generation: u32) -> ServerPacket {
    ServerPacket::FurnaceState(
        FurnaceState::new(
            container_ref(position, generation),
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            0,
            0,
            0,
        )
        .expect("furnace state"),
    )
}

/// One confirmed chat fact: a malformed-command rejection, the outcome branch
/// that addresses no companion.
fn chat(event_id: u64) -> ServerPacket {
    let event = ChatEvent {
        event_id,
        player_id: player(3),
        player_name: "pilot".to_string(),
        companion_id: [0; 16],
        companion_name: String::new(),
        kind: CHAT_EVENT_REJECTED,
        reject_reason: CHAT_REJECT_INVALID_FORMAT,
        command: String::new(),
        speech: String::new(),
    };
    ServerPacket::ChatEvent(ChatEvent::new(event).expect("chat event"))
}

fn closed(position: (i32, i32, u8, u8), generation: u32) -> ServerPacket {
    ServerPacket::ContainerClosed(
        ContainerClosed::new(container_ref(position, generation)).expect("closed"),
    )
}

fn crafting(size: u8) -> ServerPacket {
    ServerPacket::CraftingState(
        CraftingState::new(size, [ItemStack::EMPTY; 9], ItemStack::EMPTY).expect("crafting"),
    )
}

fn container_ref(position: (i32, i32, u8, u8), generation: u32) -> ContainerRef {
    ContainerRef {
        dimension: 0,
        chunk_x: position.0,
        chunk_z: position.1,
        kind: position.2,
        slot: position.3,
        generation,
    }
}

/// The checked domain reference of one wire container position, which is what
/// the confirmed inventory store keys its views by.
fn domain_container_ref(position: (i32, i32, u8, u8), generation: u32) -> domain::ContainerRef {
    container_ref(position, generation)
        .to_domain_present()
        .expect("present container reference")
}

fn byte_limited_mirror(bytes: usize) -> MirrorProvider {
    let l = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        l.queued_input_events(),
        l.inbound_observations(),
        bytes,
        l.outbound_commands(),
        l.outbound_bytes(),
        l.prediction_journal(),
        l.message_work(),
        l.mesh_work(),
        l.preparation_results(),
        l.preparation_bytes(),
        l.family_records(),
        l.frame_bytes(),
    )
    .unwrap();
    let mut mirror = MirrorProvider::new(SessionEpoch::try_new(1).unwrap(), limits).unwrap();
    mirror.admit().unwrap();
    mirror
}

fn charged_observation(packet: ServerPacket, revision: u64) -> AcceptedObservation {
    AcceptedObservation::try_new(
        ObservationKey::try_new(
            SessionEpoch::try_new(1).unwrap(),
            ConfirmedRevision::new(revision),
            0,
        )
        .unwrap(),
        None,
        packet,
        vec![],
    )
    .unwrap()
}

#[test]
fn repaired_capacity_decoded_observation_exceeds_bytes() {
    let mut mirror = byte_limited_mirror(1);
    let before = mirror.mirror().clone();
    let packet = ServerPacket::ForgetChunks(
        ForgetChunks::new(Dimension::OVERWORLD, (0..4096).map(|x| (x, 0)).collect()).unwrap(),
    );
    assert_eq!(
        mirror.commit(&charged_observation(packet, 1)),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &before);
    assert!(mirror.observations().is_empty());
}

#[test]
fn repaired_capacity_compressed_snapshot_charges_decoded_heap() {
    let sections: Vec<_> = (0..protocol::SECTIONS_PER_CHUNK)
        .map(|index| SectionData::direct(index as i32, vec![0; 1024]))
        .collect();
    let packet = ServerPacket::ChunkSnapshot(
        ChunkSnapshot::new(Dimension::OVERWORLD, 0, 0, 1, sections).unwrap(),
    );
    let mut codec = protocol::ProtocolCodec::new().unwrap();
    let mut wire = vec![0; 2 << 20];
    let wire_len = codec.encode_server_into(&packet, &mut wire).unwrap();
    wire.truncate(wire_len);
    assert!(wire.len() < 8192);
    let mut mirror = byte_limited_mirror(8192);
    assert_eq!(
        mirror.commit(&charged_observation(packet, 1)),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror().revision(), ConfirmedRevision::new(0));
    assert!(mirror.observations().is_empty());
}

#[test]
fn repaired_capacity_exact_bytes_refusal_and_consumption_retry() {
    let packet =
        ServerPacket::ForgetChunks(ForgetChunks::new(Dimension::OVERWORLD, vec![(0, 0)]).unwrap());
    let mut measured = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
    measured
        .commit(&charged_observation(packet.clone(), 1))
        .unwrap();
    let cap = measured.held_observation_bytes().unwrap();
    let mut refused = byte_limited_mirror(cap - 1);
    assert_eq!(
        refused.commit(&charged_observation(packet.clone(), 1)),
        Err(ClientError::Capacity)
    );
    assert_eq!(refused.held_observation_bytes().unwrap(), 0);
    let mut mirror = byte_limited_mirror(cap);
    mirror
        .commit(&charged_observation(packet.clone(), 1))
        .unwrap();
    assert_eq!(mirror.held_observation_bytes().unwrap(), cap);
    let before = mirror.mirror().clone();
    assert_eq!(
        mirror.commit(&charged_observation(packet.clone(), 2)),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &before);
    assert_eq!(mirror.held_observation_bytes().unwrap(), cap);
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();
    let spare = mirror.held_observation_bytes().unwrap();
    assert_eq!(cap - spare, std::mem::size_of::<(i32, i32)>());
    assert!(spare > 0);
    mirror.commit(&charged_observation(packet, 2)).unwrap();
    assert_eq!(mirror.held_observation_bytes().unwrap(), cap);
}

#[test]
fn repaired_capacity_actor_resolution_and_name_are_charged() {
    let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
    mirror
        .commit(&charged_observation(remote_spawn(player(45), 1), 1))
        .unwrap();
    let held = mirror.held_observation_bytes().unwrap();
    let observation = &mirror.observations()[0];
    let ServerPacket::RemotePlayerSpawn(packet) = observation.packet() else {
        panic!("remote spawn");
    };
    let dynamic = packet.display_name.capacity() + std::mem::size_of_val(observation.resolved());
    assert_eq!(observation.resolved().len(), 0);
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();
    assert_eq!(held - mirror.held_observation_bytes().unwrap(), dynamic);
    mirror
        .commit(&charged_observation(remote_despawn(player(45)), 2))
        .unwrap();
    let held = mirror.held_observation_bytes().unwrap();
    assert_eq!(mirror.observations()[0].resolved().len(), 1);
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();
    assert_eq!(
        held - mirror.held_observation_bytes().unwrap(),
        std::mem::size_of::<ResolvedActor>()
    );
}

#[test]
fn repaired_crafting_replaces_the_sole_current_attribution() {
    use client::{
        ClientIntent, CraftingViewToken, InputAction, InputAdmissionState, InputBatch,
        InputTranslator,
    };
    for (old_size, new_size) in [
        (CraftingSize::Workbench, CraftingSize::Personal),
        (CraftingSize::Personal, CraftingSize::Workbench),
        (CraftingSize::Workbench, CraftingSize::Workbench),
    ] {
        let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
        for (revision, size) in [(1, old_size), (2, new_size)] {
            let size_byte = match size {
                CraftingSize::Personal => 2,
                CraftingSize::Workbench => 3,
            };
            let packet = ServerPacket::CraftingState(
                CraftingState::new(size_byte, [ItemStack::EMPTY; 9], ItemStack::EMPTY).unwrap(),
            );
            mirror
                .commit(&charged_observation(packet, revision))
                .unwrap();
        }
        assert_eq!(
            mirror.mirror().crafting_revision(new_size),
            Some(ConfirmedRevision::new(2))
        );
        if old_size != new_size {
            assert_eq!(mirror.mirror().crafting_revision(old_size), None);
        }
        let epoch = SessionEpoch::try_new(1).unwrap();
        let mut admission =
            InputAdmissionState::try_new(epoch, ClientLimits::try_new().unwrap()).unwrap();
        let before = (
            admission.next_sequence(),
            admission.outbound_records(),
            admission.journal_entries(),
            admission.projection().admitted().len(),
        );
        if old_size == CraftingSize::Workbench {
            let old_token =
                CraftingViewToken::try_new(epoch, ConfirmedRevision::new(1), old_size).unwrap();
            let stale = InputBatch::try_new(
                epoch,
                vec![
                    InputAction {
                        intent: ClientIntent::DropSelectedItem,
                        container: None,
                        crafting: None,
                    },
                    InputAction {
                        intent: ClientIntent::MenuClick(
                            domain::MenuClick::try_new(
                                domain::MenuTarget::Workbench,
                                domain::MenuAction::QuickMove { slot: 0 },
                            )
                            .unwrap(),
                        ),
                        container: None,
                        crafting: Some(old_token),
                    },
                ],
            )
            .unwrap();
            assert_eq!(
                InputTranslator::validate_batch(
                    &stale,
                    mirror.mirror(),
                    &ClientLimits::try_new().unwrap()
                )
                .err(),
                Some(ClientError::StaleEpoch)
            );
            assert_eq!(
                (
                    admission.next_sequence(),
                    admission.outbound_records(),
                    admission.journal_entries(),
                    admission.projection().admitted().len()
                ),
                before
            );
        }
        let current =
            CraftingViewToken::try_new(epoch, ConfirmedRevision::new(2), new_size).unwrap();
        let valid = if new_size == CraftingSize::Workbench {
            InputBatch::try_new(
                epoch,
                vec![InputAction {
                    intent: ClientIntent::MenuClick(
                        domain::MenuClick::try_new(
                            domain::MenuTarget::Workbench,
                            domain::MenuAction::QuickMove { slot: 0 },
                        )
                        .unwrap(),
                    ),
                    container: None,
                    crafting: Some(current),
                }],
            )
            .unwrap()
        } else {
            let mismatched = InputBatch::try_new(
                epoch,
                vec![InputAction {
                    intent: ClientIntent::MenuClick(
                        domain::MenuClick::try_new(
                            domain::MenuTarget::Workbench,
                            domain::MenuAction::QuickMove { slot: 0 },
                        )
                        .unwrap(),
                    ),
                    container: None,
                    crafting: Some(current),
                }],
            )
            .unwrap();
            assert_eq!(
                InputTranslator::validate_batch(
                    &mismatched,
                    mirror.mirror(),
                    &ClientLimits::try_new().unwrap()
                )
                .err(),
                Some(ClientError::InvalidInput)
            );
            InputBatch::try_new(
                epoch,
                vec![InputAction {
                    intent: ClientIntent::MenuClick(
                        domain::MenuClick::try_new(
                            domain::MenuTarget::Inventory,
                            domain::MenuAction::QuickMove { slot: 0 },
                        )
                        .unwrap(),
                    ),
                    container: None,
                    crafting: None,
                }],
            )
            .unwrap()
        };
        let validated = InputTranslator::validate_batch(
            &valid,
            mirror.mirror(),
            &ClientLimits::try_new().unwrap(),
        )
        .unwrap();
        assert!(matches!(
            InputTranslator::commit(validated, &mut admission),
            Ok(client::InputReceipt::Queued {
                first_sequence: Some(1),
                sequenced_count: 1,
                ..
            })
        ));
    }
}

#[test]
fn real_mirror_retains_snapshot_blocks_delta_and_forget_at_negative_coordinates() {
    let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
    let position = domain::BlockPos::new(-1, MIN_Y, -1);
    let packet = ServerPacket::ChunkSnapshot(
        ChunkSnapshot::new(
            Dimension::OVERWORLD,
            -1,
            -1,
            7,
            (0..24)
                .map(|section| SectionData::single(section, BLOCK_STONE))
                .collect(),
        )
        .unwrap(),
    );
    mirror.commit(&charged_observation(packet, 1)).unwrap();
    assert_eq!(
        mirror
            .mirror()
            .world()
            .block_at(Dimension::OVERWORLD, position),
        Some(BLOCK_STONE)
    );
    let prior = mirror.mirror().clone();
    let delta = ServerPacket::BlockChanges(
        BlockChanges::new(
            Dimension::OVERWORLD,
            -1,
            -1,
            7,
            8,
            vec![BlockChange {
                x: -1,
                y: MIN_Y,
                z: -1,
                block: BLOCK_AIR,
            }],
        )
        .unwrap(),
    );
    mirror.commit(&charged_observation(delta, 2)).unwrap();
    assert_eq!(
        mirror
            .mirror()
            .world()
            .block_at(Dimension::OVERWORLD, position),
        Some(BLOCK_AIR)
    );
    assert_eq!(
        mirror
            .mirror()
            .world()
            .block_at(Dimension::OVERWORLD, domain::BlockPos::new(-2, MIN_Y, -1)),
        Some(BLOCK_STONE)
    );
    assert_eq!(
        prior.world().block_at(Dimension::OVERWORLD, position),
        Some(BLOCK_STONE)
    );
    assert_eq!(mirror.mirror().revision().get(), 2);
    assert_eq!(mirror.mirror().world().chunks().get(&(0, -1, -1)), Some(&8));
    mirror
        .commit(&charged_observation(
            forget(Dimension::OVERWORLD, vec![(-1, -1)]),
            3,
        ))
        .unwrap();
    assert_eq!(
        mirror
            .mirror()
            .world()
            .block_at(Dimension::OVERWORLD, position),
        None
    );
    assert_eq!(mirror.mirror().world().content_bytes(), 0);
    assert_eq!(mirror.mirror().revision().get(), 3);
    assert_eq!(mirror.observations().len(), 3);
    assert!(
        mirror
            .observations()
            .iter()
            .all(|observation| observation.source_tick().is_none())
    );
}

#[test]
fn real_mirror_column_capacity_preserves_prior_payload_revision_and_observations() {
    let base = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        base.queued_input_events(),
        1,
        base.inbound_bytes(),
        base.outbound_commands(),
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
    let mut mirror = MirrorProvider::new(SessionEpoch::try_new(1).unwrap(), limits).unwrap();
    mirror.admit().unwrap();
    mirror
        .commit(&charged_observation(
            snapshot(Dimension::OVERWORLD, -1, -1, 7),
            1,
        ))
        .unwrap();
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();
    let prior = mirror.mirror().clone();
    let retained = mirror.held_observation_bytes().unwrap();
    assert_eq!(
        mirror.commit(&charged_observation(
            snapshot(Dimension::OVERWORLD, 0, 0, 1),
            2
        )),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &prior);
    assert_eq!(
        mirror
            .mirror()
            .world()
            .block_at(Dimension::OVERWORLD, domain::BlockPos::new(-1, MIN_Y, -1)),
        Some(BLOCK_AIR)
    );
    assert!(mirror.observations().is_empty());
    assert_eq!(mirror.held_observation_bytes().unwrap(), retained);
    mirror
        .commit(&charged_observation(
            forget(Dimension::OVERWORLD, vec![(-1, -1)]),
            2,
        ))
        .unwrap();
    mirror
        .consume(&PublicationConsumption::try_new(1, 0, 0, 0).unwrap())
        .unwrap();
    mirror
        .commit(&charged_observation(
            snapshot(Dimension::OVERWORLD, 0, 0, 1),
            3,
        ))
        .unwrap();
    assert_eq!(mirror.mirror().world().chunk_count(), 1);
    assert_eq!(mirror.mirror().revision().get(), 3);
}

fn freshness_commit(
    mirror: &mut MirrorProvider,
    packet: ServerPacket,
) -> Result<ConfirmedRevision, ClientError> {
    let next = mirror.mirror().revision().get() + 1;
    mirror.commit(&charged_observation(packet, next))
}

fn consume_all(mirror: &mut MirrorProvider) {
    mirror
        .consume(&PublicationConsumption::try_new(mirror.observations().len(), 0, 0, 0).unwrap())
        .unwrap();
}

fn live_spawn(kind: usize, tick: u64, id: u64) -> ServerPacket {
    match kind {
        0 => hostile_spawn(tick, HostileId::try_new(id).unwrap()),
        1 => passive_spawn(tick, PassiveId::try_new(id).unwrap()),
        2 => projectile_spawn(tick, ProjectileId::try_new(id).unwrap()),
        3 => companion_spawn(companion(id as u8), tick),
        4 => drop_upserts(
            tick,
            DropId::try_new(0, ChunkPos::new(id as i32, 0), 0, 1).unwrap(),
        ),
        5 => remote_spawn(player(id as u8), tick),
        _ => unreachable!(),
    }
}

fn live_state(kind: usize, tick: u64, id: u64) -> ServerPacket {
    match kind {
        0 => hostile_state(tick, HostileId::try_new(id).unwrap()),
        1 => passive_state(tick, PassiveId::try_new(id).unwrap()),
        2 => projectile_state(tick, ProjectileId::try_new(id).unwrap()),
        3 => companion_states(tick, companion(id as u8)),
        5 => remote_states(tick, player(id as u8), Dimension::OVERWORLD),
        _ => unreachable!(),
    }
}

fn live_remove(kind: usize, tick: u64, id: u64) -> ServerPacket {
    match kind {
        0 => hostile_despawn(tick, HostileId::try_new(id).unwrap()),
        1 => passive_despawn(tick, PassiveId::try_new(id).unwrap()),
        2 => projectile_despawn(tick, ProjectileId::try_new(id).unwrap()),
        3 => companion_despawn(companion(id as u8)),
        5 => remote_despawn(player(id as u8)),
        _ => unreachable!(),
    }
}

fn selected_family_mirror(bound: usize) -> MirrorProvider {
    let l = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        l.queued_input_events(),
        l.inbound_observations(),
        l.inbound_bytes(),
        l.outbound_commands(),
        l.outbound_bytes(),
        l.prediction_journal(),
        l.message_work(),
        l.mesh_work(),
        l.preparation_results(),
        l.preparation_bytes(),
        bound,
        l.frame_bytes(),
    )
    .unwrap();
    let mut mirror = MirrorProvider::new(SessionEpoch::try_new(1).unwrap(), limits).unwrap();
    mirror.admit().unwrap();
    mirror
}

#[test]
fn freshness_stale_and_equal_player_observations_are_noops_after_consumption() {
    let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
    freshness_commit(&mut mirror, player_state(12)).unwrap();
    consume_all(&mut mirror);
    let before = mirror.mirror().clone();
    for tick in [11, 12] {
        assert_eq!(
            freshness_commit(&mut mirror, player_state(tick)),
            Ok(before.revision())
        );
        assert_eq!(mirror.mirror(), &before);
        assert!(mirror.observations().is_empty());
    }
}

#[test]
fn freshness_actor_watermarks_survive_consumption_and_retire_with_identity() {
    for kind in [0, 1, 2, 3, 5] {
        let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
        freshness_commit(&mut mirror, live_spawn(kind, 10, 1)).unwrap();
        consume_all(&mut mirror);
        freshness_commit(&mut mirror, live_state(kind, 12, 1)).unwrap();
        consume_all(&mut mirror);
        let before = mirror.mirror().clone();
        for tick in [11, 12] {
            let expected = if kind == 3 || kind == 5 {
                Err(ClientError::InvalidInput)
            } else {
                Ok(before.revision())
            };
            assert_eq!(
                freshness_commit(&mut mirror, live_state(kind, tick, 1)),
                expected,
                "kind {kind} tick {tick}"
            );
            assert_eq!(mirror.mirror(), &before);
            assert!(mirror.observations().is_empty());
        }
        freshness_commit(&mut mirror, live_remove(kind, 1, 1)).unwrap();
        consume_all(&mut mirror);
        freshness_commit(&mut mirror, live_spawn(kind, 1, 1)).unwrap();
        consume_all(&mut mirror);
        freshness_commit(&mut mirror, live_state(kind, 2, 1)).unwrap();
        let mut reset = MirrorProvider::new(
            SessionEpoch::try_new(2).unwrap(),
            ClientLimits::try_new().unwrap(),
        )
        .unwrap();
        reset.admit().unwrap();
        let key =
            ObservationKey::try_new(reset.mirror().epoch(), ConfirmedRevision::new(1), 0).unwrap();
        reset
            .commit(
                &AcceptedObservation::try_new(key, None, live_spawn(kind, 1, 1), vec![]).unwrap(),
            )
            .unwrap();
    }
}

#[test]
fn freshness_strict_batches_reject_the_fresh_member_with_the_stale_member() {
    for (kind, stale_id) in [(3, 1), (3, 2), (5, 1), (5, 2)] {
        let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
        freshness_commit(&mut mirror, live_spawn(kind, 10, 1)).unwrap();
        freshness_commit(&mut mirror, live_spawn(kind, 10, 2)).unwrap();
        freshness_commit(&mut mirror, live_state(kind, 12, stale_id)).unwrap();
        consume_all(&mut mirror);
        let mut batch = live_state(kind, 12, 1);
        let second = live_state(kind, 12, 2);
        match (&mut batch, second) {
            (ServerPacket::CompanionStates(a), ServerPacket::CompanionStates(b)) => {
                a.states.extend(b.states)
            }
            (ServerPacket::RemotePlayerStates(a), ServerPacket::RemotePlayerStates(b)) => {
                a.players.extend(b.players)
            }
            _ => unreachable!(),
        }
        let before = mirror.mirror().clone();
        assert_eq!(
            freshness_commit(&mut mirror, batch),
            Err(ClientError::InvalidInput)
        );
        assert_eq!(mirror.mirror(), &before);
        assert!(mirror.observations().is_empty());
        freshness_commit(&mut mirror, live_state(kind, 11, 3 - stale_id)).unwrap();
    }
}

#[test]
fn freshness_fixed_live_caps_hold_after_every_observation_is_consumed() {
    for (kind, cap) in [(0, 64), (1, 32), (2, 128), (3, 4), (4, 800)] {
        let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
        for id in 1..=cap {
            freshness_commit(&mut mirror, live_spawn(kind, 10, id)).unwrap();
            consume_all(&mut mirror);
        }
        let before = mirror.mirror().clone();
        let bytes = mirror.held_observation_bytes().unwrap();
        assert_eq!(
            freshness_commit(&mut mirror, live_spawn(kind, 100, cap + 1)),
            Err(ClientError::Capacity),
            "kind {kind}"
        );
        assert_eq!(mirror.mirror(), &before);
        assert!(mirror.observations().is_empty());
        assert_eq!(mirror.held_observation_bytes().unwrap(), bytes);
        if kind != 4 {
            freshness_commit(&mut mirror, live_remove(kind, 1, 1)).unwrap();
            consume_all(&mut mirror);
            freshness_commit(&mut mirror, live_spawn(kind, 1, cap + 1)).unwrap();
            consume_all(&mut mirror);
            freshness_commit(&mut mirror, live_state(kind, 2, cap + 1)).unwrap();
        } else {
            freshness_commit(&mut mirror, live_spawn(kind, 1, 1)).unwrap();
        }
    }
}

#[test]
fn freshness_selected_family_bound_limits_all_live_kinds_in_aggregate() {
    let mut mirror = selected_family_mirror(3);
    for kind in [0, 1, 5] {
        freshness_commit(&mut mirror, live_spawn(kind, 10, 1)).unwrap();
        consume_all(&mut mirror);
    }
    let before = mirror.mirror().clone();
    assert_eq!(
        freshness_commit(&mut mirror, live_spawn(4, 10, 1)),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &before);
    assert!(mirror.observations().is_empty());
    let mut remote = selected_family_mirror(8);
    for id in 1..=8 {
        freshness_commit(&mut remote, live_spawn(5, 10, id)).unwrap();
        consume_all(&mut remote);
    }
    assert_eq!(remote.mirror().actors().remote_players().len(), 8);
    assert_eq!(
        freshness_commit(&mut remote, live_spawn(5, 10, 9)),
        Err(ClientError::Capacity)
    );
}

#[test]
fn freshness_refused_future_state_does_not_poison_actor_or_player_ticks() {
    let l = ClientLimits::try_new().unwrap();
    let limits = ClientLimits::try_new_with(
        l.queued_input_events(),
        1,
        l.inbound_bytes(),
        l.outbound_commands(),
        l.outbound_bytes(),
        l.prediction_journal(),
        l.message_work(),
        l.mesh_work(),
        l.preparation_results(),
        l.preparation_bytes(),
        l.family_records(),
        l.frame_bytes(),
    )
    .unwrap();
    for kind in [0, 1, 2, 3, 5, 6] {
        let mut mirror = MirrorProvider::new(SessionEpoch::try_new(1).unwrap(), limits).unwrap();
        mirror.admit().unwrap();
        let first = if kind == 6 {
            player_state(10)
        } else {
            live_spawn(kind, 10, 1)
        };
        freshness_commit(&mut mirror, first).unwrap();
        let future = if kind == 6 {
            player_state(100)
        } else {
            live_state(kind, 100, 1)
        };
        assert_eq!(
            freshness_commit(&mut mirror, future),
            Err(ClientError::Capacity)
        );
        consume_all(&mut mirror);
        let lower = if kind == 6 {
            player_state(11)
        } else {
            live_state(kind, 11, 1)
        };
        assert_eq!(
            freshness_commit(&mut mirror, lower),
            Ok(ConfirmedRevision::new(2))
        );
    }
}

#[test]
fn freshness_mixed_actor_states_preserve_original_packet_and_projection_ordinals() {
    use client::input::InputProjectionState;
    use client::presentation::actors::{
        hostile::project_hostile, passive::project_passive, projectile::project_projectile,
    };
    use client::presentation::{Pose, ProducerIdentity};
    use client::{
        AudioProjectionState, DiagnosticProjectionState, ErrorClassCounters,
        LifecycleProjectionState, MovementIntent, PlayerProjectionState, ProjectionOrder,
        ProjectionView, QueueCounters,
    };
    for (kind, stale_id) in [(0, 1), (0, 2), (1, 1), (1, 2), (2, 1), (2, 2)] {
        let mut mirror = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
        freshness_commit(&mut mirror, live_spawn(kind, 10, 1)).unwrap();
        freshness_commit(&mut mirror, live_spawn(kind, 10, 2)).unwrap();
        freshness_commit(&mut mirror, live_state(kind, 12, stale_id)).unwrap();
        consume_all(&mut mirror);
        let mut mixed = live_state(kind, 12, 1);
        let second = live_state(kind, 12, 2);
        match (&mut mixed, second) {
            (ServerPacket::HostileState(a), ServerPacket::HostileState(b)) => {
                a.states.extend(b.states)
            }
            (ServerPacket::PassiveState(a), ServerPacket::PassiveState(b)) => {
                a.states.extend(b.states)
            }
            (ServerPacket::ProjectileState(a), ServerPacket::ProjectileState(b)) => {
                a.states.extend(b.states)
            }
            _ => unreachable!(),
        }
        freshness_commit(&mut mirror, mixed.clone()).unwrap();
        assert_eq!(mirror.mirror().revision(), ConfirmedRevision::new(4));
        assert_eq!(mirror.observations()[0].packet(), &mixed);
        assert_eq!(mirror.observations()[0].resolved().len(), 1);
        let epoch = mirror.mirror().epoch();
        let revision = mirror.mirror().revision();
        let input = InputProjectionState::try_new(1).unwrap();
        let player = PlayerProjectionState::try_new(
            epoch,
            revision,
            Pose::try_new([0.0, 64.0, 0.0], 0.0, 0.0).unwrap(),
            None,
            vec![],
            None,
            None,
            MovementIntent::try_new(None, false).unwrap(),
        )
        .unwrap();
        let audio = AudioProjectionState::try_new().unwrap();
        let lifecycle = LifecycleProjectionState::try_new(1).unwrap();
        let diagnostics = DiagnosticProjectionState::try_new(
            ProducerIdentity::try_new([0; 20], [0; 32]).unwrap(),
            QueueCounters::default(),
            ErrorClassCounters::default(),
        )
        .unwrap();
        let limits = ClientLimits::try_new().unwrap();
        let view = ProjectionView::try_new(
            mirror.mirror(),
            mirror.observations(),
            &input,
            &player,
            &audio,
            &lifecycle,
            &diagnostics,
            epoch,
            revision,
            1,
            &limits,
        )
        .unwrap();
        let records = match kind {
            0 => project_hostile(&view),
            1 => project_passive(&view),
            2 => project_projectile(&view),
            _ => unreachable!(),
        }
        .unwrap();
        assert_eq!(records.len(), 1);
        assert!(matches!(
            records[0].order(),
            ProjectionOrder::Confirmed {
                record_ordinal,
                ..
            } if *record_ordinal == (2 - stale_id) as u32
        ));
        assert_eq!(records[0].record().header().source_tick(), Some(12));
        let held = mirror.held_observation_bytes().unwrap();
        let dynamic = std::mem::size_of_val(mirror.observations()[0].resolved())
            + 2 * match &mixed {
                ServerPacket::HostileState(_) => std::mem::size_of::<HostileStateRecord>(),
                ServerPacket::PassiveState(_) => std::mem::size_of::<PassiveStateRecord>(),
                ServerPacket::ProjectileState(_) => std::mem::size_of::<ProjectileStateRecord>(),
                _ => unreachable!(),
            };
        consume_all(&mut mirror);
        assert_eq!(
            held - mirror.held_observation_bytes().unwrap(),
            dynamic + std::mem::size_of::<usize>()
        );
    }
}

#[test]
fn freshness_suppression_byte_refusal_preserves_the_unpublished_watermark() {
    fn prepare(mirror: &mut MirrorProvider) {
        for packet in [
            live_spawn(0, 10, 1),
            live_spawn(0, 10, 2),
            live_state(0, 12, 1),
        ] {
            freshness_commit(mirror, packet).unwrap();
            consume_all(mirror);
        }
    }
    let mut mixed = live_state(0, 12, 1);
    let ServerPacket::HostileState(second) = live_state(0, 12, 2) else {
        unreachable!()
    };
    let ServerPacket::HostileState(first) = &mut mixed else {
        unreachable!()
    };
    first.states.extend(second.states);
    let mut measured = byte_limited_mirror(ClientLimits::MAX_INBOUND_BYTES);
    prepare(&mut measured);
    freshness_commit(&mut measured, mixed.clone()).unwrap();
    let bytes = measured.held_observation_bytes().unwrap();
    let mut mirror = byte_limited_mirror(bytes - 1);
    prepare(&mut mirror);
    let before = mirror.mirror().clone();
    let held = mirror.held_observation_bytes().unwrap();
    assert_eq!(
        freshness_commit(&mut mirror, mixed),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &before);
    assert!(mirror.observations().is_empty());
    assert_eq!(mirror.held_observation_bytes().unwrap(), held);
    freshness_commit(&mut mirror, live_state(0, 11, 2)).unwrap();
}

#[test]
fn freshness_multi_spawn_capacity_rejects_every_member_atomically() {
    let mut mirror = selected_family_mirror(3);
    for id in [1, 2] {
        freshness_commit(&mut mirror, live_spawn(0, 10, id)).unwrap();
        consume_all(&mut mirror);
    }
    let mut batch = live_spawn(0, 100, 3);
    let ServerPacket::HostileSpawn(second) = live_spawn(0, 100, 4) else {
        unreachable!()
    };
    let ServerPacket::HostileSpawn(first) = &mut batch else {
        unreachable!()
    };
    first.spawns.extend(second.spawns);
    let before = mirror.mirror().clone();
    assert_eq!(
        freshness_commit(&mut mirror, batch),
        Err(ClientError::Capacity)
    );
    assert_eq!(mirror.mirror(), &before);
    assert!(mirror.observations().is_empty());
    freshness_commit(&mut mirror, live_spawn(0, 1, 3)).unwrap();
    consume_all(&mut mirror);
    freshness_commit(&mut mirror, live_state(0, 2, 3)).unwrap();
}

#[test]
fn freshness_seeded_mirrors_obey_fixed_and_selected_live_caps() {
    use client::session::ActorConfirmed;
    let epoch = SessionEpoch::try_new(1).unwrap();
    let frozen = ClientLimits::try_new().unwrap();
    for (kind, cap) in [(0, 64), (1, 32), (2, 128), (3, 4), (4, 800)] {
        let mut actors = ActorConfirmed::try_new().unwrap();
        for id in 1..=cap + 1 {
            actors =
                match kind {
                    0 => actors.with_hostile(HostileId::try_new(id).unwrap(), Dimension::OVERWORLD),
                    1 => actors.with_passive(PassiveId::try_new(id).unwrap(), Dimension::OVERWORLD),
                    2 => actors
                        .with_projectile(ProjectileId::try_new(id).unwrap(), Dimension::OVERWORLD),
                    3 => actors.with_companion(companion(id as u8), Dimension::OVERWORLD),
                    4 => actors
                        .with_drop(DropId::try_new(0, ChunkPos::new(id as i32, 0), 0, 1).unwrap()),
                    _ => unreachable!(),
                };
            if id == cap || id == cap + 1 {
                let mut parts = ConfirmedMirrorParts::pending(epoch);
                parts.actors = Some(actors.clone());
                let result = MirrorProvider::from_parts(parts, frozen);
                if id == cap {
                    assert!(result.is_ok(), "kind {kind} exact cap");
                } else {
                    assert_eq!(
                        result.err(),
                        Some(ClientError::Capacity),
                        "kind {kind} cap plus one"
                    );
                }
            }
        }
    }
    let selected = ClientLimits::try_new_with(
        frozen.queued_input_events(),
        frozen.inbound_observations(),
        frozen.inbound_bytes(),
        frozen.outbound_commands(),
        frozen.outbound_bytes(),
        frozen.prediction_journal(),
        frozen.message_work(),
        frozen.mesh_work(),
        frozen.preparation_results(),
        frozen.preparation_bytes(),
        2,
        frozen.frame_bytes(),
    )
    .unwrap();
    for actors in [
        ActorConfirmed::try_new()
            .unwrap()
            .with_remote_player(player(1), Dimension::OVERWORLD)
            .with_remote_player(player(2), Dimension::OVERWORLD)
            .with_remote_player(player(3), Dimension::OVERWORLD),
        ActorConfirmed::try_new()
            .unwrap()
            .with_hostile(HostileId::try_new(1).unwrap(), Dimension::OVERWORLD)
            .with_passive(PassiveId::try_new(1).unwrap(), Dimension::OVERWORLD)
            .with_drop(DropId::try_new(0, ChunkPos::new(0, 0), 0, 1).unwrap()),
    ] {
        let mut parts = ConfirmedMirrorParts::pending(epoch);
        parts.actors = Some(actors);
        assert_eq!(
            MirrorProvider::from_parts(parts, selected).err(),
            Some(ClientError::Capacity)
        );
    }
}
