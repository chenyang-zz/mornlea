//! Directional light for the native scene. The whole-volume solver and
//! local edits share the registry decisions and the same vertical face rule.
use super::{
    BLOCK_MASK, END, LIGHT_MIN, LIGHT_SIDE, LightAccess, LightCell, MAX_REGISTRY_ENTRIES, SKY_MASK,
    light_index,
};
use crate::native::contracts::{KernelError, MeshModel, MeshRegistryEntry, MeshScratch, MeshView};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct SceneLightCell {
    id: u16,
    pub(crate) emission: u8,
    pub(crate) direct: bool,
    pub(crate) sky: bool,
    pub(crate) block: bool,
    blocks_bottom_face: bool,
}

impl SceneLightCell {
    fn new(entry: MeshRegistryEntry, air: u16) -> Self {
        let base = LightCell::new(entry, air);
        // Current partial solids all rest on the bottom face. Two such
        // side faces never cover a whole square, even at different heights.
        let bottom =
            !entry.opaque && (entry.block_top_raw != 0 || matches!(entry.model, MeshModel::Bed));
        Self {
            id: entry.id,
            emission: base.emission,
            direct: base.direct || (bottom && entry.light_attenuation == 0),
            sky: base.sky,
            block: base.block || bottom,
            blocks_bottom_face: bottom,
        }
    }

    /// dy is destination minus source Y. Either endpoint can seal an edge.
    pub(crate) fn allows(self, to: Self, dy: i32, sky: bool) -> bool {
        let enters = if sky { to.sky } else { to.block };
        enters && !(dy < 0 && self.blocks_bottom_face || dy > 0 && to.blocks_bottom_face)
    }

    pub(crate) fn sunlit(self, above: Self, sun: bool, y: i32, height: i32) -> bool {
        self.direct && (y > height || sun && above.allows(self, -1, true))
    }
}

pub(crate) struct SceneLightTable {
    cells: [SceneLightCell; MAX_REGISTRY_ENTRIES],
    len: usize,
}

impl SceneLightTable {
    pub(crate) fn new(view: &MeshView<'_>) -> Result<Self, KernelError> {
        let entries = view.registry.entries();
        let mut cells = [SceneLightCell::default(); MAX_REGISTRY_ENTRIES];
        for (out, &entry) in cells.iter_mut().zip(entries) {
            if entry.emission > 15 {
                return Err(KernelError::EmissionOutOfRange);
            }
            *out = SceneLightCell::new(entry, view.registry.air());
        }
        Ok(Self {
            cells,
            len: entries.len(),
        })
    }

    #[inline]
    pub(crate) fn get(&self, id: u16) -> SceneLightCell {
        let cells = &self.cells[..self.len];
        if let Some(cell) = cells.get(usize::from(id))
            && cell.id == id
        {
            return *cell;
        }
        cells
            .binary_search_by_key(&id, |c| c.id)
            .map(|i| cells[i])
            .unwrap_or_default()
    }
}

// One unlit halo column along every edge prevents horizontal wrapping.
const STRIDE: usize = LIGHT_SIDE + 2;
const COLUMNS: usize = STRIDE * STRIDE;
const FULL: u64 = (1 << LIGHT_SIDE) - 1;
type Rows = [u64; STRIDE];

// Reuse the caller's u32 queue, including its alignment, for pairs of
// words storing the 48-bit vertical masks. No per-build heap allocation.
type Plane = [u32; COLUMNS * 2];

#[inline]
fn read(plane: &Plane, col: usize) -> u64 {
    u64::from(plane[2 * col]) | (u64::from(plane[2 * col + 1]) << 32)
}

#[inline]
fn write(plane: &mut Plane, col: usize, bits: u64) {
    plane[2 * col] = bits as u32;
    plane[2 * col + 1] = (bits >> 32) as u32;
}

#[derive(Default, Clone, Copy)]
struct Band {
    direct: u16,
    sky: u16,
    block: u16,
    bottom: u16,
    emit: u16,
}

