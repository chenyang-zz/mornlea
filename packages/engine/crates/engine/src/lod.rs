//! Deterministic distant-ring LOD shell generation.
//!
//! Aggregates each fixed 4x4-chunk tile (`64x64` columns) into `lod_step`-wide
//! windows using the maximum column height (conservative occlusion so distant
//! terrain never reveals undersides) and the surface material of the highest
//! column. Adjacent windows with matching height and material greedy-merge into
//! top quads; height steps emit vertical cliff skirts from the higher side so
//! seams stay watertight without cross-level quadtree stitching.
//!
//! Determinism: identical `(perm, seed, tile, step)` inputs produce bit-exact
//! output across platforms via pure [`WorldgenParams`] evaluation, a fixed
//! traversal order, and integer little-endian encoding.
//!
//! Coordinates match near-ring quads: `y` is the solid block coordinate whose
//! visible top plane sits at `y + 1`; top quads span `[x, x + w) x [z, z + d)`;
//! cliff skirts start at `y = lower_top + 1` with vertical span `d = higher_top - lower_top`.

use crate::worldgen::{WORLDGEN_HEADER_BYTES, WorldgenParams, parse_header, read_i32, read_u32};

/// Fixed tile width/depth in columns (`4x4` chunks = `64x64` columns).
pub(crate) const LOD_TILE_COLUMNS: i32 = 64;
/// Valid window aggregation steps; all divide 64 evenly so tile window grids
/// align globally and adjacent tiles close cross-tile seams independently.
const LOD_STEPS: [u32; 3] = [2, 4, 8];

/// Serialized LOD shell input length: `MGW1` header (566), `tile_x: i32`,
/// `tile_z: i32`, `columns: u32` (must be 64), and `lod_step: u32` (2/4/8).
pub(crate) const LOD_SHELL_INPUT_BYTES: usize = WORLDGEN_HEADER_BYTES + 16;
/// Byte size of one encoded shell quad (see [`encode_shell`]).
pub(crate) const LOD_SHELL_QUAD_BYTES: usize = 20;

/// Top-face directional shade weight (1.0 -> 255). Distant shells skip light
/// propagation and rely on directional shading plus renderer day/night tint.
const SHADE_TOP: u8 = 255;
/// `+/-X` skirt shade weight (`0.6 * 255 = 153`), distinct from `+/-Z` for slope contrast.
const SHADE_SIDE_X: u8 = 153;
/// `+/-Z` skirt shade weight (`0.8 * 255 = 204`).
const SHADE_SIDE_Z: u8 = 204;

/// Surface orientation for distant shells (top plus four vertical skirts; no undersides).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum LodFace {
    /// Top surface (`+Y` normal).
    Top = 0,
    /// Vertical skirt (`-X` normal, owned by the higher window to its east).
    NegX = 1,
    /// Vertical skirt (`+X` normal, owned by the higher window to its west).
    PosX = 2,
    /// Vertical skirt (`-Z` normal).
    NegZ = 3,
    /// Vertical skirt (`+Z` normal).
    PosZ = 4,
}

/// World-space distant-shell quad (too large for near-ring 4-bit section coordinates).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LodQuad {
    /// World block X: start column for tops; boundary column for skirts (`PosX` at `x + 1`, `NegX` at `x`).
    pub x: i32,
    /// World block Z: start row for tops; Z-mirror of `x` for skirts.
    pub z: i32,
    /// Block Y: highest solid block for tops; lowest skirt block (`lower_top + 1`) for skirts.
    pub y: i32,
    /// Horizontal span in blocks (`<= 64` along X for tops; horizontal wall span for skirts).
    pub w: u16,
    /// Secondary span in blocks (`<= 64` along Z for tops; vertical cliff span for skirts).
    pub d: u16,
    /// Face orientation.
    pub face: LodFace,
    /// Surface material ID from the highest column in the window.
    pub material: u16,
    /// Directional shade weight (`0..=255`).
    pub shade: u8,
}

/// Parsed LOD shell generation request.
pub(crate) struct LodShellRequest {
    /// Deterministic worldgen parameters (seed, materials, permutation table).
    pub params: WorldgenParams,
    /// Tile origin in 64-column tile coordinates along X (`[tile_x * 64, tile_x * 64 + 64)`).
    pub tile_x: i32,
    /// Tile origin in 64-column tile coordinates along Z.
    pub tile_z: i32,
    /// Column aggregation step, validated in `{2, 4, 8}`.
    pub step: u32,
}

