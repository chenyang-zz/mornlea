#ifndef MORNLEA_ENGINE_H
#define MORNLEA_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#define MORNLEA_STATUS_OK 0u
#define MORNLEA_STATUS_INVALID_ARGUMENT 2u
#define MORNLEA_STATUS_INPUT 3u
#define MORNLEA_STATUS_SCRATCH 4u
#define MORNLEA_STATUS_REGISTRY 5u
#define MORNLEA_STATUS_EMISSION 6u
#define MORNLEA_STATUS_OUTPUT_OVERFLOW 7u
#define MORNLEA_STATUS_QUEUE_OVERFLOW 8u
#define MORNLEA_STATUS_PANIC 9u

/* A water entry has nonzero fluid_height and light_attenuation 1.
 * Water ends direct sunlight. Both propagated channels lose one level per cell. */
uint32_t mornlea_mesh_section(
    const uint8_t *input,
    size_t input_len,
    uint8_t *scratch,
    size_t scratch_len,
    uint64_t *output,
    size_t output_capacity,
    size_t *output_len);

uint32_t mornlea_worldgen_chunk(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

uint32_t mornlea_worldgen_probe(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

/*
 * mornlea_tree_blocks: stateless runtime tree geometry generator.
 *
 * Input (28 bytes, LE): MTB1 magic (4) + layout u32 (4, must be 1)
 * + world seed i64 (8) + root x i32 (16) + y i32 (20) + z i32 (24).
 *
 * Output: count u32 (0) + count 8-byte records: dx i8 (0) | dy i8 (1)
 * | dz i8 (2) | reserved u8 (3, always 0) | block u16 LE (4)
 * | reserved u16 (6, always 0). Offsets are relative to the root cell;
 * the root itself (zero offset) is the trunk base and first record, ordered
 * by dy -> dz -> dx. Maximum 128 records (1028 bytes static upper bound).
 *
 * Geometry is derived deterministically from (world_seed, root) using a
 * frozen salt, restricted to the normal oak family (height 5..7, horizontal
 * radius <= 2, standard and fluffy canopy profiles, no branches or giant
 * trees), independent of worldgen 8x8 candidate grids, chunk order, or
 * process RNG state.
 *
 * Root y must lie in [WORLD_MIN_Y, WORLD_MAX_Y - 9] so the tallest normal
 * oak (height 7, top at root_y + 8) never clips; out-of-range roots are
 * rejected as invalid input. Root x/z +/- 2 must not overflow i32.
 *
 * Pointer, range, or overlap violations return MORNLEA_STATUS_INVALID_ARGUMENT;
 * malformed input (length, magic, layout, root bounds) returns
 * MORNLEA_STATUS_INPUT; insufficient output capacity or record overflow returns
 * MORNLEA_STATUS_OUTPUT_OVERFLOW; Rust panics map to MORNLEA_STATUS_PANIC.
 * Failure paths never write to output.
 */
uint32_t mornlea_tree_blocks(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_len);

/*
 * mornlea_lod_shell: deterministic distant-ring LOD shell generator.
 *
 * Input (582 bytes): MGW1 header identical to mornlea_worldgen_chunk (566)
 * + tile_x i32 (566) + tile_z i32 (570) + columns u32 (574, must be 64)
 * + lod_step u32 (578, valid values 2, 4, 8). The tile covers columns
 * [tile_x*64, tile_x*64+64) x [tile_z*64, tile_z*64+64).
 *
 * Output: packed LE shell quads, 20 bytes each: x i32 (0) | z i32 (4)
 * | y i32 (8) | w u16 (12) | d u16 (14) | face u8 (16) | material u16 (17)
 * | shade u8 (19). Face encodes top + four side skirts (0=top, 1=neg_x,
 * 2=pos_x, 3=neg_z, 4=pos_z); shade weights are 255 (top), 204 (+/-Z),
 * and 153 (+/-X), matching encode_shell in engine/src/lod.rs.
 *
 * Capacity (two-phase probe): if output_capacity is too small, returns
 * MORNLEA_STATUS_OUTPUT_OVERFLOW, writes the required byte count to
 * *output_len, and leaves output untouched; retrying with capacity >= required
 * succeeds and stores the written byte count in *output_len. Other status
 * codes match existing exports: pointer violations, overlap violations, and
 * invalid output ranges return MORNLEA_STATUS_INVALID_ARGUMENT; invalid input
 * ranges and malformed input (length, header, columns, step, tile bounds)
 * return MORNLEA_STATUS_INPUT; Rust panics map to MORNLEA_STATUS_PANIC.
 * Pointer, range, and overlap violations leave *output_len untouched and
 * output untouched. Once those validations pass, *output_len is cleared to 0
 * before parsing; malformed input and panics leave it at 0 and output
 * untouched. Overflow and success overwrite it with the required or written
 * byte count respectively.
 */
uint32_t mornlea_lod_shell(
    const uint8_t *input,
    size_t input_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

#endif
