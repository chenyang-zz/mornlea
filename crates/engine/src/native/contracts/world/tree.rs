use super::super::KernelError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeRequest {
    pub seed: i64,
    pub root: [i32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeBlock {
    pub offset: [i8; 3],
    pub block: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeBlocks {
    pub(crate) records: [TreeBlock; 128],
    pub(crate) len: usize,
}

impl TreeBlocks {
    pub fn from_parts(records: [TreeBlock; 128], len: usize) -> Result<Self, KernelError> {
        if len > 128 {
            return Err(KernelError::InvalidInput);
        }
        Ok(Self { records, len })
    }

    pub fn records(&self) -> &[TreeBlock] {
        &self.records[..self.len]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TreeSpecies {
    Oak = 0,
    Birch = 1,
    Spruce = 2,
    Jungle = 3,
    Acacia = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeciesTreeRequest {
    pub seed: i64,
    pub root: [i32; 3],
    pub species: TreeSpecies,
    pub log_block: u16,
    pub leaves_block: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeciesTreeBlocks {
    pub(crate) records: [TreeBlock; 256],
    pub(crate) len: usize,
}

impl SpeciesTreeBlocks {
    pub fn from_parts(records: [TreeBlock; 256], len: usize) -> Result<Self, KernelError> {
        if len > 256 {
            return Err(KernelError::InvalidInput);
        }
        Ok(Self { records, len })
    }

    pub fn records(&self) -> &[TreeBlock] {
        &self.records[..self.len]
    }
}

pub trait TreeOp {
    fn tree_blocks(&self, request: &TreeRequest) -> Result<TreeBlocks, KernelError>;

    fn species_tree_blocks(
        &self,
        request: &SpeciesTreeRequest,
    ) -> Result<SpeciesTreeBlocks, KernelError>;
}