impl Band {
    fn push(&mut self, cell: SceneLightCell) {
        self.direct = (self.direct << 1) | u16::from(cell.direct);
        self.sky = (self.sky << 1) | u16::from(cell.sky);
        self.block = (self.block << 1) | u16::from(cell.block);
        self.bottom = (self.bottom << 1) | u16::from(cell.blocks_bottom_face);
        self.emit |= 1_u16 << cell.emission;
    }

    // A flat layer needs just one material lookup for all 256 columns.
    fn uniform(blocks: &[u16], table: &SceneLightTable) -> Option<Self> {
        let mut band = Self::default();
        for layer in blocks.chunks_exact(256).rev() {
            if !layer.iter().all(|&id| id == layer[0]) {
                return None;
            }
            band.push(table.get(layer[0]));
        }
        Some(band)
    }
}

/// Each column above the heightmap is seeded independently. At and below
/// that height, sunlight travels only along a continuous run of open edges.
fn direct_mask(direct: u64, bottom: u64, height: i32) -> u64 {
    let edge = 1u64 << (height.clamp(LIGHT_MIN - 1, END - 1) - LIGHT_MIN + 1);
    let stops = (!direct & ((edge << 1) - 1)) | ((bottom >> 1) & (edge - 1));
    direct & (u64::MAX << (64 - stops.leading_zeros()))
}

fn write_sky(plane: &mut [u8], masks: &[u64; LIGHT_SIDE]) {
    let dark = (masks[0].trailing_zeros() as usize).min(LIGHT_SIDE);
    if masks[0] == (1 << LIGHT_SIDE) - (1 << dark) && masks.iter().all(|&m| m == masks[0]) {
        let (lower, upper) = plane.split_at_mut(dark * LIGHT_SIDE);
        lower.fill(0);
        upper.fill(SKY_MASK);
    } else {
        for (z, &mask) in masks.iter().enumerate() {
            for y in 0..LIGHT_SIDE {
                plane[z + y * LIGHT_SIDE] = if mask & (1 << y) != 0 { SKY_MASK } else { 0 };
            }
        }
    }
}

