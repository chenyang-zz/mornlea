use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use mornlea_server::contracts::{
    DiskBackend, LoadedValue, OwnedSnapshot, SaveKey, SaveRequest, SaveTicket, SaveUrgency,
    SaveValue,
};
use mornlea_server::store::disk::{DiskOptions, DiskStore};
use mornlea_storage::{
    HOSTILE_CURRENT_SCHEMA, HostileMob, HostileMobsSave, METADATA_CURRENT_VERSION, Metadata,
    MetadataChunkPos, PASSIVE_CURRENT_SCHEMA, PassiveMob, PassiveMobsSave, PlayerId,
    hostile_mobs_encoded_len, passive_mobs_encoded_len,
};

const HOSTILE_FILE: &str = "hostile_mobs.bin";
const PASSIVE_FILE: &str = "passive_mobs.bin";
const HOSTILE_ID: u64 = 91;
const PASSIVE_ID: u64 = 92;
const REVISION: u64 = 23;

#[test]
fn serve_restores_and_saves_existing_mobs() {
    let world = World::with_saved_mobs();
    let output = run_serve(&world.0);
    assert!(output.status.success(), "{output:?}");

    let mut disk = open_disk(&world.0);
    let LoadedValue::Hostiles(hostiles) = disk.load(SaveKey::Hostiles).unwrap() else {
        panic!("expected hostile save");
    };
    let LoadedValue::Passives(passives) = disk.load(SaveKey::Passives).unwrap() else {
        panic!("expected passive save");
    };
    assert_eq!(hostiles.records.len(), 1);
    assert_eq!(hostiles.records[0].id, HOSTILE_ID);
    assert_eq!(hostiles.records[0].kind, 1);
    assert_eq!(hostiles.records[0].health, 12);
    assert!(hostiles.revision > REVISION);
    assert_eq!(passives.records.len(), 1);
    assert_eq!(passives.records[0].id, PASSIVE_ID);
    assert_eq!(passives.records[0].health, 17);
    assert!(passives.revision > REVISION);
    disk.close().unwrap();
}

#[test]
fn serve_refuses_and_preserves_invalid_mob_saves() {
    for (file, peer, family, schema) in [
        (
            HOSTILE_FILE,
            PASSIVE_FILE,
            "hostiles",
            HOSTILE_CURRENT_SCHEMA,
        ),
        (
            PASSIVE_FILE,
            HOSTILE_FILE,
            "passives",
            PASSIVE_CURRENT_SCHEMA,
        ),
    ] {
        for failure in ["Corrupt", "FutureVersion"] {
            let world = World::with_saved_mobs();
            let file = world.0.join(file);
            let peer = world.0.join(peer);
            let mut bytes = fs::read(&file).unwrap();
            let peer_bytes = fs::read(&peer).unwrap();
            if failure == "FutureVersion" {
                bytes[8..12].copy_from_slice(&(schema + 1).to_le_bytes());
            } else {
                bytes.pop();
            }
            fs::write(&file, &bytes).unwrap();

            let output = run_serve(&world.0);
            assert!(!output.status.success(), "{output:?}");
            assert!(!String::from_utf8_lossy(&output.stdout).contains("serve ready"));
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(&format!(
                    "Storage {{ family: {family:?}, kind: {failure} }}"
                )),
                "{output:?}"
            );
            assert_eq!(fs::read(file).unwrap(), bytes);
            assert_eq!(fs::read(peer).unwrap(), peer_bytes);
        }
    }
}

fn run_serve(world: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mornlea-server"))
        .env("HOME", world)
        .env("XDG_CONFIG_HOME", world)
        .env("AppData", world)
        .args(["--serve", "--world"])
        .arg(world)
        .args(["--listen", "127.0.0.1:0", "--max-ticks", "3"])
        .output()
        .unwrap()
}

struct World(PathBuf);

impl World {
    fn with_saved_mobs() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("mornlea-mobs-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let world = Self(path);
        let mut disk = open_disk(&world.0);
        let hostiles = HostileMobsSave {
            revision: REVISION,
            records: vec![HostileMob {
                id: HOSTILE_ID,
                dimension: 0,
                position: [8.5, 120.0, 8.5],
                velocity: [0.0; 3],
                on_ground: false,
                yaw: 0.0,
                health: 12,
                attack_cooldown: 0,
                hurt_cooldown: 0,
                burn_cooldown: 20,
                has_target: false,
                player_id: PlayerId::from_bytes([0; 16]),
                next_repath_ticks: 0,
                distant_ticks: 0,
                kind: 1,
            }],
        };
        let passives = PassiveMobsSave {
            revision: REVISION,
            records: vec![PassiveMob {
                id: PASSIVE_ID,
                dimension: 0,
                position: [10.5, 120.0, 10.5],
                velocity: [0.0; 3],
                on_ground: false,
                yaw: 0.0,
                health: 17,
            }],
        };
        let snapshots = vec![
            OwnedSnapshot::try_new(
                SaveKey::Hostiles,
                REVISION,
                hostile_mobs_encoded_len(&hostiles).unwrap(),
                SaveUrgency::Autosave,
                SaveValue::Hostiles(hostiles),
            )
            .unwrap(),
            OwnedSnapshot::try_new(
                SaveKey::Passives,
                REVISION,
                passive_mobs_encoded_len(&passives).unwrap(),
                SaveUrgency::Autosave,
                SaveValue::Passives(passives),
            )
            .unwrap(),
        ];
        let completion = disk.write(
            SaveTicket::try_from_raw(1).unwrap(),
            SaveRequest { snapshots },
        );
        assert_eq!(completion.error, None);
        disk.close().unwrap();
        world
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_disk(world: &Path) -> DiskStore {
    DiskStore::open(
        world,
        DiskOptions {
            region_handle_cap: 1,
            create: Metadata {
                format_version: METADATA_CURRENT_VERSION,
                seed: 42,
                spawn_dimension: 0,
                spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
                world_time_ticks: 13_000,
                day_phase_offset: 0,
                weather_kind: 0,
                weather_ticks_remaining: 0,
                depths_spawn_anchor: MetadataChunkPos { x: 0, z: 0 },
                depths_seed_salt: 0,
                difficulty: 0,
            },
        },
    )
    .unwrap()
}
