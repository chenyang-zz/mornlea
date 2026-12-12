use super::{FLUSH_ORDER, family_keys, flush_phase};
use crate::core::contracts::{ChunkKey, SaveKey, ShutdownPhase};
use domain::{ChunkPos, Dimension, PlayerId};

/// Reads one Go production source relative to the repository root.
fn go_source(relative: &str) -> String {
    let path = format!("{}/../../../{relative}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// One-based line of the only occurrence of `needle` in `source`.
fn line_of(source: &str, needle: &str) -> usize {
    let lines: Vec<usize> = source
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(index, _)| index + 1)
        .collect();
    assert_eq!(lines.len(), 1, "{needle:?} must appear exactly once");
    lines[0]
}

fn position(phase: ShutdownPhase) -> usize {
    ShutdownPhase::successors()
        .iter()
        .position(|candidate| *candidate == phase)
        .unwrap()
}

#[test]
fn flush_order_is_the_fixed_family_subsequence() {
    let flushes: Vec<ShutdownPhase> = ShutdownPhase::successors()
        .iter()
        .copied()
        .filter(|phase| FLUSH_ORDER.contains(phase))
        .collect();
    assert_eq!(
        FLUSH_ORDER,
        [
            ShutdownPhase::FlushPlayers,
            ShutdownPhase::FlushCompanions,
            ShutdownPhase::FlushHostiles,
            ShutdownPhase::FlushPassives,
            ShutdownPhase::FlushWorld,
            ShutdownPhase::FlushMetadata,
        ]
    );
    assert_eq!(flushes, FLUSH_ORDER);
    // Players flush right after admission stops and before the final
    // tick, like Go's host flush ahead of the server shutdown.
    assert_eq!(
        position(ShutdownPhase::StopAdmission) + 1,
        position(ShutdownPhase::FlushPlayers)
    );
    assert_eq!(
        position(ShutdownPhase::FlushPlayers) + 1,
        position(ShutdownPhase::FinalTick)
    );
    // The world-side families sit contiguously between memory
    // finalization and the store sync, so no other boundary runs between
    // two of them.
    let first = position(ShutdownPhase::FlushCompanions);
    for (offset, phase) in FLUSH_ORDER[1..].iter().enumerate() {
        assert_eq!(position(*phase), first + offset);
    }
    assert_eq!(position(ShutdownPhase::FinalizeMemory) + 1, first);
    assert_eq!(
        position(ShutdownPhase::StoreSync),
        first + FLUSH_ORDER.len() - 1
    );
}

#[test]
fn flush_order_matches_go_shutdown_source() {
    // Go host shutdown flushes players, then runs the server shutdown,
    // whose barriers run companions, hostiles, passives, world (chunks
    // then metadata), store sync, the companion runtime close hook, and
    // the store close, each returning before the next starts.
    let host = go_source("server/server/host_shutdown.go");
    let server = go_source("server/server/shutdown.go");
    let world = go_source("server/server/persistence/world.go");
    // Sessions detach (unregistering each player from the engine) and
    // players flush before the server shutdown runs its final step, so
    // the saved player is the body the last ordinary step settled.
    assert_eq!(
        line_of(
            &host,
            "h.world.DetachSession(active.Session, active.Generation, network.ErrClosed)"
        ),
        78
    );
    assert_eq!(line_of(&host, "h.players.Flush(ctx)"), 83);
    assert_eq!(line_of(&host, "worldErr := h.world.Shutdown(ctx)"), 93);
    assert_eq!(
        line_of(&server, "server.engine.StepWithTunables(tickTunables)"),
        75
    );
    assert!(position(ShutdownPhase::StopAdmission) < position(ShutdownPhase::FlushPlayers));
    assert!(position(ShutdownPhase::FlushPlayers) < position(ShutdownPhase::FinalTick));
    let pinned = [
        (
            ShutdownPhase::FlushCompanions,
            "server.companions.Flush(ctx)",
            152,
        ),
        (
            ShutdownPhase::FlushHostiles,
            "server.hostiles.Flush(ctx)",
            161,
        ),
        (
            ShutdownPhase::FlushPassives,
            "server.passives.Flush(ctx)",
            169,
        ),
        (ShutdownPhase::FlushWorld, "server.world.Flush(ctx)", 175),
        (ShutdownPhase::StoreSync, "server.store.Sync(ctx)", 179),
        (
            ShutdownPhase::ReleaseAgent,
            "server.beforeStoreClose(ctx)",
            188,
        ),
        (ShutdownPhase::StoreClose, "server.store.Close()", 193),
    ];
    let mut previous_line = 75;
    let mut previous_phase = position(ShutdownPhase::FinalTick);
    for (phase, needle, line) in pinned {
        assert_eq!(line_of(&server, needle), line, "{needle}");
        assert!(line > previous_line, "Go order at {needle}");
        assert!(position(phase) > previous_phase, "Rust order at {phase:?}");
        previous_line = line;
        previous_phase = position(phase);
    }
    // Inside the Go world barrier chunks precede metadata.
    let chunks = line_of(&world, "world.flushFrozen(ctx)");
    let metadata = line_of(&world, "return world.flushMetadata(ctx)");
    assert_eq!((chunks, metadata), (196, 199));
    assert!(position(ShutdownPhase::FlushWorld) < position(ShutdownPhase::FlushMetadata));
    assert!(position(ShutdownPhase::FlushMetadata) < position(ShutdownPhase::StoreSync));
}

fn player(tag: u8) -> SaveKey {
    let mut bytes = [0u8; 16];
    bytes[0] = tag;
    bytes[6] = 0x40;
    bytes[8] = 0x80;
    SaveKey::Player(PlayerId::try_from_bytes(bytes).unwrap())
}

fn chunk(x: i32) -> SaveKey {
    SaveKey::Chunk(ChunkKey {
        dimension: Dimension::OVERWORLD,
        pos: ChunkPos::new(x, 0),
    })
}

#[test]
fn family_keys_selects_each_family_only() {
    let pending = vec![
        chunk(2),
        player(1),
        SaveKey::Hostiles,
        chunk(1),
        player(2),
        SaveKey::Companions,
    ];
    let before = pending.clone();
    assert_eq!(
        family_keys(ShutdownPhase::FlushPlayers, &pending),
        vec![player(1), player(2)]
    );
    assert_eq!(
        family_keys(ShutdownPhase::FlushWorld, &pending),
        vec![chunk(2), chunk(1)]
    );
    // Aggregate families and metadata are visited once whether or not
    // they are pending, like the unconditional Go Flush calls.
    for (phase, key) in [
        (ShutdownPhase::FlushCompanions, SaveKey::Companions),
        (ShutdownPhase::FlushHostiles, SaveKey::Hostiles),
        (ShutdownPhase::FlushPassives, SaveKey::Passives),
        (ShutdownPhase::FlushMetadata, SaveKey::Metadata),
    ] {
        assert_eq!(family_keys(phase, &pending), vec![key.clone()]);
        assert_eq!(family_keys(phase, &[]), vec![key]);
    }
    for phase in ShutdownPhase::successors() {
        if !FLUSH_ORDER.contains(phase) {
            assert!(family_keys(*phase, &pending).is_empty(), "{phase:?}");
        }
    }
    for key in &pending {
        assert!(family_keys(flush_phase(key), &pending).contains(key));
    }
    assert_eq!(
        flush_phase(&SaveKey::Metadata),
        ShutdownPhase::FlushMetadata
    );
    assert_eq!(
        flush_phase(&SaveKey::Passives),
        ShutdownPhase::FlushPassives
    );
    // Pure: the same input gives the same answer and is left untouched.
    assert_eq!(
        family_keys(ShutdownPhase::FlushWorld, &pending),
        family_keys(ShutdownPhase::FlushWorld, &pending)
    );
    assert_eq!(pending, before);
}
