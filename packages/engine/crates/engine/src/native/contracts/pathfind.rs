#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PathCell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathRevision {
    pub chunk: [i32; 2],
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    InvalidGrid,
    InvalidRevision,
    ScratchTooSmall,
    Unreachable,
    BudgetExceeded,
    Allocation,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathType {
    Blocked = 0,
    Open = 1,
    Walkable = 2,
    Water = 3,
    WaterBorder = 4,
    DoorOpen = 5,
    DoorWoodClosed = 6,
    DoorOpenPosX = 7,
    DoorOpenNegX = 8,
    DoorOpenPosZ = 9,
    DoorOpenNegZ = 10,
    DoorUpper = 11,
}

impl PathType {
    /// Horizon-aligned traversal malus: negative blocks entry, positive penalizes cost.
    #[inline]
    pub const fn malus(self) -> f32 {
        self.malus_milli() as f32 / 1000.0
    }

    #[inline]
    pub(crate) const fn malus_milli(self) -> i32 {
        match self {
            Self::Blocked | Self::DoorWoodClosed => -1000,
            Self::Water | Self::WaterBorder => 8000,
            Self::Open
            | Self::Walkable
            | Self::DoorOpen
            | Self::DoorOpenPosX
            | Self::DoorOpenNegX
            | Self::DoorOpenPosZ
            | Self::DoorOpenNegZ
            | Self::DoorUpper => 0,
        }
    }

    #[inline]
    pub const fn is_passable(self) -> bool {
        self.malus_milli() >= 0
    }

    #[inline]
    pub const fn is_door_open(self) -> bool {
        matches!(
            self,
            Self::DoorOpen
                | Self::DoorOpenPosX
                | Self::DoorOpenNegX
                | Self::DoorOpenPosZ
                | Self::DoorOpenNegZ
        )
    }

    #[inline]
    pub const fn door_panel_face(self) -> Option<(i32, i32)> {
        match self {
            Self::DoorOpenPosX => Some((1, 0)),
            Self::DoorOpenNegX => Some((-1, 0)),
            Self::DoorOpenPosZ => Some((0, 1)),
            Self::DoorOpenNegZ => Some((0, -1)),
            _ => None,
        }
    }
}

pub(crate) const MAX_GRID_CELLS: usize = 131_072;

#[derive(Debug, Clone)]
enum TableStorage {
    Owned(Box<[PathType]>),
    Static(&'static [PathType]),
}

#[derive(Debug, Clone, Copy)]
enum WaterScan {
    None,
    Range { first: u16, span: u16 },
    Table,
}

impl WaterScan {
    const fn from_slice(types: &[PathType]) -> Self {
        let len = if types.len() > 65_536 {
            65_536
        } else {
            types.len()
        };
        let mut first: Option<u16> = None;
        let mut last: u16 = 0;
        let mut closed_gap = false;
        let mut i = 0;
        while i < len {
            if matches!(types[i], PathType::Water) {
                match first {
                    None => {
                        first = Some(i as u16);
                        last = i as u16;
                    }
                    Some(_) if closed_gap => return Self::Table,
                    Some(_) => last = i as u16,
                }
            } else if first.is_some() {
                closed_gap = true;
            }
            i += 1;
        }
        match first {
            Some(lo) => Self::Range {
                first: lo,
                span: last - lo,
            },
            None => Self::None,
        }
    }

