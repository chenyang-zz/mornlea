use super::*;
use domain::{ChunkPos, Dimension};
use protocol::{ChunkSnapshot as WireSnapshot, ServerPacket};

fn single(block: u16) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Single,
        bits: 0,
        single: block,
        palette: vec![],
        packed: vec![],
    }
}

fn indexed(bits: u8, palette: Vec<u16>) -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Indexed,
        bits,
        single: 0,
        palette,
        packed: vec![0; 4096 / (64 / usize::from(bits))],
    }
}

fn direct() -> ContainerSnapshot {
    ContainerSnapshot {
        kind: StorageKind::Direct,
        bits: 15,
        single: 0,
        palette: vec![],
        packed: vec![0; 1024],
    }
}

fn ready(sections: Vec<ContainerSnapshot>) -> ReadyChunk {
    ReadyChunk::try_new(
        ChunkKey {
            dimension: Dimension::DEPTHS,
            pos: ChunkPos::new(-2, 3),
        },
        7,
        9,
        Chunk {
            sections,
            drops: vec![Default::default(); 32],
            furnaces: vec![Default::default(); 32],
            chests: vec![Default::default(); 16],
        },
    )
    .unwrap()
}

fn position(index: usize) -> BlockPos {
    BlockPos::new(
        -32 + (index % 16) as i32,
        -64 + (index / 256) as i32,
        48 + ((index % 256) / 16) as i32,
    )
}

fn commit(r: &mut ReadyChunk) {
    r.mark_blocks_dirty();
    r.finish_tick(false);
}

fn wire(view: &ChunkSaveView) -> (WireSnapshot, usize) {
    let (snapshot, bytes) = view.network_snapshot().unwrap();
    let ServerPacket::ChunkSnapshot(packet) =
        ServerPacket::try_from(domain::Event::ChunkSnapshot(snapshot)).unwrap()
    else {
        panic!("snapshot conversion changed packet family")
    };
    packet.validate().unwrap();
    assert_eq!(
        bytes,
        packet
            .sections
            .iter()
            .map(|s| s.payload_bytes())
            .sum::<usize>()
    );
    let logical = packet.encode_logical_checked().unwrap();
    assert_eq!(WireSnapshot::decode_logical(&logical).unwrap(), packet);
    (packet, bytes)
}

#[test]
fn air_network_charge_excludes_disk_slots_and_envelope() {
    let r = ready(vec![single(0); 24]);
    let view = r.capture(None, None);
    let (snapshot, bytes) = wire(&view);
    assert_eq!(bytes, 48);
    assert_eq!(r.payload_estimate(), Some(4096));
    assert_eq!(snapshot.dimension, Dimension::DEPTHS);
    assert_eq!(
        (snapshot.chunk_x, snapshot.chunk_z, snapshot.revision),
        (-2, 3, 9)
    );
    assert!(snapshot.sections.iter().all(|s| s.single == 0));
    assert!(snapshot.logical_size() > bytes);
}

#[test]
fn untouched_loaded_storage_survives_equal_writes_and_slot_commits() {
    let mut sections = vec![single(0); 24];
    sections[0] = single(89);
    sections[1] = indexed(4, vec![2, 1, 0, 89]);
    sections[2] = indexed(8, (0..90).rev().collect());
    sections[3] = direct();
    sections[3].packed[0] = 1 | (17 << 15) | (89 << 45);
    let mut r = ready(sections.clone());
    let before = r.capture(None, None);
    for section in 0..24 {
        let p = position(section * 4096);
        r.set_block(p, r.block(p).unwrap());
    }
    r.finish_tick(true);
    let mut drops = DropState::new(r.key, [Default::default(); 32]);
    drops.slots[31].generation = 19;
    drops.slots[31].age_ticks = 123;
    let after = r.capture(Some(&drops), None);
    let (initial, bytes) = wire(&before);
    let (current, current_bytes) = wire(&after);
    assert_eq!(initial.sections, current.sections);
    assert_eq!(bytes, current_bytes);
    assert_eq!((initial.revision, current.revision), (9, 10));
    for (i, source) in sections.iter().enumerate() {
        let section = &current.sections[i];
        assert_eq!(section.y, i as i32);
        assert_eq!(section.single, source.single);
        assert_eq!(section.bits, source.bits);
        assert_eq!(section.palette, source.palette);
        assert_eq!(section.packed, source.packed);
        assert_eq!(section.storage.wire(), source.kind as u8);
    }
    assert_eq!(after.materialize().chunk.drops[31].age_ticks, 123);
}

