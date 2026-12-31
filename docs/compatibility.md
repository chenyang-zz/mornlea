# Compatibility contracts

Mornlea does not maintain backward compatibility across development builds. Build and deploy matching server, client, C ABI, and Godot extension artifacts together.

## Wire protocol

The binary protocol uses a single unversioned layout defined in [../crates/protocol/src/registry.rs](../crates/protocol/src/registry.rs). There is no protocol version number, version-negotiation handshake, or downgrade decoder.

- Connections begin directly with `LoginStart` and receive `LoginSuccess` or `LoginReject`. `LoginSuccess` is a 25-byte payload carrying `player_id` (16 bytes), `world_seed` (`u64`), and `world_preset` (`u8`: `0` default, `1` flat). Unknown preset IDs fail decode with `InvalidEnum`.
- `ChunkSnapshot` stores 24 block section containers followed by 24 4x4x4 biome sections (`Single` 2 bytes or `Dense` 65 bytes) inside its zstd payload ([../crates/protocol/src/chunk_snapshot/biomes.rs](../crates/protocol/src/chunk_snapshot/biomes.rs)). Valid biome IDs are `0` through `10` (`Plains`, `Forest`, `BirchForest`, `Taiga`, `Desert`, `SnowyPlains`, `Swamp`, `Ocean`, `Beach`, `Mountains`, and `Depths`).
- `PlayerState` uses a fixed 100-byte layout ([../crates/protocol/src/player/state.rs](../crates/protocol/src/player/state.rs)) containing float mining progress (`mining_active`, `mining_target`, `mining_progress`, `mining_harvestable`), `day_phase_offset` (`0` to `23999`), `attack_ticker` (`0` to `32`), and `freeze_ticks` (`0` to `140`). The client computes display time as `(world_time_ticks + day_phase_offset) % 24000`, and only world metadata persists `day_phase_offset`.
- `HostileSpawn` and `HostileState` carry hostile `kind` values `0` (nightwalker), `1` (bone thrower), and `2` (creeper) ([../crates/protocol/src/hostile/spawn.rs](../crates/protocol/src/hostile/spawn.rs) and [../crates/protocol/src/hostile/state.rs](../crates/protocol/src/hostile/state.rs)).
- `PassiveSpawn` uses a 30-byte record per mob with `kind` (`0` for cow, `1` for chicken) ([../crates/protocol/src/passive/spawn.rs](../crates/protocol/src/passive/spawn.rs)), and `PassiveState` uses a 37-byte record per mob with no grazing flag ([../crates/protocol/src/passive/state.rs](../crates/protocol/src/passive/state.rs)).
- `FallingBlockSpawn` (ID `32`), `FallingBlockState` (ID `33`), and `FallingBlockDespawn` (ID `34`) transmit Play-phase server-to-client batches of 1 to 128 falling block records ordered by strictly increasing `u64` IDs ([../crates/protocol/src/falling_block/spawn.rs](../crates/protocol/src/falling_block/spawn.rs), [../crates/protocol/src/falling_block/state.rs](../crates/protocol/src/falling_block/state.rs), and [../crates/protocol/src/falling_block/despawn.rs](../crates/protocol/src/falling_block/despawn.rs)). Records use 38 bytes for spawn (`id`, registered `block_state`, `dimension`, `position`, and `velocity`), 32 bytes for state (`id`, `position`, and `velocity`), and 8 bytes for despawn (`id`).
- `PrimedTntSpawn` (ID `35`), `PrimedTntState` (ID `36`), and `PrimedTntDespawn` (ID `37`) transmit Play-phase server-to-client batches of 1 to 128 primed TNT records ordered by strictly increasing `u64` IDs ([../crates/protocol/src/primed_tnt/spawn.rs](../crates/protocol/src/primed_tnt/spawn.rs), [../crates/protocol/src/primed_tnt/state.rs](../crates/protocol/src/primed_tnt/state.rs), and [../crates/protocol/src/primed_tnt/despawn.rs](../crates/protocol/src/primed_tnt/despawn.rs)). Records use 38 bytes for spawn (`id`, `dimension`, `position`, `velocity`, and `fuse`), 34 bytes for state (`id`, `position`, `velocity`, and `fuse`), and 8 bytes for despawn (`id`).
- `ItemStack` uses a 5-byte fixed layout (`item: u16`, `count: u8`, `durability: u16`) for plain stacks ([../crates/protocol/src/item_stack/mod.rs](../crates/protocol/src/item_stack/mod.rs)). When optional `ItemComponents` are present, `ITEM_HAS_COMPONENTS_BIT` (`0x8000`) is set on the item `u16` and followed by a length-prefixed tag-length-value payload capped at `MAX_ITEM_COMPONENTS_WIRE_BYTES` (`8192`) bytes and container nesting depth `<= 4`. Component tags `1..=10` cover `enchantments`, `stored_enchantments`, `custom_name`, `repair_cost`, `potion_contents`, `container`, `trim`, `dyed_color`, `use_cooldown`, and `custom`.
- `ItemCooldown` (ID `38`) transmits Play-phase server-to-client cooldown updates ([../crates/protocol/src/item_cooldown.rs](../crates/protocol/src/item_cooldown.rs)). It carries a group tag (`0` for `u16` registered item ID, `1` for length-prefixed `ResourceId` string) and `duration_ticks: u32`, where `0` clears the group.
- `saturation_zero` is a transient hint bit that is never saved. Saturation and exhaustion remain server-only values with no wire fields.
- Clients send input intent only. The server resolves all outcomes authoritatively.