    #[inline]
    fn grid_has_water(self, blocks: &[u16], types: &[PathType]) -> bool {
        match self {
            Self::None => false,
            Self::Range { first, span } => blocks.chunks(64).any(|chunk| {
                let mut found = false;
                for &id in chunk {
                    found |= id.wrapping_sub(first) <= span;
                }
                found
            }),
            Self::Table => blocks
                .iter()
                .any(|&id| matches!(types.get(usize::from(id)), Some(PathType::Water))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PathBlockTable {
    storage: TableStorage,
    water_scan: WaterScan,
}

impl PartialEq for PathBlockTable {
    fn eq(&self, other: &Self) -> bool {
        self.trimmed() == other.trimmed()
    }
}

impl Eq for PathBlockTable {}

impl PathBlockTable {
    pub const fn pack_table<const N: usize>(ranges: &[(u16, u16, PathType)]) -> [PathType; N] {
        let mut table = [PathType::Blocked; N];
        let mut i = 0;
        while i < ranges.len() {
            let (first, last, kind) = ranges[i];
            let mut id = first as usize;
            let end = last as usize;
            while id <= end {
                table[id] = kind;
                id += 1;
            }
            i += 1;
        }
        table
    }

    pub const fn from_static(types: &'static [PathType]) -> Self {
        Self {
            storage: TableStorage::Static(types),
            water_scan: WaterScan::from_slice(types),
        }
    }

    pub fn try_from_entries(entries: &[(u16, PathType)]) -> Result<Self, PathError> {
        let max_len = entries
            .iter()
            .filter(|&&(_, kind)| kind != PathType::Blocked)
            .map(|&(id, _)| usize::from(id) + 1)
            .max()
            .unwrap_or(0);
        let mut table = Vec::new();
        table
            .try_reserve_exact(max_len)
            .map_err(|_| PathError::Allocation)?;
        table.resize(max_len, PathType::Blocked);
        for &(id, kind) in entries {
            let idx = usize::from(id);
            if idx < table.len() {
                table[idx] = kind;
            }
        }
        let trimmed_len = table
            .iter()
            .rposition(|&kind| kind != PathType::Blocked)
            .map_or(0, |last| last + 1);
        let boxed = Self::try_trim_boxed(table, trimmed_len)?;
        let water_scan = WaterScan::from_slice(&boxed);
        Ok(Self {
            storage: TableStorage::Owned(boxed),
            water_scan,
        })
    }

    fn try_trim_boxed(
        table: Vec<PathType>,
        trimmed_len: usize,
    ) -> Result<Box<[PathType]>, PathError> {
        if trimmed_len == table.len() {
            return Ok(table.into_boxed_slice());
        }
        let mut trimmed = Vec::new();
        trimmed
            .try_reserve_exact(trimmed_len)
            .map_err(|_| PathError::Allocation)?;
        trimmed.extend_from_slice(&table[..trimmed_len]);
        Ok(trimmed.into_boxed_slice())
    }

    pub fn from_passable_ids(passable: &[u16]) -> Result<Self, PathError> {
        let len = passable
            .iter()
            .map(|&id| usize::from(id) + 1)
            .max()
            .unwrap_or(0);
        let mut table = Vec::new();
        table
            .try_reserve_exact(len)
            .map_err(|_| PathError::Allocation)?;
        table.resize(len, PathType::Blocked);
        for &id in passable {
            table[usize::from(id)] = PathType::Open;
        }
        Ok(Self {
            storage: TableStorage::Owned(table.into_boxed_slice()),
            water_scan: WaterScan::None,
        })
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[PathType] {
        match &self.storage {
            TableStorage::Owned(types) => types,
            TableStorage::Static(types) => types,
        }
    }

    fn trimmed(&self) -> &[PathType] {
        let slice = self.as_slice();
        let len = slice
            .iter()
            .rposition(|&kind| kind != PathType::Blocked)
            .map_or(0, |last| last + 1);
        &slice[..len]
    }

    #[inline]
    pub fn path_type(&self, id: u16) -> PathType {
        self.as_slice()
            .get(usize::from(id))
            .copied()
            .unwrap_or(PathType::Blocked)
    }

    #[inline]
    pub fn is_passable(&self, id: u16) -> bool {
        self.path_type(id).is_passable()
    }

    #[inline]
    pub(crate) fn grid_has_water(&self, blocks: &[u16]) -> bool {
        self.water_scan.grid_has_water(blocks, self.as_slice())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathGrid {
    pub(crate) origin: PathCell,
    pub(crate) size: [u32; 3],
    pub(crate) blocks: Box<[u16]>,
    pub(crate) passability: PathBlockTable,
    pub(crate) has_water: bool,
    pub(crate) revisions: Vec<PathRevision>,
}

impl PathGrid {
    pub fn try_new(
        origin: PathCell,
        size: [u32; 3],
        blocks: Box<[u16]>,
        passability: PathBlockTable,
        mut revisions: Vec<PathRevision>,
    ) -> Result<Self, PathError> {
        if size[0] == 0 || size[1] == 0 || size[2] == 0 {
            return Err(PathError::InvalidGrid);
        }
        let cells = (size[0] as usize)
            .checked_mul(size[1] as usize)
            .and_then(|count| count.checked_mul(size[2] as usize))
            .ok_or(PathError::InvalidGrid)?;
        if cells > MAX_GRID_CELLS || blocks.len() != cells {
            return Err(PathError::InvalidGrid);
        }
        #[allow(clippy::needless_range_loop)]
        for axis in 0..3 {
            let o = match axis {
                0 => origin.x as i64,
                1 => origin.y as i64,
                _ => origin.z as i64,
            };
            let far = o + (size[axis] - 1) as i64;
            if far < i32::MIN as i64 || far > i32::MAX as i64 {
                return Err(PathError::InvalidGrid);
            }
        }
        if revisions.len() > 9 {
            return Err(PathError::InvalidRevision);
        }
        // Conflicts are checked before in-place deduplication can discard identity.
        revisions.sort_unstable_by_key(|a| a.chunk);
        if revisions
            .windows(2)
            .any(|pair| pair[0].chunk == pair[1].chunk && pair[0].revision != pair[1].revision)
        {
            return Err(PathError::InvalidRevision);
        }
        revisions.dedup_by_key(|revision| revision.chunk);
        let has_water = passability.grid_has_water(&blocks);
        Ok(Self {
            origin,
            size,
            blocks,
            passability,
            has_water,
            revisions,
        })
    }

    pub fn origin(&self) -> PathCell {
        self.origin
    }

    pub fn size(&self) -> [u32; 3] {
        self.size
    }

    pub fn revisions(&self) -> &[PathRevision] {
        &self.revisions
    }
}

pub struct PathScratch {
    pub(crate) space: crate::pathfind::SearchSpace,
}

impl std::fmt::Debug for PathScratch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PathScratch")
            .field("capacity", &self.capacity())
            .finish()
    }
}

impl PathScratch {
    /// Reserves every working buffer once within the grid cell bound.
    /// Allocation failure leaves no partially constructed scratch available.
    pub fn try_with_capacity(cells: usize) -> Result<Self, PathError> {
        if cells > MAX_GRID_CELLS {
            return Err(PathError::InvalidGrid);
        }
        Ok(Self {
            space: crate::pathfind::SearchSpace::try_new(cells)?,
        })
    }

    pub fn capacity(&self) -> usize {
        self.space.capacity()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathResult {
    pub(crate) waypoints: Box<[PathCell]>,
    pub(crate) revisions: Box<[PathRevision]>,
    pub(crate) reached: bool,
}

impl PathResult {
    pub fn new(waypoints: Box<[PathCell]>, revisions: Box<[PathRevision]>, reached: bool) -> Self {
        Self {
            waypoints,
            revisions,
            reached,
        }
    }

    pub fn waypoints(&self) -> &[PathCell] {
        &self.waypoints
    }

    pub fn revisions(&self) -> &[PathRevision] {
        &self.revisions
    }

    pub fn reached(&self) -> bool {
        self.reached
    }
}

pub trait PathfindOp {
    fn find(
        &self,
        grid: &PathGrid,
        start: PathCell,
        goal: PathCell,
        scratch: &mut PathScratch,
    ) -> Result<PathResult, PathError>;
}
