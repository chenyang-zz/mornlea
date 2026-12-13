mod scene;
pub(crate) use scene::{SceneLightCell, SceneLightTable, build_scene_light};

use crate::input::{MAX_REGISTRY_ENTRIES, MeshInput, typed_cell_index, typed_height_slot};
use crate::native::contracts::{KernelError, MeshModel, MeshRegistryEntry, MeshScratch, MeshView};
use crate::quad::plant_material;

pub(crate) const LIGHT_MIN: i32 = -16;
pub(crate) const LIGHT_SIDE: usize = 48;
pub(crate) const LIGHT_VOLUME: usize = LIGHT_SIDE * LIGHT_SIDE * LIGHT_SIDE;
const SKY_MASK: u8 = 0xf0;
const BLOCK_MASK: u8 = 0x0f;
const DIRECTIONS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MeshError {
    EmissionOutOfRange,
    QueueOverflow,
}

pub(crate) struct LightScratch<'a> {
    levels: &'a mut [u8],
    queue: &'a mut [u32],
    tail: usize,
}

impl<'a> LightScratch<'a> {
    pub(crate) fn new(levels: &'a mut [u8], queue: &'a mut [u32]) -> Self {
        Self {
            levels,
            queue,
            tail: 0,
        }
    }

    pub(crate) fn at(&self, x: i32, y: i32, z: i32) -> u8 {
        if !inside(x, y, z) {
            return 0;
        }
        self.levels[light_index(x, y, z)]
    }

    fn enqueue(&mut self, index: usize) -> Result<(), MeshError> {
        if self.tail == self.queue.len() {
            return Err(MeshError::QueueOverflow);
        }
        self.queue[self.tail] = index as u32;
        self.tail += 1;
        Ok(())
    }

    fn reset_queue(&mut self) {
        self.tail = 0;
    }

    #[cfg(test)]
    fn tail(&self) -> usize {
        self.tail
    }
}

/// All material decisions for one registered block, resolved before the voxel scan.
/// The zero value closes both channels for unknown IDs.
#[derive(Clone, Copy, Default)]
struct LightCell {
    id: u16,
    emission: u8,
    direct: bool,
    sky: bool,
    block: bool,
}

impl LightCell {
    fn new(entry: MeshRegistryEntry, air: u16) -> Self {
        let open = entry.id == air || plant_material(entry.material[0]);
        let torch = matches!(
            entry.model,
            MeshModel::StandingTorch
                | MeshModel::WallTorchPosX
                | MeshModel::WallTorchNegX
                | MeshModel::WallTorchPosZ
                | MeshModel::WallTorchNegZ
        );
        let water = entry.fluid_height != 0 && entry.light_attenuation == 1;
        Self {
            id: entry.id,
            emission: entry.emission,
            direct: !entry.opaque && entry.light_attenuation == 0 && (open || torch),
            sky: !entry.opaque,
            block: open || (!entry.opaque && water),
        }
    }
}

pub(crate) trait LightAccess {
    fn entries(&self) -> impl ExactSizeIterator<Item = MeshRegistryEntry>;
    fn air(&self) -> u16;
    fn block(&self, x: i32, y: i32, z: i32) -> u16;
    fn height(&self, x: i32, z: i32) -> i32;
}

impl LightAccess for MeshInput<'_> {
    fn entries(&self) -> impl ExactSizeIterator<Item = MeshRegistryEntry> {
        self.registry.entries()
    }

    fn air(&self) -> u16 {
        self.air_id
    }

    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        self.block(x, y, z)
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        self.column_height(x, z).map_or(i32::MAX, |h| {
            i32::from(h).saturating_sub(self.section_origin_y)
        })
    }
}

impl LightAccess for MeshView<'_> {
    fn entries(&self) -> impl ExactSizeIterator<Item = MeshRegistryEntry> {
        self.registry.entries().iter().copied()
    }

    fn air(&self) -> u16 {
        self.registry.air()
    }

    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        self.blocks[typed_cell_index(x, y, z).expect("light volume")]
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        let (col, cell) = typed_height_slot(x, z).expect("light column");
        if !self.heights_present[col] {
            return i32::MAX;
        }
        i32::from(self.heights[col][cell]).saturating_sub(self.section_origin_y)
    }
}

