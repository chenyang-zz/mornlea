use super::super::KernelError;
use super::WorldgenParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LodStep {
    Two,
    Four,
    Eight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LodFace {
    Top = 0,
    NegX = 1,
    PosX = 2,
    NegZ = 3,
    PosZ = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodQuad {
    pub(crate) x: i32,
    pub(crate) z: i32,
    pub(crate) y: i32,
    pub(crate) w: u16,
    pub(crate) d: u16,
    pub(crate) face: LodFace,
    pub(crate) material: u16,
    pub(crate) shade: u8,
}

impl Default for LodQuad {
    fn default() -> Self {
        Self {
            x: 0,
            z: 0,
            y: 0,
            w: 1,
            d: 1,
            face: LodFace::Top,
            material: 0,
            shade: 0,
        }
    }
}

impl LodQuad {
    pub fn x(&self) -> i32 {
        self.x
    }
    pub fn z(&self) -> i32 {
        self.z
    }
    pub fn y(&self) -> i32 {
        self.y
    }
    pub fn w(&self) -> u16 {
        self.w
    }
    pub fn d(&self) -> u16 {
        self.d
    }
    pub fn face(&self) -> LodFace {
        self.face
    }
    pub fn material(&self) -> u16 {
        self.material
    }
    pub fn shade(&self) -> u8 {
        self.shade
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodRequest<'a> {
    pub params: &'a WorldgenParams,
    pub tile: [i32; 2],
    pub step: LodStep,
}

pub struct LodScratch {
    pub(crate) samples: Box<[[i32; 2]; 1156]>,
    pub(crate) stage: Box<[LodQuad; 3136]>,
}

impl LodScratch {
    pub fn try_new() -> Result<Self, KernelError> {
        let samples = vec![[0i32; 2]; 1156].into_boxed_slice();
        let samples = match samples.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        let stage = vec![LodQuad::default(); 3136].into_boxed_slice();
        let stage = match stage.try_into() {
            Ok(b) => b,
            Err(_) => return Err(KernelError::Allocation),
        };
        Ok(Self { samples, stage })
    }
}

pub trait LodOp {
    fn build(
        &self,
        request: &LodRequest<'_>,
        scratch: &mut LodScratch,
        dst: &mut [LodQuad],
    ) -> Result<usize, KernelError>;
}
