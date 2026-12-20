use std::fmt;

pub const RAY_EPSILON: f64 = 1.0e-7;

/// Six cardinal block faces in Horizon's tie-break order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RayFace {
    NegX = 0,
    PosX = 1,
    NegY = 2,
    PosY = 3,
    NegZ = 4,
    PosZ = 5,
}

impl RayFace {
    /// Order matches Horizon `Direction::ALL` (Down, Up, North, South, West, East).
    pub const ALL: [Self; 6] = [
        Self::NegY,
        Self::PosY,
        Self::NegZ,
        Self::PosZ,
        Self::NegX,
        Self::PosX,
    ];

    pub const fn normal(self) -> [i32; 3] {
        match self {
            Self::NegX => [-1, 0, 0],
            Self::PosX => [1, 0, 0],
            Self::NegY => [0, -1, 0],
            Self::PosY => [0, 1, 0],
            Self::NegZ => [0, 0, -1],
            Self::PosZ => [0, 0, 1],
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::NegX => Self::PosX,
            Self::PosX => Self::NegX,
            Self::NegY => Self::PosY,
            Self::PosY => Self::NegY,
            Self::NegZ => Self::PosZ,
            Self::PosZ => Self::NegZ,
        }
    }

    /// Nearest cardinal direction using Horizon `Direction::approximate_nearest` tie rules.
    pub fn approximate_nearest(vector: [f64; 3]) -> Self {
        let [x, y, z] = vector.map(|v| v as f32);
        let mut best = f32::from_bits(1);
        let mut result = Self::NegZ;
        for direction in Self::ALL {
            let [nx, ny, nz] = direction.normal().map(|v| v as f32);
            let dot = x * nx + y * ny + z * nz;
            if dot > best {
                best = dot;
                result = direction;
            }
        }
        result
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl RayBox {
    pub const UNIT: Self = Self {
        min: [0.0; 3],
        max: [1.0; 3],
    };

    pub const fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self { min, max }
    }

    #[inline]
    pub fn contains(self, point: [f64; 3]) -> bool {
        point[0] >= self.min[0]
            && point[0] < self.max[0]
            && point[1] >= self.min[1]
            && point[1] < self.max[1]
            && point[2] >= self.min[2]
            && point[2] < self.max[2]
    }

    #[inline]
    pub fn offset(self, cell: [i32; 3]) -> Self {
        Self {
            min: [
                self.min[0] + f64::from(cell[0]),
                self.min[1] + f64::from(cell[1]),
                self.min[2] + f64::from(cell[2]),
            ],
            max: [
                self.max[0] + f64::from(cell[0]),
                self.max[1] + f64::from(cell[1]),
                self.max[2] + f64::from(cell[2]),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RayShape {
    Empty,
    Box(RayBox),
    Boxes(&'static [RayBox]),
}

impl RayShape {
    #[inline]
    pub const fn as_slice(&self) -> &[RayBox] {
        match self {
            Self::Empty => &[],
            Self::Box(single) => std::slice::from_ref(single),
            Self::Boxes(many) => many,
        }
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Box(_) => false,
            Self::Boxes(many) => many.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub cell: [i32; 3],
    pub face: RayFace,
    pub location: [f64; 3],
    pub inside: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayBlockMode {
    Collider,
    Outline,
    Visual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayFluidMode {
    None,
    SourceOnly,
    Any,
    Water,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayTraversalError {
    NonFinite,
    VisitLimit,
}

impl fmt::Display for RayTraversalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ray traversal failed: {self:?}")
    }
}

impl std::error::Error for RayTraversalError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayError<E> {
    Traversal(RayTraversalError),
    World(E),
}

impl<E: fmt::Display> fmt::Display for RayError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Traversal(err) => err.fmt(f),
            Self::World(err) => err.fmt(f),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for RayError<E> {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldRayHit<B> {
    pub block: B,
    pub hit: RayHit,
}

pub trait RayWorld {
    type Error;
    type Block: Copy;

    fn block(&mut self, cell: [i32; 3]) -> Result<Self::Block, Self::Error>;
    fn block_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayBlockMode,
    ) -> Result<RayShape, Self::Error>;
    fn fluid_shape(
        &mut self,
        block: Self::Block,
        cell: [i32; 3],
        mode: RayFluidMode,
    ) -> Result<RayShape, Self::Error>;
}
