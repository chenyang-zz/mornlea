use crate::native::contracts::pathfind::PathType;

#[derive(Clone, Copy)]
pub(super) struct GridView<'a> {
    pub(super) blocks: &'a [u16],
    pub(super) table: &'a [PathType],
    pub(super) has_water: bool,
    pub(super) size: [u32; 3],
    pub(super) stride_x: u32,
}

impl GridView<'_> {
    #[inline]
    pub(super) fn block_type(self, id: u16) -> PathType {
        self.table
            .get(usize::from(id))
            .copied()
            .unwrap_or(PathType::Blocked)
    }
}

#[inline]
fn has_adjacent_water(view: GridView<'_>, lx: u32, ly: u32, lz: u32) -> bool {
    let x_min = lx.saturating_sub(1);
    let x_max = (lx + 1).min(view.size[0] - 1);
    let y_min = ly.saturating_sub(1);
    let y_max = (ly + 1).min(view.size[1] - 1);
    let z_min = lz.saturating_sub(1);
    let z_max = (lz + 1).min(view.size[2] - 1);
    for nx in x_min..=x_max {
        let x_base = nx * view.stride_x;
        for nz in z_min..=z_max {
            if nx == lx && nz == lz {
                continue;
            }
            let col_base = (x_base + nz * view.size[1]) as usize;
            for ny in y_min..=y_max {
                if view.block_type(view.blocks[col_base + ny as usize]) == PathType::Water {
                    return true;
                }
            }
        }
    }
    false
}

#[inline]
fn walk_path_type(view: GridView<'_>, idx: usize, lx: u32, ly: u32, lz: u32) -> PathType {
    let raw = view.block_type(view.blocks[idx]);
    match raw {
        PathType::Open | PathType::DoorUpper => {
            if view.block_type(view.blocks[idx - 1]) == PathType::Blocked {
                if view.has_water && has_adjacent_water(view, lx, ly, lz) {
                    PathType::WaterBorder
                } else {
                    PathType::Walkable
                }
            } else {
                PathType::Open
            }
        }
        kind if kind.is_door_open() => {
            if view.block_type(view.blocks[idx - 1]) == PathType::Blocked {
                kind
            } else {
                PathType::Open
            }
        }
        _ => raw,
    }
}

#[inline]
pub(super) fn mob_path_type_at(
    view: GridView<'_>,
    idx: usize,
    lx: u32,
    ly: u32,
    lz: u32,
) -> PathType {
    if ly == 0 || ly + 1 >= view.size[1] {
        return PathType::Blocked;
    }
    let feet = walk_path_type(view, idx, lx, ly, lz);
    let feet_malus = feet.malus_milli();
    if feet_malus < 0 {
        return feet;
    }
    let head = view.block_type(view.blocks[idx + 1]);
    let head_malus = head.malus_milli();
    if head_malus < 0 {
        return head;
    }
    if feet == PathType::Open {
        return PathType::Open;
    }
    if head_malus > feet_malus || head == PathType::Water {
        head
    } else {
        feet
    }
}

#[inline]
pub(super) fn mob_path_type(view: GridView<'_>, lx: u32, ly: u32, lz: u32) -> PathType {
    let idx = (lx * view.stride_x + lz * view.size[1] + ly) as usize;
    mob_path_type_at(view, idx, lx, ly, lz)
}