/// Most registries are dense from zero. Custom registries can have any sorted u16 IDs.
struct Lighting<'a, A> {
    access: &'a A,
    cells: &'a [LightCell],
}

impl<A: LightAccess> Lighting<'_, A> {
    #[inline]
    fn at(&self, x: i32, y: i32, z: i32) -> LightCell {
        let id = self.access.block(x, y, z);
        if let Some(cell) = self.cells.get(usize::from(id))
            && cell.id == id
        {
            return *cell;
        }
        self.cells
            .binary_search_by_key(&id, |c| c.id)
            .map(|i| self.cells[i])
            .unwrap_or_default()
    }
}

pub(crate) fn build_light_view(
    view: &MeshView<'_>,
    scratch: &mut MeshScratch,
) -> Result<(), KernelError> {
    let mut light = LightScratch::new(&mut scratch.levels[..], &mut scratch.queue[..]);
    build_light(view, &mut light).map_err(|error| match error {
        MeshError::EmissionOutOfRange => KernelError::EmissionOutOfRange,
        MeshError::QueueOverflow => KernelError::QueueOverflow,
    })
}

const COLUMNS: usize = LIGHT_SIDE * LIGHT_SIDE;
const END: i32 = LIGHT_MIN + LIGHT_SIDE as i32;
const COLUMN_MASK: u64 = (1 << LIGHT_SIDE) - 1;

pub(crate) fn build_light(
    access: &impl LightAccess,
    scratch: &mut LightScratch<'_>,
) -> Result<(), MeshError> {
    let mut cells = [LightCell::default(); MAX_REGISTRY_ENTRIES];
    let entries = access.entries();
    let cells = &mut cells[..entries.len()];
    for (cell, entry) in cells.iter_mut().zip(entries) {
        if entry.emission > 15 {
            return Err(MeshError::EmissionOutOfRange);
        }
        *cell = LightCell::new(entry, access.air());
    }
    let light = Lighting { access, cells };
    scratch.reset_queue();
    let mut direct = [0_u64; COLUMNS];
    let mut emissions = [0_u16; COLUMNS];
    // One bit per source level per column. Exclude zero, which never emits.
    let mut sources = 0;
    for x in LIGHT_MIN..END {
        for z in LIGHT_MIN..END {
            let column = column_index(x, z);
            let height = access.height(x, z);
            let mut sun = false;
            let mut mask = 0;
            let mut emit = 0;
            for y in (LIGHT_MIN..END).rev() {
                let cell = light.at(x, y, z);
                sun = cell.direct && (sun || y > height);
                mask = (mask << 1) | u64::from(sun);
                emit |= 1_u16 << cell.emission;
                scratch.levels[light_index(x, y, z)] = if sun { SKY_MASK } else { 0 };
            }
            direct[column] = mask;
            emissions[column] = emit & !1;
            sources |= emissions[column];
        }
    }
    seed_sky(&light, scratch, &direct)?;
    let mut head = 0;
    for level in (2..=14).rev() {
        if head == scratch.tail {
            break;
        }
        head = spread::<true>(&light, scratch, level, head)?;
    }
    if sources != 0 {
        scratch.reset_queue();
        let mut start = 0;
        for level in (1..=15).rev() {
            if sources & (1 << level) != 0 {
                seed_block(&light, scratch, &emissions, level)?;
            }
            start = spread::<false>(&light, scratch, level, start)?;
        }
    }
    Ok(())
}

fn column_index(x: i32, z: i32) -> usize {
    (x - LIGHT_MIN) as usize * LIGHT_SIDE + (z - LIGHT_MIN) as usize
}