#[test]
fn changed_sections_pack_first_appearance_in_yzx_order_across_words() {
    let mut r = ready(vec![single(0); 24]);
    for (i, block) in [(0, 1), (15, 17), (16, 2), (255, 3), (256, 4), (4095, 89)] {
        r.set_block(position(i), block);
    }
    commit(&mut r);
    let view = r.capture(None, None);
    let (packet, bytes) = wire(&view);
    let s = &packet.sections[0];
    assert_eq!(
        (s.bits, s.palette.as_slice()),
        (4, &[1, 0, 17, 2, 3, 4, 89][..])
    );
    assert_eq!(s.packed.len(), 256);
    assert_eq!(s.packed[0], 0x2111_1111_1111_1110);
    assert_eq!(s.packed[1], 0x1111_1111_1111_1113);
    assert_eq!(s.packed[15], 0x4111_1111_1111_1111);
    assert_eq!(s.packed[16], 0x1111_1111_1111_1115);
    assert_eq!(s.packed[255], 0x6111_1111_1111_1111);
    assert_eq!(bytes, 2048 + 14 + 46);
    let disk = view.materialize();
    assert_eq!(disk.chunk.sections[0].kind, StorageKind::Direct);
    assert_eq!(disk.chunk.sections[0].bits, 15);
    let snapshot = view.network_snapshot().unwrap().0;
    for i in 0..4096 {
        assert_eq!(snapshot.sections()[0].block_at(i), r.block(position(i)));
    }
}

#[test]
fn palette_width_boundary_and_uniform_downgrade_keep_old_captures() {
    let mut r = ready(vec![single(0); 24]);
    for i in 0..15 {
        r.set_block(position(i), (i + 1) as u16);
    }
    commit(&mut r);
    let narrow = r.capture(None, None);
    r.set_block(position(15), 16);
    commit(&mut r);
    let wide = r.capture(None, None);
    for i in 0..4096 {
        r.set_block(position(i), 1);
    }
    commit(&mut r);
    let uniform = r.capture(None, None);
    assert_ne!(narrow, wide);
    assert_eq!(narrow, narrow.clone());
    let (narrow_packet, narrow_bytes) = wire(&narrow);
    let (wide_packet, wide_bytes) = wire(&wide);
    let (uniform_packet, uniform_bytes) = wire(&uniform);
    assert_eq!(narrow_packet.sections[0].bits, 4);
    assert_eq!(
        narrow_packet.sections[0].palette,
        (1..16).chain([0]).collect::<Vec<_>>()
    );
    assert_eq!(wide_packet.sections[0].bits, 8);
    assert_eq!(
        wide_packet.sections[0].palette,
        (1..17).chain([0]).collect::<Vec<_>>()
    );
    assert_eq!(wide_packet.sections[0].packed[0], 0x0706_0504_0302_0100);
    assert_eq!(wide_packet.sections[0].packed[1], 0x0f0e_0d0c_0b0a_0908);
    assert_eq!((narrow_bytes, wide_bytes, uniform_bytes), (2126, 4176, 48));
    assert_eq!(uniform_packet.sections[0].single, 1);
    assert_eq!(
        (
            narrow_packet.revision,
            wide_packet.revision,
            uniform_packet.revision
        ),
        (10, 11, 12)
    );
    assert_eq!(wire(&narrow).0, narrow_packet);
    assert_eq!(wire(&wide).0, wide_packet);
}

#[test]
fn reverted_loaded_section_remains_in_changed_union_across_commits() {
    let mut sections = vec![single(0); 24];
    sections[0] = direct();
    let mut r = ready(sections);
    let loaded = r.capture(None, None);
    r.set_block(position(0), 1);
    commit(&mut r);
    let changed = r.capture(None, None);
    r.set_block(position(0), 0);
    commit(&mut r);
    let reverted = r.capture(None, None);
    r.finish_tick(true);
    assert_eq!(wire(&loaded).0.sections[0].bits, 15);
    assert_eq!(wire(&changed).0.sections[0].palette, [1, 0]);
    assert_eq!(wire(&reverted).1, 48);
    assert_eq!(wire(&r.capture(None, None)).0.sections[0].single, 0);
    assert_eq!(wire(&reverted).0.revision, 11);
    assert_eq!(reverted.materialize().chunk.sections[0].bits, 15);
}

