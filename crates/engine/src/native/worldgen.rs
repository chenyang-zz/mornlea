use crate::native::contracts::KernelError;
use crate::native::contracts::world::{CHUNK_BIOME_VOLUME, Materials, WorldgenOp, WorldgenParams};
use crate::worldgen::CHUNK_VOLUME;

/// Builds owned numerical inputs with the Go-compatible seeded permutation.
/// Material validation remains at the typed boundary; dimension policy belongs to callers.
pub fn seeded_params(seed: i64, materials: Materials) -> Result<WorldgenParams, KernelError> {
    WorldgenParams::try_new(seed, materials, super::go_random::permutation(seed))
}

/// Selects a dry Overworld spawn anchor in chunk coordinates for a new world.
pub fn overworld_spawn_anchor(params: &WorldgenParams) -> Option<[i32; 2]> {
    let params = params.as_legacy();
    if !params.is_overworld() {
        return None;
    }
    crate::worldgen::spawn::anchor(&params)
}

pub struct NativeWorldgen;

impl WorldgenOp for NativeWorldgen {
    fn generate_chunk(
        &self,
        params: &WorldgenParams,
        chunk: [i32; 2],
        dst: &mut [u16],
    ) -> Result<usize, KernelError> {
        if dst.len() < CHUNK_VOLUME {
            return Err(KernelError::OutputTooSmall {
                needed: CHUNK_VOLUME,
                available: dst.len(),
            });
        }
        params
            .as_legacy()
            .generate_chunk(chunk[0], chunk[1], &mut dst[..CHUNK_VOLUME]);
        Ok(CHUNK_VOLUME)
    }

    fn generate_chunk_with_biomes(
        &self,
        params: &WorldgenParams,
        chunk: [i32; 2],
        blocks: &mut [u16],
        biomes: &mut [u8],
    ) -> Result<(usize, usize), KernelError> {
        if blocks.len() < CHUNK_VOLUME {
            return Err(KernelError::OutputTooSmall {
                needed: CHUNK_VOLUME,
                available: blocks.len(),
            });
        }
        if biomes.len() < CHUNK_BIOME_VOLUME {
            return Err(KernelError::OutputTooSmall {
                needed: CHUNK_BIOME_VOLUME,
                available: biomes.len(),
            });
        }
        params.as_legacy().generate_chunk_with_biomes(
            chunk[0],
            chunk[1],
            &mut blocks[..CHUNK_VOLUME],
            &mut biomes[..CHUNK_BIOME_VOLUME],
        );
        Ok((CHUNK_VOLUME, CHUNK_BIOME_VOLUME))
    }
}