/// Each bit is one Y coordinate. Only non-direct cells touching direct sun
/// can start a level-14 wave. Union the six faces before enqueueing.
fn seed_sky(
    light: &Lighting<'_, impl LightAccess>,
    scratch: &mut LightScratch<'_>,
    direct: &[u64; COLUMNS],
) -> Result<(), MeshError> {
    for x in LIGHT_MIN..END {
        for z in LIGHT_MIN..END {
            let col = column_index(x, z);
            let own = direct[col];
            if own == COLUMN_MASK {
                continue;
            }
            let mut adjacent = (own << 1) | (own >> 1);
            if x > LIGHT_MIN {
                adjacent |= direct[col - LIGHT_SIDE];
            }
            if x + 1 < END {
                adjacent |= direct[col + LIGHT_SIDE];
            }
            if z > LIGHT_MIN {
                adjacent |= direct[col - 1];
            }
            if z + 1 < END {
                adjacent |= direct[col + 1];
            }
            let mut edge = adjacent & !own & COLUMN_MASK;
            while edge != 0 {
                let y = LIGHT_MIN + edge.trailing_zeros() as i32;
                edge &= edge - 1;
                if light.at(x, y, z).sky {
                    let i = light_index(x, y, z);
                    scratch.levels[i] = 14 << 4;
                    scratch.enqueue(i)?;
                }
            }
        }
    }
    Ok(())
}

/// Visit only columns with an emitter at this brightness. A brighter wave
/// may already have reached a weaker, transmissive source.
fn seed_block(
    light: &Lighting<'_, impl LightAccess>,
    scratch: &mut LightScratch<'_>,
    emissions: &[u16; COLUMNS],
    level: u8,
) -> Result<(), MeshError> {
    for (col, &mask) in emissions.iter().enumerate() {
        if mask & (1 << level) == 0 {
            continue;
        }
        let x = LIGHT_MIN + (col / LIGHT_SIDE) as i32;
        let z = LIGHT_MIN + (col % LIGHT_SIDE) as i32;
        for y in LIGHT_MIN..END {
            let i = light_index(x, y, z);
            if scratch.levels[i] & BLOCK_MASK < level && light.at(x, y, z).emission == level {
                scratch.levels[i] = (scratch.levels[i] & SKY_MASK) | level;
                scratch.enqueue(i)?;
            }
        }
    }
    Ok(())
}

/// Both channels lose one level per edge, including in water. Process
/// brighter sources first so the first write is final and the fixed queue
/// needs at most one entry per cell per pass.
fn spread<const SKY: bool>(
    light: &Lighting<'_, impl LightAccess>,
    scratch: &mut LightScratch<'_>,
    level: u8,
    start: usize,
) -> Result<usize, MeshError> {
    let end = scratch.tail;
    if level <= 1 {
        return Ok(end);
    }
    let shift = if SKY { 4 } else { 0 };
    let mask = BLOCK_MASK << shift;
    let candidate = (level - 1) << shift;
    for slot in start..end {
        let i = scratch.queue[slot] as usize;
        let x = LIGHT_MIN + (i / COLUMNS) as i32;
        let y = LIGHT_MIN + (i / LIGHT_SIDE % LIGHT_SIDE) as i32;
        let z = LIGHT_MIN + (i % LIGHT_SIDE) as i32;
        for (dx, dy, dz) in DIRECTIONS {
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            if !inside(nx, ny, nz) {
                continue;
            }
            let next = light_index(nx, ny, nz);
            let old = scratch.levels[next];
            if old & mask >= candidate {
                continue;
            }
            let cell = light.at(nx, ny, nz);
            let accepts = if SKY { cell.sky } else { cell.block };
            if accepts {
                scratch.levels[next] = (old & !mask) | candidate;
                scratch.enqueue(next)?;
            }
        }
    }
    Ok(end)
}

fn inside(x: i32, y: i32, z: i32) -> bool {
    (LIGHT_MIN..END).contains(&x) && (LIGHT_MIN..END).contains(&y) && (LIGHT_MIN..END).contains(&z)
}

fn light_index(x: i32, y: i32, z: i32) -> usize {
    (((x - LIGHT_MIN) as usize * LIGHT_SIDE + (y - LIGHT_MIN) as usize) * LIGHT_SIDE)
        + (z - LIGHT_MIN) as usize
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
