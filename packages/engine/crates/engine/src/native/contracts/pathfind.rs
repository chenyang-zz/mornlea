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

const PASSABLE_WORDS: usize = 1024;
pub(crate) const MAX_GRID_CELLS: usize = 131_072;

#[derive(Debug, Clone)]
enum TableBits {
    Owned(Box<[u64; PASSABLE_WORDS]>),
    Static(&'static [u64; PASSABLE_WORDS]),
}

#[derive(Debug, Clone)]
pub struct PathBlockTable {
    bits: TableBits,
}

impl PartialEq for PathBlockTable {
    fn eq(&self, other: &Self) -> bool {
        self.as_words() == other.as_words()
    }
}

impl Eq for PathBlockTable {}

impl PathBlockTable {
    pub const fn pack_passable_ids(passable: &[u16]) -> [u64; PASSABLE_WORDS] {
        let mut words = [0u64; PASSABLE_WORDS];
        let mut i = 0;
        while i < passable.len() {
            let id = passable[i] as usize;
            words[id >> 6] |= 1u64 << (id & 63);
            i += 1;
        }
        words
    }

    pub const fn pack_passable_ranges(ranges: &[(u16, u16)]) -> [u64; PASSABLE_WORDS] {
        let mut words = [0u64; PASSABLE_WORDS];
        let mut i = 0;
        while i < ranges.len() {
            let (first, last) = ranges[i];
            let mut id = first as usize;
            let end = last as usize;
            while id <= end {
                words[id >> 6] |= 1u64 << (id & 63);
                id += 1;
            }
            i += 1;
        }
        words
    }

    pub const fn from_static(words: &'static [u64; PASSABLE_WORDS]) -> Self {
        Self {
            bits: TableBits::Static(words),
        }
    }

    pub fn from_passable_ids(passable: &[u16]) -> Result<Self, PathError> {
        let mut words = Vec::new();
        words
            .try_reserve_exact(PASSABLE_WORDS)
            .map_err(|_| PathError::Allocation)?;
        words.resize(PASSABLE_WORDS, 0);
        for &id in passable {
            let idx = usize::from(id);
            words[idx >> 6] |= 1u64 << (idx & 63);
        }
        let words: Box<[u64; PASSABLE_WORDS]> = words
            .into_boxed_slice()
            .try_into()
            .map_err(|_| PathError::Allocation)?;
        Ok(Self {
            bits: TableBits::Owned(words),
        })
    }

    #[inline]
    pub(crate) fn as_words(&self) -> &[u64; PASSABLE_WORDS] {
        match &self.bits {
            TableBits::Owned(words) => words,
            TableBits::Static(words) => words,
        }
    }

    #[inline]
    pub fn is_passable(&self, id: u16) -> bool {
        let idx = usize::from(id);
        (self.as_words()[idx >> 6] >> (idx & 63)) & 1 != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathGrid {
    pub(crate) origin: PathCell,
    pub(crate) size: [u32; 3],
    pub(crate) blocks: Box<[u16]>,
    pub(crate) passability: PathBlockTable,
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
        Ok(Self {
            origin,
            size,
            blocks,
            passability,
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
}

impl PathResult {
    pub fn new(waypoints: Box<[PathCell]>, revisions: Box<[PathRevision]>) -> Self {
        Self {
            waypoints,
            revisions,
        }
    }

    pub fn waypoints(&self) -> &[PathCell] {
        &self.waypoints
    }

    pub fn revisions(&self) -> &[PathRevision] {
        &self.revisions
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
