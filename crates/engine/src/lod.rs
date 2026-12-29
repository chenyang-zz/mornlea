use crate::worldgen::{WORLDGEN_HEADER_BYTES, WorldgenParams, parse_header, read_i32, read_u32};

pub(crate) const LOD_TILE_COLUMNS: i32 = 64;
const LOD_STEPS: [u32; 3] = [2, 4, 8];

pub(crate) const LOD_SHELL_INPUT_BYTES: usize = WORLDGEN_HEADER_BYTES + 16;
pub(crate) const LOD_SHELL_QUAD_BYTES: usize = 20;

const SHADE_TOP: u8 = 255;
const SHADE_SIDE_X: u8 = 153;
const SHADE_SIDE_Z: u8 = 204;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum LodFace {
    Top = 0,
    NegX = 1,
    PosX = 2,
    NegZ = 3,
    PosZ = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LodQuad {
    pub x: i32,
    pub z: i32,
    pub y: i32,
    pub w: u16,
    pub d: u16,
    pub face: LodFace,
    pub material: u16,
    pub shade: u8,
}

pub(crate) struct LodShellRequest {
    pub params: WorldgenParams,
    pub tile_x: i32,
    pub tile_z: i32,
    pub step: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LodWindow {
    top: i32,
    material: u16,
}

pub(crate) struct WindowField<'a> {
    step: i32,
    base_x: i32,
    base_z: i32,
    n: usize,
    cells: &'a [[i32; 2]],
}

impl WindowField<'_> {
    fn window(&self, gi: i32, gj: i32) -> LodWindow {
        let record = self.cells[((gj + 1) as usize) * (self.n + 2) + (gi + 1) as usize];
        LodWindow {
            top: record[0],
            material: record[1] as u16,
        }
    }
}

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

fn within_single_quart(base_x: i32, base_z: i32, step: i32) -> bool {
    (1..=4).contains(&step) && base_x.rem_euclid(4) + step <= 4 && base_z.rem_euclid(4) + step <= 4
}

fn sample_window(params: &WorldgenParams, base_x: i32, base_z: i32, step: i32) -> LodWindow {
    let mut best = LodWindow {
        top: i32::MIN,
        material: params.materials.air,
    };
    let mut highest = [base_x, base_z];
    if params.is_overworld() && within_single_quart(base_x, base_z, step) {
        let corners = params.overworld_quart_corners(base_x, base_z);
        for lz in 0..step {
            let wz = base_z + lz;
            for lx in 0..step {
                let wx = base_x + lx;
                let mut column = params.overworld_column_at(wx, wz, corners);
                if column.height > best.top {
                    highest = [wx, wz];
                    best = LodWindow {
                        top: column.height,
                        material: column.surface_block(),
                    };
                }
            }
        }
    } else {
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
    }
    let mut best = clamp_window_to_sea_level(params, best);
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
        let row_offset = ((gj + 1) as usize) * (n + 2);
        for gi in -1..=(n as i32) {
            let window = sample_window(params, base_x + gi * step, base_z + gj * step, step);
            cells[row_offset + (gi + 1) as usize] = [window.top, i32::from(window.material)];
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

pub(crate) fn visit_lod_shell(
    field: &WindowField<'_>,
    air: u16,
    mut emit: impl FnMut(LodQuad) -> bool,
) {
    let n = field.n;
    let step = field.step;

    let mut claimed = [false; 1024];
    debug_assert!(n * n <= claimed.len());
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

    for j in 0..n {
        for g in -1..(n as i32) {
            let a = field.window(g, j as i32);
            let b = field.window(g + 1, j as i32);
            if a.material == air || b.material == air {
                continue;
            }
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

#[cfg(test)]
fn build_shell(field: &WindowField<'_>, air: u16) -> Vec<LodQuad> {
    let mut quads = Vec::new();
    visit_lod_shell(field, air, |quad| {
        quads.push(quad);
        true
    });
    quads
}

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