/// Aggregated window result: maximum column height clamped inside world Y
/// bounds and its surface material (`air` marks an empty window).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LodWindow {
    top: i32,
    material: u16,
}

/// Sampled `N x N` tile window grid plus a one-window halo indexed by
/// `(gi, gj) in -1..=N`. Halo windows participate only in cliff-skirt checks.
///
/// Cells are borrowed from the caller (a reusable fixed sample buffer on the
/// warm path) and encoded as `[top, material as i32]` records; the field only
/// decodes them, so sampling never owns or reallocates window storage.
pub(crate) struct WindowField<'a> {
    step: i32,
    base_x: i32,
    base_z: i32,
    /// Interior windows per axis (`N = 64 / step`).
    n: usize,
    /// `(N + 2) * (N + 2)` records indexed by `(gj + 1) * (N + 2) + (gi + 1)`.
    cells: &'a [[i32; 2]],
}

impl WindowField<'_> {
    /// Returns the window at `(gi, gj)`; caller guarantees both lie in `-1..=N`.
    fn window(&self, gi: i32, gj: i32) -> LodWindow {
        let record = self.cells[((gj + 1) as usize) * (self.n + 2) + (gi + 1) as usize];
        LodWindow {
            top: record[0],
            material: record[1] as u16,
        }
    }
}

/// Parses and validates an LOD shell input buffer, returning `None` on length,
/// header, column-count, step, or coordinate-overflow violations.
pub(crate) fn parse_lod_input(bytes: &[u8]) -> Option<LodShellRequest> {
    if bytes.len() != LOD_SHELL_INPUT_BYTES {
        return None;
    }
    let params = parse_header(bytes)?;
    let tile_x = read_i32(bytes, WORLDGEN_HEADER_BYTES);
    let tile_z = read_i32(bytes, WORLDGEN_HEADER_BYTES + 4);
    let columns = read_u32(bytes, WORLDGEN_HEADER_BYTES + 8);
    let step = read_u32(bytes, WORLDGEN_HEADER_BYTES + 12);
    if columns != LOD_TILE_COLUMNS as u32 || !LOD_STEPS.contains(&step) {
        return None;
    }
    // Reject tiles whose window field + one-window halo `[base - 8, base + 64 + step - 1]`
    // would overflow `i32`. Because `base` is a multiple of 64 and `step <= 8 < 64`,
    // `base.checked_add(64)` implies `base + 64 + step - 1 <= i32::MAX`; check
    // `base.checked_sub(8)` separately on `base` (not chained) for the negative halo.
    let max_step = LOD_STEPS[2] as i32;
    for tile in [tile_x, tile_z] {
        let base = tile.checked_mul(LOD_TILE_COLUMNS)?;
        base.checked_add(LOD_TILE_COLUMNS)?;
        base.checked_sub(max_step)?;
    }
    Some(LodShellRequest {
        params,
        tile_x,
        tile_z,
        step,
    })
}

/// Keep the first highest column in row-major order. Sample its material
/// from the same terrain column so the height noise is evaluated only once.
fn sample_window(params: &WorldgenParams, base_x: i32, base_z: i32, step: i32) -> LodWindow {
    let mut best = LodWindow {
        top: i32::MIN,
        material: params.materials.air,
    };
    let mut highest = [base_x, base_z];
    for lz in 0..step {
        for lx in 0..step {
            let wx = base_x + lx;
            let wz = base_z + lz;
            let mut column = params.column_at(wx, wz);
            if column.height > best.top {
                highest = [wx, wz];
                best = LodWindow {
                    top: column.height,
                    material: column.surface_block(),
                };
            }
        }
    }
    let mut best = clamp_window_to_sea_level(params, best);
    // The shell has no thin geometry. Tint the exposed ground without
    // lifting it by a full block or changing the ownership of skirts.
    if params.is_overworld()
        && best.material != params.materials.water
        && best.material != params.materials.air
        && params.snow_at_surface(highest[0], best.top, highest[1], best.material)
    {
        best.material = params.materials.snow;
    }
    best
}

