use crate::native::contracts::collision::{
    COLLISION_EPSILON, CellBoxes, CollisionBox, CollisionError, CollisionWorld,
};

const MAX_SCAN_CELLS: u64 = 1_048_576;
const INLINE_COLLIDERS_CAP: usize = 32;
const INLINE_STEP_HEIGHTS_CAP: usize = 8;

#[derive(Clone, Copy, Debug)]
pub(super) struct TaggedBox {
    pub(super) bounds: CollisionBox,
    pub(super) unknown: bool,
}

impl TaggedBox {
    const ZERO: Self = Self {
        bounds: CollisionBox::new([0.0; 3], [0.0; 3]),
        unknown: false,
    };
}

pub(super) struct InlineColliders {
    items: [TaggedBox; INLINE_COLLIDERS_CAP],
    len: usize,
    overflow: Vec<TaggedBox>,
}

impl InlineColliders {
    #[inline]
    pub(super) fn new() -> Self {
        Self {
            items: [TaggedBox::ZERO; INLINE_COLLIDERS_CAP],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.len = 0;
        self.overflow.clear();
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[TaggedBox] {
        if self.overflow.is_empty() {
            &self.items[..self.len]
        } else {
            &self.overflow
        }
    }

    #[inline]
    pub(super) fn push(&mut self, value: TaggedBox) {
        if !self.overflow.is_empty() {
            self.overflow.push(value);
        } else if self.len < INLINE_COLLIDERS_CAP {
            self.items[self.len] = value;
            self.len += 1;
        } else {
            let len = self.len;
            self.overflow.reserve(INLINE_COLLIDERS_CAP * 2);
            self.overflow.extend_from_slice(&self.items[..len]);
            self.overflow.push(value);
            self.len = 0;
        }
    }
}

pub(super) enum StepHeights {
    Inline {
        items: [f32; INLINE_STEP_HEIGHTS_CAP],
        len: usize,
    },
    Heap(Vec<f32>),
}

impl StepHeights {
    #[inline]
    fn new() -> Self {
        Self::Inline {
            items: [0.0; INLINE_STEP_HEIGHTS_CAP],
            len: 0,
        }
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[f32] {
        match self {
            Self::Inline { items, len } => &items[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }

    #[inline]
    fn push_unique(&mut self, value: f32) {
        let bits = value.to_bits();
        match self {
            Self::Inline { items, len } => {
                if items[..*len].iter().any(|old| old.to_bits() == bits) {
                    return;
                }
                if *len < INLINE_STEP_HEIGHTS_CAP {
                    items[*len] = value;
                    *len += 1;
                } else {
                    let mut vec = Vec::with_capacity(INLINE_STEP_HEIGHTS_CAP * 2);
                    vec.extend_from_slice(&items[..*len]);
                    vec.push(value);
                    *self = Self::Heap(vec);
                }
            }
            Self::Heap(vec) => {
                if !vec.iter().any(|old| old.to_bits() == bits) {
                    vec.push(value);
                }
            }
        }
    }

    #[inline]
    fn sort(&mut self) {
        match self {
            Self::Inline { items, len } => items[..*len].sort_unstable_by(f32::total_cmp),
            Self::Heap(vec) => vec.sort_unstable_by(f32::total_cmp),
        }
    }
}

pub(super) fn collect_step_heights(
    step_box: CollisionBox,
    colliders: &[TaggedBox],
    max_step: f32,
    current_y: f32,
) -> StepHeights {
    let mut heights = StepHeights::new();
    let min_y = step_box.minimum[1];
    for collider in colliders {
        for coord in [collider.bounds.minimum[1], collider.bounds.maximum[1]] {
            let height = (coord - min_y) as f32;
            if height < 0.0 || height == current_y || height > max_step {
                continue;
            }
            let normalized = if height.is_nan() { f32::NAN } else { height };
            heights.push_unique(normalized);
        }
    }
    heights.sort();
    heights
}

fn checked_cell_bound(value: f64) -> Option<i32> {
    let floored = value.floor();
    if !floored.is_finite() || floored < f64::from(i32::MIN) || floored > f64::from(i32::MAX) {
        return None;
    }
    Some(floored as i32)
}

pub(super) fn collect_colliders<W: CollisionWorld>(
    world: &mut W,
    query: CollisionBox,
    out: &mut InlineColliders,
) -> Result<CollisionBox, CollisionError<W::Error>> {
    out.clear();
    let padded = CollisionBox::new(
        [
            query.minimum[0] - COLLISION_EPSILON,
            query.minimum[1] - COLLISION_EPSILON,
            query.minimum[2] - COLLISION_EPSILON,
        ],
        [
            query.maximum[0] + COLLISION_EPSILON,
            query.maximum[1] + COLLISION_EPSILON,
            query.maximum[2] + COLLISION_EPSILON,
        ],
    );
    let mut min_cell = [0i32; 3];
    let mut max_cell = [0i32; 3];
    let mut total_cells = 1u64;
    for axis in 0..3 {
        // Shift Y min down by 0.5 so 1.5-block tall colliders (fences, walls, gates) are collected
        // without probing an extra row below integer Y boundaries.
        let min_coord = if axis == 1 {
            padded.minimum[axis] - 0.5
        } else {
            padded.minimum[axis]
        };
        let low = checked_cell_bound(min_coord).ok_or(CollisionError::InvalidInput)?;
        let high = checked_cell_bound(padded.maximum[axis]).ok_or(CollisionError::InvalidInput)?;
        if low > high {
            return Err(CollisionError::InvalidInput);
        }
        let span = (i64::from(high) - i64::from(low) + 1) as u64;
        total_cells = total_cells
            .checked_mul(span)
            .filter(|&count| count <= MAX_SCAN_CELLS)
            .ok_or(CollisionError::InvalidInput)?;
        min_cell[axis] = low;
        max_cell[axis] = high;
    }

    let mut cached_section: Option<(i32, i32, i32, bool)> = None;
    let max_x_end = i64::from(max_cell[0]) + 1;
    for y in i64::from(min_cell[1])..=i64::from(max_cell[1]) {
        let yi = y as i32;
        let sy = yi >> 4;
        for z in i64::from(min_cell[2])..=i64::from(max_cell[2]) {
            let zi = z as i32;
            let cz = zi >> 4;
            let mut x = i64::from(min_cell[0]);
            while x < max_x_end {
                let xi = x as i32;
                let cx = xi >> 4;
                let empty = match cached_section {
                    Some((scx, scz, ssy, empty)) if scx == cx && scz == cz && ssy == sy => empty,
                    _ => {
                        let empty = world.section_is_empty([cx, cz], sy);
                        cached_section = Some((cx, cz, sy, empty));
                        empty
                    }
                };
                if empty {
                    x = ((i64::from(cx) + 1) << 4).min(max_x_end);
                    continue;
                }
                let pos = [xi, yi, zi];
                match world.cell(pos).map_err(CollisionError::World)? {
                    CellBoxes::Empty => {}
                    CellBoxes::Unloaded => {
                        let world_box = CollisionBox::UNIT.offset(pos);
                        if world_box.intersects(padded) {
                            out.push(TaggedBox {
                                bounds: world_box,
                                unknown: true,
                            });
                        }
                    }
                    CellBoxes::One(local) => {
                        let world_box = local.offset(pos);
                        if world_box.intersects(padded) {
                            out.push(TaggedBox {
                                bounds: world_box,
                                unknown: false,
                            });
                        }
                    }
                    CellBoxes::Slice(boxes) => {
                        for local in boxes {
                            let world_box = CollisionBox::new(
                                local.minimum.map(f64::from),
                                local.maximum.map(f64::from),
                            )
                            .offset(pos);
                            if world_box.intersects(padded) {
                                out.push(TaggedBox {
                                    bounds: world_box,
                                    unknown: false,
                                });
                            }
                        }
                    }
                }
                x += 1;
            }
        }
    }
    Ok(padded)
}

pub(super) fn box_collides<W: CollisionWorld>(
    world: &mut W,
    bounds: CollisionBox,
) -> Result<bool, CollisionError<W::Error>> {
    let mut min_cell = [0i32; 3];
    let mut max_cell = [0i32; 3];
    let mut total_cells = 1u64;
    for axis in 0..3 {
        let min_coord = if axis == 1 {
            bounds.minimum[axis] - 0.5
        } else {
            bounds.minimum[axis]
        };
        let low = checked_cell_bound(min_coord).ok_or(CollisionError::InvalidInput)?;
        let high = checked_cell_bound(bounds.maximum[axis]).ok_or(CollisionError::InvalidInput)?;
        if low > high {
            return Err(CollisionError::InvalidInput);
        }
        let span = (i64::from(high) - i64::from(low) + 1) as u64;
        total_cells = total_cells
            .checked_mul(span)
            .filter(|&count| count <= MAX_SCAN_CELLS)
            .ok_or(CollisionError::InvalidInput)?;
        min_cell[axis] = low;
        max_cell[axis] = high;
    }

    let mut cached_section: Option<(i32, i32, i32, bool)> = None;
    let max_x_end = i64::from(max_cell[0]) + 1;
    for y in i64::from(min_cell[1])..=i64::from(max_cell[1]) {
        let yi = y as i32;
        let sy = yi >> 4;
        for z in i64::from(min_cell[2])..=i64::from(max_cell[2]) {
            let zi = z as i32;
            let cz = zi >> 4;
            let mut x = i64::from(min_cell[0]);
            while x < max_x_end {
                let xi = x as i32;
                let cx = xi >> 4;
                let empty = match cached_section {
                    Some((scx, scz, ssy, empty)) if scx == cx && scz == cz && ssy == sy => empty,
                    _ => {
                        let empty = world.section_is_empty([cx, cz], sy);
                        cached_section = Some((cx, cz, sy, empty));
                        empty
                    }
                };
                if empty {
                    x = ((i64::from(cx) + 1) << 4).min(max_x_end);
                    continue;
                }
                let pos = [xi, yi, zi];
                match world.cell(pos).map_err(CollisionError::World)? {
                    CellBoxes::Empty => {}
                    CellBoxes::Unloaded => {
                        if CollisionBox::UNIT.offset(pos).intersects(bounds) {
                            return Ok(true);
                        }
                    }
                    CellBoxes::One(local) => {
                        if local.offset(pos).intersects(bounds) {
                            return Ok(true);
                        }
                    }
                    CellBoxes::Slice(boxes) => {
                        for local in boxes {
                            let world_box = CollisionBox::new(
                                local.minimum.map(f64::from),
                                local.maximum.map(f64::from),
                            )
                            .offset(pos);
                            if world_box.intersects(bounds) {
                                return Ok(true);
                            }
                        }
                    }
                }
                x += 1;
            }
        }
    }
    Ok(false)
}

pub(super) fn slab_hits_collider<W: CollisionWorld>(
    world: &mut W,
    slab: CollisionBox,
    axis: usize,
    positive: bool,
    scanned: CollisionBox,
    colliders: &[TaggedBox],
) -> bool {
    let (cur_edge, next_edge) = if positive {
        (slab.minimum[axis], slab.maximum[axis])
    } else {
        (slab.maximum[axis], slab.minimum[axis])
    };
    let p = (axis + 1) % 3;
    let q = (axis + 2) % 3;
    let hits = |collider: CollisionBox| -> bool {
        slab.minimum[p] < collider.maximum[p]
            && slab.maximum[p] > collider.minimum[p]
            && slab.minimum[q] < collider.maximum[q]
            && slab.maximum[q] > collider.minimum[q]
            && if positive {
                next_edge > collider.minimum[axis]
                    && cur_edge <= collider.minimum[axis] + COLLISION_EPSILON
            } else {
                next_edge < collider.maximum[axis]
                    && cur_edge >= collider.maximum[axis] - COLLISION_EPSILON
            }
    };
    if (0..3)
        .all(|i| slab.minimum[i] >= scanned.minimum[i] && slab.maximum[i] <= scanned.maximum[i])
    {
        return colliders.iter().any(|c| hits(c.bounds));
    }
    let mut min_cell = [0i32; 3];
    let mut max_cell = [0i32; 3];
    for i in 0..3 {
        let min_coord = if i == 1 {
            slab.minimum[i] - 0.5
        } else {
            slab.minimum[i]
        };
        let (Some(low), Some(high)) = (
            checked_cell_bound(min_coord),
            checked_cell_bound(slab.maximum[i]),
        ) else {
            return true;
        };
        if low > high {
            return true;
        }
        min_cell[i] = low;
        max_cell[i] = high;
    }
    let mut cached_section: Option<(i32, i32, i32, bool)> = None;
    let max_x_end = i64::from(max_cell[0]) + 1;
    for y in i64::from(min_cell[1])..=i64::from(max_cell[1]) {
        let yi = y as i32;
        let sy = yi >> 4;
        for z in i64::from(min_cell[2])..=i64::from(max_cell[2]) {
            let zi = z as i32;
            let cz = zi >> 4;
            let mut x = i64::from(min_cell[0]);
            while x < max_x_end {
                let xi = x as i32;
                let cx = xi >> 4;
                let empty = match cached_section {
                    Some((scx, scz, ssy, empty)) if scx == cx && scz == cz && ssy == sy => empty,
                    _ => {
                        let empty = world.section_is_empty([cx, cz], sy);
                        cached_section = Some((cx, cz, sy, empty));
                        empty
                    }
                };
                if empty {
                    x = ((i64::from(cx) + 1) << 4).min(max_x_end);
                    continue;
                }
                let pos = [xi, yi, zi];
                match world.cell(pos) {
                    Err(_) => return true,
                    Ok(CellBoxes::Empty) => {}
                    Ok(CellBoxes::Unloaded) => {
                        if hits(CollisionBox::UNIT.offset(pos)) {
                            return true;
                        }
                    }
                    Ok(CellBoxes::One(local)) => {
                        if hits(local.offset(pos)) {
                            return true;
                        }
                    }
                    Ok(CellBoxes::Slice(boxes)) => {
                        if boxes.iter().any(|b| {
                            hits(
                                CollisionBox::new(
                                    b.minimum.map(f64::from),
                                    b.maximum.map(f64::from),
                                )
                                .offset(pos),
                            )
                        }) {
                            return true;
                        }
                    }
                }
                x += 1;
            }
        }
    }
    false
}
