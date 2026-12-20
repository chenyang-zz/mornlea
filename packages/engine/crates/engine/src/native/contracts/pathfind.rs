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
}

impl PathType {
    /// Horizon-aligned traversal malus: negative blocks entry, positive penalizes cost.
    #[inline]
    pub const fn malus(self) -> f32 {
        match self {
            Self::Blocked | Self::DoorWoodClosed => -1.0,
            Self::Water | Self::WaterBorder => 8.0,
            Self::Open | Self::Walkable | Self::DoorOpen => 0.0,
        }
    }

    #[inline]
    pub(crate) const fn malus_milli(self) -> i32 {
        match self {
            Self::Blocked | Self::DoorWoodClosed => -1000,
            Self::Water | Self::WaterBorder => 8000,
            Self::Open | Self::Walkable | Self::DoorOpen => 0,
        }
    }

    #[inline]
    pub const fn is_passable(self) -> bool {
        self.malus_milli() >= 0
    }
}

pub(crate) const MAX_GRID_CELLS: usize = 131_072;

#[derive(Debug, Clone)]
enum TableStorage {
    Owned(Box<[PathType]>),
    Static(&'static [PathType]),
}

#[derive(Debug, Clone)]
pub struct PathBlockTable {
    storage: TableStorage,
    has_water: bool,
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
        let mut has_water = false;
        let mut i = 0;
        while i < types.len() {
            if matches!(types[i], PathType::Water) {
                has_water = true;
                break;
            }
            i += 1;
        }
        Self {
            storage: TableStorage::Static(types),
            has_water,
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
        let boxed = if trimmed_len == table.len() {
            table.into_boxed_slice()
        } else {
            // Re-reserve explicitly so trimming overridden trailing entries stays fallible.
            let mut trimmed = Vec::new();
            trimmed
                .try_reserve_exact(trimmed_len)
                .map_err(|_| PathError::Allocation)?;
            trimmed.extend_from_slice(&table[..trimmed_len]);
            trimmed.into_boxed_slice()
        };
        let has_water = boxed.contains(&PathType::Water);
        Ok(Self {
            storage: TableStorage::Owned(boxed),
            has_water,
        })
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
            has_water: false,
        })
    }

    #[inline]
    fn as_slice(&self) -> &[PathType] {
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
    pub(crate) fn has_water(&self) -> bool {
        self.has_water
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
        let has_water = passability.has_water()
            && blocks
                .iter()
                .any(|&id| passability.path_type(id) == PathType::Water);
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