## Rust save format

`crates/server` is the sole world writer, using codecs in `crates/storage`. World metadata (`MCGM`, 77 bytes total with a 65-byte payload), players, companions, hostile mobs, passive mobs, chunks, and region indexes each use one unversioned layout. Metadata stores the world seed at payload offset `0..8` and appends `world_preset` (`u8`), `generate_structures` (`u8`, `0`/`1`), and `bonus_chest` (`u8`, `0`/`1`) at payload offsets `62..65`. Chunk records (`MCGC`) persist 24 4x4x4 biome sections (`Single` or `Dense`) between the block sections and the drop, furnace, and chest tables. Player, companion, and chunk (`DropSlot`, `FurnaceSlot`, `ChestSlot`) item stacks persist optional `ItemComponents` with the same `0x8000` flag and tag-length-value format when non-empty ([../crates/storage/src/items/mod.rs](../crates/storage/src/items/mod.rs)). The server provides no automatic migration between development layouts. Regenerate old development worlds or restore from a matching backup when a record layout changes.

Readers validate record identifiers, byte lengths, CRC-32C checksums, zstd chunk envelopes with xxhash-64 content checksums, and field bounds before accepting data. Write revisions order updates and retries. Each region selects the highest valid committed generation across two index banks (`bank A` and `bank B`). If a chunk record is corrupt, the server recovers a valid standby record and rewrites it at a higher revision. Individual files recover independently after an interrupted write, with no cross-file transactions.

## Engine C ABI

The engine C ABI uses a single unversioned header at [../crates/engine/include/mornlea_engine.h](../crates/engine/include/mornlea_engine.h), implemented in `crates/engine/src/ffi.rs`. There is no ABI version handshake or fallback path. Build and replace the header and `libmornlea_engine` together.

Exported functions:

- `mornlea_mesh_section`
- `mornlea_worldgen_chunk`
- `mornlea_worldgen_probe`
- `mornlea_tree_blocks`
- `mornlea_lod_shell`

Status codes run from `MORNLEA_STATUS_OK` (`0`) to `MORNLEA_STATUS_PANIC` (`9`). Every entry point validates pointers, lengths, alignment, buffer overlap, and output capacity before reading or writing, catches Rust panics, leaves output untouched on failure, and retains no caller pointers after return. `mornlea_lod_shell` uses a two-phase capacity probe: when `output_capacity` is too small, it returns `MORNLEA_STATUS_OUTPUT_OVERFLOW`, writes the required byte count to `*output_len`, and leaves `output` untouched.

## Backup and restore

Copy a world directory only after a clean server shutdown and flush, or take a named backup under the server's exclusive `world.lock` lease. Backup metadata in `.mornlea-world-backup.json` records the source directory and world seed.

For disposable runs with atomic rollback, place the world copy and backup in separate directories under one run directory and use `tools/server/rust-server-opt-in.sh`:

```bash
tools/server/rust-server-opt-in.sh activate \
  --world /path/to/run/world \
  --backup /path/to/run/backup \
  --run-dir /path/to/run \
  --rust-bin target/release/mornlea-server
```

Pass `--dry-run` to validate the manifest, lock, and world metadata without starting the server. To restore:

```bash
tools/server/rust-server-opt-in.sh restore \
  --manifest /path/to/run/activation-manifest.json
```

Restore delegates to `tools/server/rust-server-restore.py`. It verifies backup identity and digest, stops the active writer, atomically swaps the directories, retains the displaced world, and leaves the server stopped. Retrying with the same manifest after an interruption converges safely.

## Default Pastelcraft assets

Default block textures and tool icons come from a subset of `Pastelcraft 1.21.11 [R21]` (MIT, by XradicalD and Square Dreams), with broken tool atlas layers derived deterministically from the matching intact icon, supplemented by two CC0 beef icons from OpenGameArt `16x16 Food` and procedural fallback pixels for unmapped slots.

Authoritative notices and hashes live under `assets/packs/pastelcraft/` (`LICENSE.txt`, `ATTRIBUTION.md`, and `PROVENANCE.json`). `tools/godot/sync-assets.sh` (`tools/godot/sync_assets.py`) builds and verifies the deterministic Godot atlas, font files, notices, and SHA-256 checksums in `godot/assets/generated/`. See [texture-packs.md](texture-packs.md) for pack format rules.