/// Solve one already validated view. Previous queue and level contents may
/// belong to another section or to an incremental update.
pub(crate) fn build_scene_light(
    view: &MeshView<'_>,
    scratch: &mut MeshScratch,
) -> Result<(), KernelError> {
    let table = SceneLightTable::new(view)?;
    let layers: [Option<Band>; 27] = std::array::from_fn(|section| {
        Band::uniform(&view.blocks[section * 4096..][..4096], &table)
    });
    let [front, back, sky, block, bottom, ..] = scratch.queue.as_chunks_mut::<{ COLUMNS * 2 }>().0
    else {
        return Err(KernelError::QueueOverflow);
    };
    let (mut front, mut back) = (front, back);
    front.fill(0);
    let levels = &mut scratch.levels[..];
    let mut rows = [0; STRIDE];
    let mut emissions = [0_u16; COLUMNS];
    let mut sources = 0;
    for x in 0..LIGHT_SIDE {
        let mut masks = [0; LIGHT_SIDE];
        let lx = x as i32 + LIGHT_MIN;
        for (z, mask) in masks.iter_mut().enumerate() {
            let lz = z as i32 + LIGHT_MIN;
            let col = (x + 1) * STRIDE + z + 1;
            let section = (x / 16) * 9 + z / 16;
            let mut direct = 0;
            let mut floor = 0;
            let mut accepts_sky = 0;
            let mut accepts_block = 0;
            let mut emit = 0;
            for sy in 0..3 {
                let band = layers[section + sy * 3].unwrap_or_else(|| {
                    let mut band = Band::default();
                    let base = LIGHT_MIN + sy as i32 * 16;
                    for y in (base..base + 16).rev() {
                        band.push(table.get(view.block(lx, y, lz)));
                    }
                    band
                });
                let shift = sy * 16;
                direct |= u64::from(band.direct) << shift;
                floor |= u64::from(band.bottom) << shift;
                accepts_sky |= u64::from(band.sky) << shift;
                accepts_block |= u64::from(band.block) << shift;
                emit |= band.emit;
            }
            *mask = direct_mask(direct, floor, view.height(lx, lz));
            write(front, col, *mask);
            write(sky, col, accepts_sky & !*mask);
            write(block, col, accepts_block);
            write(bottom, col, floor);
            if *mask != 0 {
                rows[x + 1] |= 1 << (z + 1);
            }
            emissions[col] = emit & !1;
            sources |= emissions[col];
        }
        let start = x * LIGHT_SIDE * LIGHT_SIDE;
        write_sky(&mut levels[start..start + LIGHT_SIDE * LIGHT_SIDE], &masks);
    }
    for level in (1..=14).rev() {
        if !advance(levels, front, back, sky, bottom, &mut rows, level << 4) {
            break;
        }
        std::mem::swap(&mut front, &mut back);
    }
    if sources == 0 {
        return Ok(());
    }
    front.fill(0);
    rows.fill(0);
    let mut active = false;
    for level in (1..=15).rev() {
        if sources & (1 << level) != 0 {
            for (col, &mask) in emissions.iter().enumerate() {
                if mask & (1 << level) == 0 {
                    continue;
                }
                let x = LIGHT_MIN + (col / STRIDE) as i32 - 1;
                let z = LIGHT_MIN + (col % STRIDE) as i32 - 1;
                let mut seeds = 0;
                for y in LIGHT_MIN..END {
                    let i = light_index(x, y, z);
                    if levels[i] & BLOCK_MASK < level
                        && table.get(view.block(x, y, z)).emission == level
                    {
                        levels[i] |= level;
                        seeds |= 1 << (y - LIGHT_MIN);
                    }
                }
                write(front, col, read(front, col) | seeds);
                write(block, col, read(block, col) & !seeds);
                rows[col / STRIDE] |= 1 << (col % STRIDE);
            }
            active = true;
        }
        if active && level > 1 {
            active = advance(levels, front, back, block, bottom, &mut rows, level - 1);
            std::mem::swap(&mut front, &mut back);
        }
    }
    Ok(())
}

// The two vertical terms implement SceneLightCell::allows for a whole
// column. Downward light leaves through the upper cell's bottom face.
// Upward light enters through the destination's bottom face.
fn advance(
    levels: &mut [u8],
    front: &Plane,
    back: &mut Plane,
    open: &mut Plane,
    bottom: &Plane,
    rows: &mut Rows,
    candidate: u8,
) -> bool {
    let mut next = [0; STRIDE];
    let mut any = false;
    back.fill(0);
    for x in 0..LIGHT_SIDE {
        let own = rows[x + 1];
        let neighbor = rows[x] | rows[x + 2] | own | (own >> 1) | (own << 1);
        let mut active = (neighbor >> 1) & FULL;
        while active != 0 {
            let z = active.trailing_zeros() as usize;
            active &= active - 1;
            let col = (x + 1) * STRIDE + z + 1;
            let available = read(open, col);
            if available == 0 {
                continue;
            }
            let own = read(front, col);
            let floor = read(bottom, col);
            let adjacent = ((own & !floor) >> 1)
                | ((own << 1) & !floor)
                | read(front, col - 1)
                | read(front, col + 1)
                | read(front, col - STRIDE)
                | read(front, col + STRIDE);
            let mut found = adjacent & available;
            if found == 0 {
                continue;
            }
            any = true;
            next[x + 1] |= 1 << (z + 1);
            write(open, col, available ^ found);
            write(back, col, found);
            while found != 0 {
                let y = found.trailing_zeros() as usize;
                found &= found - 1;
                levels[(x * LIGHT_SIDE + y) * LIGHT_SIDE + z] |= candidate;
            }
        }
    }
    *rows = next;
    any
}
