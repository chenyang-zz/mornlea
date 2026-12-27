use super::KernelError;

pub const COLLISION_EPSILON: f64 = 1.0e-7;
pub const PLAYER_WIDTH: f64 = 0.6;
pub const PLAYER_HEIGHT: f64 = 1.8;
pub const CROUCH_HEIGHT: f64 = 1.5;
pub const SWIM_HEIGHT: f64 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionBox {
    pub minimum: [f64; 3],
    pub maximum: [f64; 3],
}

impl CollisionBox {
    pub const UNIT: Self = Self {
        minimum: [0.0; 3],
        maximum: [1.0; 3],
    };

    pub const fn new(minimum: [f64; 3], maximum: [f64; 3]) -> Self {
        Self { minimum, maximum }
    }

    #[inline]
    pub fn offset(self, cell: [i32; 3]) -> Self {
        Self {
            minimum: [
                self.minimum[0] + f64::from(cell[0]),
                self.minimum[1] + f64::from(cell[1]),
                self.minimum[2] + f64::from(cell[2]),
            ],
            maximum: [
                self.maximum[0] + f64::from(cell[0]),
                self.maximum[1] + f64::from(cell[1]),
                self.maximum[2] + f64::from(cell[2]),
            ],
        }
    }

    #[inline]
    pub fn translate(self, delta: [f64; 3]) -> Self {
        Self {
            minimum: [
                self.minimum[0] + delta[0],
                self.minimum[1] + delta[1],
                self.minimum[2] + delta[2],
            ],
            maximum: [
                self.maximum[0] + delta[0],
                self.maximum[1] + delta[1],
                self.maximum[2] + delta[2],
            ],
        }
    }

    #[inline]
    pub fn expand_towards(self, delta: [f64; 3]) -> Self {
        let mut minimum = self.minimum;
        let mut maximum = self.maximum;
        for axis in 0..3 {
            if delta[axis] < 0.0 {
                minimum[axis] += delta[axis];
            } else if delta[axis] > 0.0 {
                maximum[axis] += delta[axis];
            }
        }
        Self { minimum, maximum }
    }

    #[inline]
    pub fn intersects(self, other: Self) -> bool {
        self.minimum[0] < other.maximum[0]
            && self.maximum[0] > other.minimum[0]
            && self.minimum[1] < other.maximum[1]
            && self.maximum[1] > other.minimum[1]
            && self.minimum[2] < other.maximum[2]
            && self.maximum[2] > other.minimum[2]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub minimum: [f32; 3],
    pub maximum: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellBoxes<'a> {
    Unloaded,
    Empty,
    One(CollisionBox),
    Slice(&'a [Aabb]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionError<E> {
    InvalidInput,
    World(E),
}

pub trait CollisionWorld {
    type Error;

    fn cell(&mut self, cell: [i32; 3]) -> Result<CellBoxes<'_>, Self::Error>;

    /// Returns `true` only when every block in `section_y` (`y >> 4`) has no
    /// collision box under any neighbor state (so never for `DOOR_UPPER`).
    fn section_is_empty(&mut self, _chunk: [i32; 2], _section_y: i32) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionCell {
    pub(crate) loaded: bool,
    pub(crate) boxes: [Aabb; 8],
    pub(crate) used: u8,
}

impl Default for CollisionCell {
    fn default() -> Self {
        Self {
            loaded: false,
            boxes: [Aabb {
                minimum: [0.0; 3],
                maximum: [0.0; 3],
            }; 8],
            used: 0,
        }
    }
}

impl CollisionCell {
    pub fn try_new(loaded: bool, boxes: [Aabb; 8], used: u8) -> Result<Self, KernelError> {
        if used > 8 {
            return Err(KernelError::InvalidInput);
        }
        for b in &boxes[..used as usize] {
            if !b.minimum[0].is_finite()
                || !b.minimum[1].is_finite()
                || !b.minimum[2].is_finite()
                || !b.maximum[0].is_finite()
                || !b.maximum[1].is_finite()
                || !b.maximum[2].is_finite()
            {
                return Err(KernelError::InvalidInput);
            }
        }
        Ok(Self {
            loaded,
            boxes,
            used,
        })
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn used(&self) -> u8 {
        self.used
    }

    pub fn boxes(&self) -> &[Aabb] {
        &self.boxes[..self.used as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionGrid<'a> {
    pub(crate) origin: [i32; 3],
    pub(crate) dimensions: [u32; 3],
    pub(crate) cells: &'a [CollisionCell],
}

impl<'a> CollisionGrid<'a> {
    pub fn try_new(
        origin: [i32; 3],
        dimensions: [u32; 3],
        cells: &'a [CollisionCell],
    ) -> Result<Self, KernelError> {
        if dimensions[0] == 0 || dimensions[1] == 0 || dimensions[2] == 0 {
            return Err(KernelError::InvalidInput);
        }
        let total_cells = dimensions[0]
            .checked_mul(dimensions[1])
            .and_then(|p| p.checked_mul(dimensions[2]))
            .ok_or(KernelError::InvalidInput)?;
        if total_cells > 4096 || cells.len() != total_cells as usize {
            return Err(KernelError::InvalidInput);
        }
        for axis in 0..3 {
            let orig = origin[axis] as i64;
            let dim_minus_1 = (dimensions[axis] - 1) as i64;
            let far = orig + dim_minus_1;
            if far < i32::MIN as i64 || far > i32::MAX as i64 {
                return Err(KernelError::InvalidInput);
            }
        }
        Ok(Self {
            origin,
            dimensions,
            cells,
        })
    }

    pub fn origin(&self) -> [i32; 3] {
        self.origin
    }

    pub fn dimensions(&self) -> [u32; 3] {
        self.dimensions
    }

    pub fn cells(&self) -> &'a [CollisionCell] {
        self.cells
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionRequest<'a> {
    pub position: [f32; 3],
    pub displacement: [f32; 3],
    pub began_grounded: bool,
    pub step_height: f32,
    pub grid: CollisionGrid<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionResult {
    pub position: [f32; 3],
    pub clipped: [bool; 3],
    pub on_ground: bool,
    pub used_step: bool,
    pub hit_unknown: bool,
}

pub trait CollisionOp {
    fn resolve(&self, request: &CollisionRequest<'_>) -> Result<CollisionResult, KernelError>;
}
