use crate::native::contracts::KernelError;
use crate::native::contracts::world::{
    SpeciesTreeBlocks, SpeciesTreeRequest, TreeBlock, TreeBlocks, TreeOp, TreeRequest,
};
use crate::worldgen::{
    self, SPECIES_TREE_MAX_RECORDS, SPECIES_TREE_MAX_ROOT_Y, SPECIES_TREE_RADIUS,
    SpeciesTreeBlocksRequest, TreeBlocksRequest, WORLD_MIN_Y,
};

const STAGE_RECORDS: usize = 128;

/// Zero-sized native provider for bounded runtime tree geometry.
pub struct NativeTree;

impl TreeOp for NativeTree {
    /// Evaluates the runtime tree at the requested root into an owned record
    /// block.
    ///
    /// Admission mirrors the shared tree request gate before any geometry is
    /// read: the X/Z +-2 neighborhood must be representable because geometry
    /// reaches it and unchecked addition would wrap, and the root Y must keep
    /// the worst-case tree inside the world (`-64..=311`). Every seed is
    /// accepted. A rejected request returns `InvalidInput` and produces no
    /// records.
    fn tree_blocks(&self, request: &TreeRequest) -> Result<TreeBlocks, KernelError> {
        let root = request.root;
        let neighborhood_fits = root[0].checked_add(2).is_some()
            && root[0].checked_sub(2).is_some()
            && root[2].checked_add(2).is_some()
            && root[2].checked_sub(2).is_some();
        if !neighborhood_fits || !(-64..=311).contains(&root[1]) {
            return Err(KernelError::InvalidInput);
        }
        let blocks_request = TreeBlocksRequest {
            seed: request.seed,
            x: root[0],
            y: root[1],
            z: root[2],
        };
        let mut records = [TreeBlock {
            offset: [0; 3],
            block: 0,
        }; STAGE_RECORDS];
        let mut len = 0usize;
        let count = worldgen::visit_tree_blocks(&blocks_request, |item| {
            records[len] = TreeBlock {
                offset: [item.dx, item.dy, item.dz],
                block: item.block,
            };
            len += 1;
            true
        });
        match count {
            Some(count) if count == len => TreeBlocks::from_parts(records, len),
            _ => Err(KernelError::OutputInvariant),
        }
    }

    /// Evaluates a species-specific runtime tree using caller-supplied log and leaf IDs.
    ///
    /// Validates the X/Z `+-4` neighborhood against overflow, bounds root Y to
    /// `-64..=305` so the tallest jungle canopy stays inside `-64..320`, and requires
    /// distinct non-zero log and leaf block IDs.
    fn species_tree_blocks(
        &self,
        request: &SpeciesTreeRequest,
    ) -> Result<SpeciesTreeBlocks, KernelError> {
        let root = request.root;
        let neighborhood_fits = root[0].checked_add(SPECIES_TREE_RADIUS).is_some()
            && root[0].checked_sub(SPECIES_TREE_RADIUS).is_some()
            && root[2].checked_add(SPECIES_TREE_RADIUS).is_some()
            && root[2].checked_sub(SPECIES_TREE_RADIUS).is_some();
        let valid_blocks = request.log_block != 0
            && request.leaves_block != 0
            && request.log_block != request.leaves_block;
        if !neighborhood_fits
            || !(WORLD_MIN_Y..=SPECIES_TREE_MAX_ROOT_Y).contains(&root[1])
            || !valid_blocks
        {
            return Err(KernelError::InvalidInput);
        }
        let blocks_request = SpeciesTreeBlocksRequest {
            seed: request.seed,
            x: root[0],
            y: root[1],
            z: root[2],
            species: request.species,
            log_block: request.log_block,
            leaves_block: request.leaves_block,
        };
        let mut records = [TreeBlock {
            offset: [0; 3],
            block: 0,
        }; SPECIES_TREE_MAX_RECORDS];
        let mut len = 0usize;
        let count = worldgen::visit_species_tree_blocks(&blocks_request, |item| {
            records[len] = TreeBlock {
                offset: [item.dx, item.dy, item.dz],
                block: item.block,
            };
            len += 1;
            true
        });
        match count {
            Some(count) if count == len => SpeciesTreeBlocks::from_parts(records, len),
            _ => Err(KernelError::OutputInvariant),
        }
    }
}