fn clamp_window_to_sea_level(params: &WorldgenParams, window: LodWindow) -> LodWindow {
    let m = &params.materials;
    let has_surface = window.top != i32::MIN;
    let fluids_enabled = m.water != m.air;
    let water_top = params.water_top_y();
    if has_surface && fluids_enabled && window.top < water_top {
        return LodWindow {
            top: water_top,
            material: m.water,
        };
    }
    window
}

/// Sample the tile window field (plus a one-window halo) into the caller-owned sample buffer.
///
/// Halo windows determine cross-tile cliff-skirt ownership: neighboring tiles
/// recompute the same boundary window deterministically so the higher tile
/// emits the skirt exactly once without gaps or duplicates.
///
/// Exactly `(n+2)^2` records are written in the existing
/// `(gj+1)*(n+2)+(gi+1)` order as `[top, material as i32]`; the remaining
/// buffer slots stay untouched so one warm scratch serves every step size.
/// The returned field borrows the buffer for its whole lifetime, which keeps
/// sampling allocation-free on the warm path.
pub(crate) fn sample_field_into<'a>(
    params: &WorldgenParams,
    tile_x: i32,
    tile_z: i32,
    step: i32,
    cells: &'a mut [[i32; 2]; 1156],
) -> WindowField<'a> {
    let n = (LOD_TILE_COLUMNS / step) as usize;
    let base_x = tile_x * LOD_TILE_COLUMNS;
    let base_z = tile_z * LOD_TILE_COLUMNS;
    for gj in -1..=(n as i32) {
        for gi in -1..=(n as i32) {
            let window = sample_window(params, base_x + gi * step, base_z + gj * step, step);
            cells[((gj + 1) as usize) * (n + 2) + (gi + 1) as usize] =
                [window.top, i32::from(window.material)];
        }
    }
    WindowField {
        step,
        base_x,
        base_z,
        n,
        cells,
    }
}

