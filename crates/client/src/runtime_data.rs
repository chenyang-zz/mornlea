use std::sync::Arc;

use domain::blocks::BLOCK_ID_MAX;
use domain::{Dimension, WorldPreset};
#[cfg(test)]
use engine::native::contracts::CollisionBox;
use engine::native::contracts::{MeshRegistry, WorldgenParams};

use crate::ClientError;

mod materials_survival;
mod mesh_registry;

pub(crate) fn mesh_registry() -> Result<Arc<MeshRegistry>, ClientError> {
    mesh_registry::build_mesh_registry()
}

#[cfg(test)]
pub(crate) fn rebuild_mesh_registry_with_entries(
    registry: &MeshRegistry,
    entries: &[engine::native::contracts::MeshRegistryEntry],
) -> Result<MeshRegistry, ClientError> {
    mesh_registry::rebuild_mesh_registry_with_entries(registry, entries)
}

pub(crate) fn block_collision_boxes(
    block: u16,
) -> Result<engine::native::contracts::collision::CellBoxes<'static>, ClientError> {
    if block >= BLOCK_ID_MAX {
        return Err(ClientError::InvalidInput);
    }
    Ok(world::block_collision_boxes(block))
}

#[cfg(test)]
pub(crate) fn block_collision_box(block: u16) -> Result<Option<CollisionBox>, ClientError> {
    if block >= BLOCK_ID_MAX {
        return Err(ClientError::InvalidInput);
    }
    Ok(world::block_collision_box(block))
}

pub(crate) fn worldgen_params(
    seed: i64,
    preset: WorldPreset,
    dimension: Dimension,
    fluid_enabled: bool,
) -> Result<Arc<WorldgenParams>, ClientError> {
    world::worldgen_params(seed, preset, dimension, fluid_enabled)
        .map(Arc::new)
        .map_err(|_| ClientError::Internal)
}

pub(crate) fn interaction_target(block: u16) -> bool {
    block < BLOCK_ID_MAX
        && !world::block_ray_shape(
            block,
            engine::native::contracts::raycast::RayBlockMode::Outline,
        )
        .is_empty()
}

#[cfg(test)]
mod tests;