#[test]
fn invalid_private_captures_refuse_before_expansion_preserving_legacy_pages() {
    let mut r = ready(vec![single(0); 24]);
    let valid = r.capture(None, None);
    r.set_block(position(0), 32767);
    commit(&mut r);
    let invalid = r.capture(None, None);
    r.set_block(position(0), 1);
    commit(&mut r);
    let repaired = r.capture(None, None);
    let mut clean = ready(vec![single(0); 24]);
    clean.generation = 0;
    let zero_generation = clean.capture(None, None);
    clean.generation = 7;
    clean.revision = 0;
    let zero_revision = clean.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    reset_materializations();
    for capture in [&invalid, &repaired, &zero_generation, &zero_revision] {
        assert_eq!(
            capture.network_snapshot(),
            Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            })
        );
    }
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!(materializations(), 0);
    assert_eq!(invalid.revision(), 10);
    assert_eq!(
        section_block(&invalid.materialize().chunk.sections[0], 0),
        32767
    );
    assert_eq!(
        section_block(&repaired.materialize().chunk.sections[0], 0),
        1
    );
    assert_eq!(wire(&valid).1, 48);
}

#[test]
fn all_section_changes_and_ready_clones_preserve_network_union() {
    let mut r = ready(vec![single(0); 24]);
    for section in 0..24 {
        r.set_block(position(section * 4096 + 4095), 89);
    }
    commit(&mut r);
    let cloned = r.clone();
    let view = cloned.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    let (packet, bytes) = wire(&view);
    assert_eq!(bytes, 24 * 2052);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 24 * 4096);
    for section in &packet.sections {
        assert_eq!(section.palette, [0, 89]);
        assert_eq!(section.bits, 4);
        assert_eq!(&section.packed[..255], &[0; 255]);
        assert_eq!(section.packed[255], 1 << 60);
    }
    assert_eq!(wire(&r.capture(None, None)).0, packet);
}

#[test]
fn checked_section_validation_refuses_malformed_private_sources() {
    let r = ready(vec![single(0); 24]);
    let mut malformed_indexed = indexed(4, vec![0, 1]);
    malformed_indexed.packed[0] = 2;
    let mut malformed_direct = direct();
    malformed_direct.packed[0] = 1 << 60;
    for source in [
        single(90),
        indexed(8, vec![0, 0]),
        malformed_indexed,
        malformed_direct,
    ] {
        let mut capture = r.capture(None, None);
        let inner = Arc::get_mut(&mut capture.0).unwrap();
        Arc::make_mut(&mut inner.base).sections[0] = source;
        assert_eq!(
            capture.network_snapshot(),
            Err(ServerError::InvalidInput {
                field: "chunk_network_snapshot",
            })
        );
    }
}

#[test]
fn ordinary_writes_commits_and_captures_do_no_network_expansion() {
    let mut r = ready(vec![single(0); 24]);
    let pinned = r.capture(None, None);
    NETWORK_EXPANSIONS.with(|count| count.set(0));
    PAGE_WORK.with(|count| count.set((0, 0, 0, 0)));
    reset_payload_work();
    reset_ready_clones();
    reset_materializations();
    r.set_block(position(0), 1);
    r.set_block(position(1), 1);
    r.set_block(position(1), 1);
    commit(&mut r);
    let view = r.capture(None, None);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!((ready_clones(), materializations()), (0, 0));
    assert_eq!(PAGE_WORK.with(std::cell::Cell::get), (10, 1, 128, 30));
    assert_eq!(payload_work(), (0, 2, 0, 90));
    assert_eq!(Arc::strong_count(&r.frequencies[0]), 1);
    assert_eq!(wire(&pinned).1, 48);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 0);
    assert_eq!(wire(&view).1, 2098);
    assert_eq!(NETWORK_EXPANSIONS.with(std::cell::Cell::get), 4096);
    assert_eq!((ready_clones(), materializations()), (0, 0));
    assert_eq!(payload_work(), (0, 2, 0, 90));
}