/// Walk the window field emitting the shell quad stream: greedy top-face merge first, then X- and Z-direction cliff skirts.
///
/// Quad emission order is part of the determinism contract: top quads merge in
/// row-major Z-outer / X-inner order (growing along X first, then Z) keyed by
/// `(top, material)`, followed by X-direction skirts and then Z-direction skirts.
///
/// Every quad is handed to `emit` in that fixed order. The walk always runs to
/// completion and reports no count; the emitter mirrors the tree visitor's
/// `bool` signature and callers count the emissions they accept. The claimed
/// mask is the only allocation and stays local to one walk.
pub(crate) fn visit_lod_shell(
    field: &WindowField<'_>,
    air: u16,
    mut emit: impl FnMut(LodQuad) -> bool,
) {
    let n = field.n;
    let step = field.step;

    // Greedy top merge: `claimed` prevents overlap and empty (`air`) windows act as barriers.
    let mut claimed = vec![false; n * n];
    for j in 0..n {
        for i in 0..n {
            if claimed[j * n + i] {
                continue;
            }
            let key = field.window(i as i32, j as i32);
            if key.material == air {
                continue;
            }
            let mut width = 1;
            while i + width < n
                && !claimed[j * n + i + width]
                && field.window((i + width) as i32, j as i32) == key
            {
                width += 1;
            }
            let mut depth = 1;
            'grow: while j + depth < n {
                for k in 0..width {
                    let index = (j + depth) * n + i + k;
                    if claimed[index] || field.window((i + k) as i32, (j + depth) as i32) != key {
                        break 'grow;
                    }
                }
                depth += 1;
            }
            for dj in 0..depth {
                for di in 0..width {
                    claimed[(j + dj) * n + i + di] = true;
                }
            }
            emit(LodQuad {
                x: field.base_x + (i as i32) * step,
                z: field.base_z + (j as i32) * step,
                y: key.top,
                w: (width * step as usize) as u16,
                d: (depth * step as usize) as u16,
                face: LodFace::Top,
                material: key.material,
                shade: SHADE_TOP,
            });
        }
    }

    // X-direction cliff skirts: window pairs `(g, g + 1)` cover interior seams
    // and both west/east tile borders (`g = -1` and `g = N - 1`), emitted only
    // when the taller window belongs to this tile.
    for j in 0..n {
        for g in -1..(n as i32) {
            let a = field.window(g, j as i32);
            let b = field.window(g + 1, j as i32);
            if a.material == air || b.material == air {
                continue;
            }
            // Shared X plane between `a` (`PosX` at `x + 1`) and `b` (`NegX` at `x`).
            let edge_x = field.base_x + (g + 1) * step;
            let z = field.base_z + (j as i32) * step;
            if a.top > b.top && g >= 0 {
                emit(LodQuad {
                    x: edge_x - 1,
                    z,
                    y: b.top + 1,
                    w: step as u16,
                    d: (a.top - b.top) as u16,
                    face: LodFace::PosX,
                    material: a.material,
                    shade: SHADE_SIDE_X,
                });
            } else if b.top > a.top && g + 1 < n as i32 {
                emit(LodQuad {
                    x: edge_x,
                    z,
                    y: a.top + 1,
                    w: step as u16,
                    d: (b.top - a.top) as u16,
                    face: LodFace::NegX,
                    material: b.material,
                    shade: SHADE_SIDE_X,
                });
            }
        }
    }

    // Z-direction cliff skirts: mirror of X-direction skirts using `+/-Z` shade.
    for i in 0..n {
        for g in -1..(n as i32) {
            let a = field.window(i as i32, g);
            let b = field.window(i as i32, g + 1);
            if a.material == air || b.material == air {
                continue;
            }
            let edge_z = field.base_z + (g + 1) * step;
            let x = field.base_x + (i as i32) * step;
            if a.top > b.top && g >= 0 {
                emit(LodQuad {
                    x,
                    z: edge_z - 1,
                    y: b.top + 1,
                    w: step as u16,
                    d: (a.top - b.top) as u16,
                    face: LodFace::PosZ,
                    material: a.material,
                    shade: SHADE_SIDE_Z,
                });
            } else if b.top > a.top && g + 1 < n as i32 {
                emit(LodQuad {
                    x,
                    z: edge_z,
                    y: a.top + 1,
                    w: step as u16,
                    d: (b.top - a.top) as u16,
                    face: LodFace::NegZ,
                    material: b.material,
                    shade: SHADE_SIDE_Z,
                });
            }
        }
    }
}

/// Collect the shell quad stream for a window field: thin test collector, ordering semantics live entirely in [`visit_lod_shell`].
#[cfg(test)]
fn build_shell(field: &WindowField<'_>, air: u16) -> Vec<LodQuad> {
    let mut quads = Vec::new();
    visit_lod_shell(field, air, |quad| {
        quads.push(quad);
        true
    });
    quads
}

/// Generates a deterministic world-space shell quad stream for a parsed request.
#[cfg(test)]
pub(crate) fn lod_shell(request: &LodShellRequest) -> Vec<LodQuad> {
    let mut cells = [[0i32; 2]; 1156];
    let field = sample_field_into(
        &request.params,
        request.tile_x,
        request.tile_z,
        request.step as i32,
        &mut cells,
    );
    build_shell(&field, request.params.materials.air)
}

/// Appends shell quads in little-endian wire format for FFI publishing.
///
/// Layout (20 bytes per quad): `x: i32` (0) | `z: i32` (4) | `y: i32` (8)
/// | `w: u16` (12) | `d: u16` (14) | `face: u8` (16, [`LodFace`])
/// | `material: u16` (17, unaligned byte write) | `shade: u8` (19).
pub(crate) fn encode_shell(quads: &[LodQuad], out: &mut Vec<u8>) {
    out.reserve(quads.len() * LOD_SHELL_QUAD_BYTES);
    for quad in quads {
        out.extend_from_slice(&quad.x.to_le_bytes());
        out.extend_from_slice(&quad.z.to_le_bytes());
        out.extend_from_slice(&quad.y.to_le_bytes());
        out.extend_from_slice(&quad.w.to_le_bytes());
        out.extend_from_slice(&quad.d.to_le_bytes());
        out.push(quad.face as u8);
        out.extend_from_slice(&quad.material.to_le_bytes());
        out.push(quad.shade);
    }
}

#[cfg(test)]
#[path = "lod_tests.rs"]
mod tests;