struct OracleRoot(std::path::PathBuf);
impl OracleRoot {
    fn new() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let root = Self(std::env::temp_dir().join(format!(
                "mornlea-network-go-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
            )));
        std::fs::create_dir(&root.0).unwrap();
        root
    }
}
impl Drop for OracleRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct GoOracleChild {
    child: std::process::Child,
    group: i32,
    collected: bool,
}
impl GoOracleChild {
    fn spawn(mut command: std::process::Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let mut child = command.process_group(0).spawn()?;
            let group = i32::try_from(child.id()).ok().filter(|id| *id > 0);
            let Some(group) = group else {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other("invalid owned Go process group"));
            };
            Ok(Self {
                child,
                group,
                collected: false,
            })
        }
        #[cfg(not(unix))]
        {
            let _ = &mut command;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "safe Go oracle process group cleanup requires Unix",
            ))
        }
    }

    fn wait_bounded(
        &mut self,
        stdout: &std::path::Path,
        stderr: &std::path::Path,
        timeout: std::time::Duration,
        stdout_bound: u64,
        stderr_bound: u64,
        status: &std::path::Path,
    ) -> Result<u8, &'static str> {
        use std::io::Read;
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + timeout;
        loop {
            if std::fs::metadata(stdout).unwrap().len() > stdout_bound {
                return Err("Go stdout exceeded its bound");
            }
            if std::fs::metadata(stderr).unwrap().len() > stderr_bound {
                return Err("Go stderr exceeded its bound");
            }
            match std::fs::File::open(status) {
                Ok(file) => {
                    let mut bytes = Vec::new();
                    file.take(17)
                        .read_to_end(&mut bytes)
                        .map_err(|_| "actual Go status read failed")?;
                    if bytes.len() > 16 {
                        return Err("actual Go status exceeded its bound");
                    }
                    if !bytes.is_empty() {
                        let value = bytes
                            .strip_suffix(b"\n")
                            .filter(|digits| {
                                !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
                            })
                            .and_then(|digits| std::str::from_utf8(digits).ok())
                            .and_then(|digits| digits.parse::<u8>().ok())
                            .ok_or("actual Go status is invalid")?;
                        return Ok(value);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err("actual Go status read failed"),
            }
            if Instant::now() >= deadline {
                return Err("actual Go helper timed out");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn retire(&mut self) -> std::io::Result<()> {
        if !self.collected {
            let group_result = terminate_oracle_group(self.group);
            let _ = self.child.kill();
            let status = self.child.wait()?;
            self.collected = true;
            group_result?;
            #[cfg(not(unix))]
            let _ = status;
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if status.signal() != Some(9) {
                    return Err(std::io::Error::other(
                        "Go oracle runner exited before cancellation",
                    ));
                }
            }
        }
        Ok(())
    }
}

// The runner keeps the group leader and its stdin pipe owned after the
// actual Go command completes. Status-file polling never reaps that leader;
// Go receives only /dev/null, so it cannot consume the lifetime fence.
fn oracle_command(
    source: &std::path::Path,
    status: &std::path::Path,
    stdout: &std::path::Path,
    stderr: &std::path::Path,
) -> std::process::Command {
    use std::{
        fs,
        process::{Command, Stdio},
    };
    let mut command = Command::new("bash");
    command.args(["--noprofile", "--norc", "-c",
            "go run \"$1\" </dev/null; oracle_status=$?; printf '%s\\n' \"$oracle_status\" > \"$2\"; IFS= read -r _owner_hold || :", "_"])
            .arg(source).arg(status).env_remove("BASH_ENV")
            .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."))
            .stdin(Stdio::piped()).stdout(fs::File::create(stdout).unwrap())
            .stderr(fs::File::create(stderr).unwrap());
    command
}
impl Drop for GoOracleChild {
    fn drop(&mut self) {
        if let Err(error) = self.retire() {
            eprintln!("owned Go oracle cleanup failed: {error}");
        }
    }
}

// Negative group IDs are accepted only from this child's checked positive
// identity; the signaling subprocess owns its own one-second deadline.
fn terminate_oracle_group(group: i32) -> std::io::Result<()> {
    use std::{
        io,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    if group <= 0 {
        return Err(io::Error::other("invalid owned Go process group"));
    }
    let mut signal = Command::new("bash")
        .args([
            "--noprofile",
            "--norc",
            "-c",
            "kill -KILL -- \"-$1\" 2>/dev/null || ! kill -0 -- \"-$1\" 2>/dev/null",
            "_",
        ])
        .arg(group.to_string())
        .env_remove("BASH_ENV")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(1);
    let result = loop {
        match signal.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other("owned Go process group kill refused"))
                };
            }
            Err(error) => break Err(error),
            Ok(None) if Instant::now() >= deadline => {
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "owned Go process group kill timed out",
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let _ = signal.kill();
    let _ = signal.wait();
    result
}

#[cfg(target_os = "linux")]
#[test]
fn actual_go_oracle_descendants_retire_on_success_refusal_and_unwind() {
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let terminated = |pid: u32| match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => matches!(
            stat.rsplit_once(')').unwrap().1.split_whitespace().next(),
            Some("Z" | "X")
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => panic!("probe process observation failed: {error}"),
    };
    for mode in [
        "timeout",
        "stdout",
        "stderr",
        "success",
        "unwind",
        "status-overflow",
        "status-invalid",
        "leader-exit",
    ] {
        let root = OracleRoot::new();
        let source = root.0.join("main.go");
        let marker = root.0.join("descendant");
        let stdout = root.0.join("stdout");
        let stderr = root.0.join("stderr");
        let status = root.0.join("exit-status");
        fs::write(&source, r#"package main
import ("fmt"; "os"; "os/exec"; "strconv"; "time")
func main() {
 pid := os.Getpid()
 if os.Getenv("MORNLEA_ORACLE_PROBE_MODE") == "success" {
  child := exec.Command("sleep", "60")
  if err := child.Start(); err != nil { panic(err) }
  pid = child.Process.Pid
 }
 if err := os.WriteFile(os.Getenv("MORNLEA_ORACLE_PROBE_MARKER"), []byte(strconv.Itoa(pid)), 0600); err != nil { panic(err) }
 fmt.Print("actual descendant stdout")
 fmt.Fprint(os.Stderr, "actual descendant stderr")
 if os.Getenv("MORNLEA_ORACLE_PROBE_MODE") != "success" { time.Sleep(time.Minute) }
}
"#).unwrap();
        let mut command = oracle_command(&source, &status, &stdout, &stderr);
        command
            .env("MORNLEA_ORACLE_PROBE_MARKER", &marker)
            .env("MORNLEA_ORACLE_PROBE_MODE", mode);
        let mut owner = GoOracleChild::spawn(command).expect("actual Go compiler required");
        let deadline = Instant::now() + Duration::from_secs(120);
        let descendant = loop {
            if let Ok(text) = fs::read_to_string(&marker)
                && !text.is_empty()
            {
                break text
                    .parse::<u32>()
                    .expect("actual descendant marker contains PID");
            }
            assert!(
                Instant::now() < deadline,
                "actual Go descendant marker timed out"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(
            !terminated(descendant),
            "probe must observe a live actual descendant"
        );
        match mode {
            "status-overflow" => fs::write(&status, [b'9'; 17]).unwrap(),
            "status-invalid" => fs::write(&status, b"invalid\n").unwrap(),
            "leader-exit" => owner.child.kill().unwrap(),
            _ => (),
        }
        let start = Instant::now();
        let parent_collected = if mode == "unwind" {
            let parent = owner.child.id();
            let result = std::panic::catch_unwind(move || {
                let _owned = owner;
                panic!("force owned Go helper unwind");
            });
            assert!(result.is_err());
            !std::path::Path::new(&format!("/proc/{parent}")).exists()
        } else {
            let outcome = owner.wait_bounded(
                &stdout,
                &stderr,
                Duration::from_millis(100),
                if mode == "stdout" { 0 } else { 1024 },
                if mode == "stderr" { 0 } else { 1024 },
                &status,
            );
            match mode {
                "timeout" | "leader-exit" => {
                    assert_eq!(outcome.unwrap_err(), "actual Go helper timed out")
                }
                "stdout" => assert_eq!(outcome.unwrap_err(), "Go stdout exceeded its bound"),
                "stderr" => assert_eq!(outcome.unwrap_err(), "Go stderr exceeded its bound"),
                "success" => assert_eq!(outcome.unwrap(), 0),
                "status-overflow" => {
                    assert_eq!(outcome.unwrap_err(), "actual Go status exceeded its bound")
                }
                "status-invalid" => {
                    assert_eq!(outcome.unwrap_err(), "actual Go status is invalid")
                }
                _ => unreachable!(),
            }
            owner.retire().unwrap();
            owner.collected && owner.child.try_wait().unwrap().is_some()
        };
        let deadline = Instant::now() + Duration::from_millis(500);
        while !terminated(descendant) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let descendant_terminated = terminated(descendant);
        // A Linux zombie has released resources; only the owned outer
        // supervisor may collect an adopted descendant. The group guard
        // retires ownership before the private root can be removed.
        println!(
            "actual Go mode={mode} descendant_terminated={descendant_terminated} parent_collected={parent_collected}"
        );
        assert!(parent_collected, "direct Go parent was not collected");
        assert!(
            descendant_terminated,
            "parent-only cleanup left actual descendant live ({mode})"
        );
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "oracle retirement exceeded its bound"
        );
    }
}

fn go_reports() -> serde_json::Value {
    use std::{fs, io::Read, time::Duration};
    let root = OracleRoot::new();
    let source = root.0.join("main.go");
    let program = r#"package main
import (
 "encoding/json"
 "os"
 "github.com/channing771/mornlea/packages/shared/core"
 "github.com/channing771/mornlea/packages/shared/network"
 "github.com/channing771/mornlea/packages/shared/world"
 "github.com/channing771/mornlea/packages/server/server"
)
type report struct {
 Snapshot network.ChunkSnapshot
 PayloadBytes int
 DiskPayloadBytes int
}
func main() {
 c := world.NewChunk(core.ChunkPos{X:-2, Z:3})
 revision := uint64(9)
 reports := []report{}
 record := func() {
  snapshot, err := server.BuildChunkSnapshot(core.Depths, c, revision)
  if err != nil { panic(err) }
  for i := range snapshot.Sections {
   s := &snapshot.Sections[i]
   if s.Palette == nil { s.Palette = []core.BlockID{} }
   if s.Packed == nil { s.Packed = []uint64{} }
  }
  reports = append(reports, report{snapshot, snapshot.PayloadBytes(), c.PayloadBytes()})
 }
 record()
 palette := make([]core.BlockID,90)
 for i := range palette { palette[i] = core.BlockID(i) }
 loaded, err := world.NewPalettedContainerFromSnapshot(world.ContainerSnapshot{
  Kind:world.StorageIndexed, Bits:8, Palette:palette, Packed:make([]uint64,512),
 })
 if err != nil { panic(err) }; c.Section(1).Blocks = loaded
 loaded, err = world.NewPalettedContainerFromSnapshot(world.ContainerSnapshot{
  Kind:world.StorageDirect, Bits:15, Packed:make([]uint64,1024),
 })
 if err != nil { panic(err) }; c.Section(2).Blocks = loaded
 record()
 b := c.Section(0).Blocks
 b.Set(0,0,0,1); b.Compact(); revision++; record()
 b.Set(1,0,0,17); b.Compact(); revision++; record()
 for i:=0;i<90;i++ { b.Set(i%16,i/256,(i%256)/16,core.BlockID(89-i)) }
 b.Compact(); revision++; record()
 for i:=0;i<4096;i++ { b.Set(i%16,i/256,(i%256)/16,1) }
 b.Compact(); revision++; record()
 c.Section(1).Blocks.Set(0,0,0,1); c.Section(1).Blocks.Compact(); revision++; record()
 c.Section(2).Blocks.Set(0,0,0,1); c.Section(2).Blocks.Compact(); revision++; record()
 if err := json.NewEncoder(os.Stdout).Encode(reports); err != nil { panic(err) }
}
"#;
    fs::write(&source, program).unwrap();
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let stdout = root.0.join("stdout");
    let stderr = root.0.join("stderr");
    let exit_status = root.0.join("exit-status");
    println!(
        "actual command: go run {} (cwd {})\n{program}",
        source.display(),
        repository.display()
    );
    let command = oracle_command(&source, &exit_status, &stdout, &stderr);
    let mut child = GoOracleChild::spawn(command).expect("actual Go compiler is required");
    let status = child
        .wait_bounded(
            &stdout,
            &stderr,
            Duration::from_secs(120),
            1024 * 1024,
            4096,
            &exit_status,
        )
        .expect("actual Go helper report refused");
    child
        .retire()
        .expect("retire owned Go helper before private file cleanup");
    println!(
        "actual Go exit status: {status}; runner={} owned_group={}",
        child.child.id(),
        child.group
    );
    let bounded_text = |path: &std::path::Path, bound: u64| {
        let mut text = String::new();
        fs::File::open(path)
            .unwrap()
            .take(bound + 1)
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.len() as u64 <= bound, "Go report exceeded its bound");
        text
    };
    let error = bounded_text(&stderr, 4096);
    assert_eq!(status, 0, "Go helper failed: {error}");
    let output = bounded_text(&stdout, 1024 * 1024);
    println!("actual Go output: {output}");
    serde_json::from_str(&output).expect("actual Go helper returned invalid JSON")
}

fn report(packet: &WireSnapshot, bytes: usize) -> serde_json::Value {
    serde_json::json!({
        "Snapshot": {
            "Dimension": packet.dimension.get(),
            "Chunk": {"X":packet.chunk_x, "Z":packet.chunk_z},
            "Revision": packet.revision,
            "Sections": packet.sections.iter().map(|s| serde_json::json!({
                "Y":s.y, "Storage":s.storage.wire(), "Single":s.single,
                "Bits":s.bits, "Palette":s.palette, "Packed":s.packed,
            })).collect::<Vec<_>>(),
        },
        "PayloadBytes":bytes,
    })
}

#[test]
fn actual_unchanged_go_build_snapshot_matches_every_captured_stage() {
    let actual = go_reports();
    let actual = actual
        .as_array()
        .expect("actual Go report must be a stage array");
    assert_eq!(actual.len(), 8);
    let air = ready(vec![single(0); 24]);
    let mut sections = vec![single(0); 24];
    sections[1] = indexed(8, (0..90).collect());
    sections[2] = direct();
    let mut r = ready(sections);
    let mut captures = vec![air.capture(None, None), r.capture(None, None)];
    let mut disk_estimates = vec![
        air.payload_estimate().unwrap(),
        r.payload_estimate().unwrap(),
    ];
    let mut record = |r: &ReadyChunk| {
        captures.push(r.capture(None, None));
        disk_estimates.push(r.payload_estimate().unwrap());
    };
    r.set_block(position(0), 1);
    commit(&mut r);
    record(&r);
    r.set_block(position(1), 17);
    commit(&mut r);
    record(&r);
    for i in 0..90 {
        r.set_block(position(i), (89 - i) as u16);
    }
    commit(&mut r);
    record(&r);
    for i in 0..4096 {
        r.set_block(position(i), 1);
    }
    commit(&mut r);
    record(&r);
    r.set_block(position(4096), 1);
    commit(&mut r);
    record(&r);
    r.set_block(position(8192), 1);
    commit(&mut r);
    record(&r);
    for (i, capture) in captures.iter().enumerate() {
        let (packet, bytes) = wire(capture);
        let mut expected = report(&packet, bytes);
        expected["DiskPayloadBytes"] = serde_json::json!(disk_estimates[i]);
        assert_eq!(expected, actual[i], "actual Go snapshot stage {i}");
    }
    let (stone, _) = wire(&captures[2]);
    assert_eq!(stone.sections[0].bits, 4);
    assert_eq!(stone.sections[0].palette, [1, 0]);
    let disk = captures[2].materialize();
    assert_eq!(
        (disk.chunk.sections[0].kind, disk.chunk.sections[0].bits),
        (StorageKind::Direct, 15)
    );
    println!("first-cell stone: accepted disk Direct15; actual Go network Indexed4 palette [1, 0]");
}
