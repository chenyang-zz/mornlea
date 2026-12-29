//! Typed native mesh/light provider surface.
//!
//! `MeshRegistry::try_new` validates the registry snapshot once at
//! construction; section calls validate only the origin sample window before
//! building light and staging geometry into the caller's `MeshScratch`.

mod incremental;
pub use incremental::SceneLighting;

use crate::native::contracts::KernelError;
use crate::native::contracts::mesh::{MeshOp, MeshQuad, MeshScratch, MeshView};

/// Builds sky and block light for one typed section view into `scratch`.
///
/// On success the scratch owns the complete level volume and an empty queue;
/// reusing the same scratch for another view resets both before that build.
/// Present height columns require a representable origin-relative sample
/// window; absent columns never use that arithmetic.
pub fn build_light(view: &MeshView<'_>, scratch: &mut MeshScratch) -> Result<(), KernelError> {
    validate_view(view)?;
    crate::light::build_light_view(view, scratch)
}

fn validate_view(view: &MeshView<'_>) -> Result<(), KernelError> {
    if view.heights_present.contains(&true)
        && (view.section_origin_y.checked_sub(16).is_none()
            || view.section_origin_y.checked_add(31).is_none())
    {
        return Err(KernelError::InvalidInput);
    }
    Ok(())
}

/// A geometry-only caller may publish an empty mesh without building light.
/// Validate that shortcut here. Nonempty views are checked by the mesh provider.
pub fn can_skip_meshing(view: &MeshView<'_>) -> Result<bool, KernelError> {
    if !crate::greedy::can_uniform_skip(view) {
        return Ok(false);
    }
    validate_view(view)?;
    Ok(true)
}

/// Zero-sized native provider for one section's mesh geometry.
///
/// Ownership: the provider is stateless. Light levels, the queue and the fixed
/// staging array all live in the caller-owned `MeshScratch`, so a warm caller
/// reuses a single allocation across sections. The provider borrows the view
/// for the call only and never keeps a reference to the destination.
pub struct NativeMesh;

impl MeshOp for NativeMesh {
    /// Builds light and stages the complete quad stream for one validated
    /// section view, then publishes it into `dst` once.
    ///
    /// The registry is validated before any light or geometry work. The shared
    /// geometry core writes checked records into the scratch's fixed 40960-quad
    /// stage: a record whose fields violate the packing domains, or a stream
    /// that would exceed the conservative stage bound, fails with
    /// `OutputInvariant` and leaves `dst` untouched. Only after the exact count
    /// is known is it compared with `dst.len()`: a shorter destination returns
    /// `OutputTooSmall` with the exact count and still publishes nothing, and a
    /// success copies the used prefix once.
    ///
    /// The scratch's level volume and queue hold the light result this call
    /// consumed; the staged prefix is only meaningful until the next `mesh`
    /// call on the same scratch.
    fn mesh(
        &self,
        view: &MeshView<'_>,
        scratch: &mut MeshScratch,
        dst: &mut [MeshQuad],
    ) -> Result<usize, KernelError> {
        super::copy_quads(self.stage(view, scratch)?, dst)
    }
}

impl NativeMesh {
    /// Borrows the completed mesh until the next use of the scratch buffer.
    pub fn stage<'a>(
        &self,
        view: &MeshView<'_>,
        scratch: &'a mut MeshScratch,
    ) -> Result<&'a [MeshQuad], KernelError> {
        validate_view(view)?;
        if crate::greedy::can_uniform_skip(view) {
            return Ok(&[]);
        }
        build_light(view, scratch)?;
        mesh_lit(view, scratch)
    }
}

/// Scene geometry uses directional lighting. Without a retained section the
/// same full solve serves both initial loads and constrained worker budgets.
pub fn mesh_scene<'a>(
    view: &MeshView<'_>,
    scratch: &'a mut MeshScratch,
    previous: Option<&mut SceneLighting>,
) -> Result<&'a [MeshQuad], KernelError> {
    validate_view(view)?;
    if crate::greedy::can_uniform_skip(view) {
        return Ok(&[]);
    }
    if let Some(cache) = previous {
        cache.update(view, scratch)?;
    } else {
        crate::light::build_scene_light(view, scratch)?;
    }
    mesh_lit(view, scratch)
}

fn mesh_lit<'a>(
    view: &MeshView<'_>,
    scratch: &'a mut MeshScratch,
) -> Result<&'a [MeshQuad], KernelError> {
    let MeshScratch {
        levels,
        queue,
        stage,
    } = scratch;
    let light = crate::light::LightScratch::new(&mut levels[..], &mut queue[..]);
    let mut staged = crate::greedy::MeshStage::new(&mut stage[..]);
    crate::greedy::mesh_typed(view, &light, &mut staged)?;
    Ok(staged.output())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::typed_cell_index;
    use crate::native::contracts::{MeshModel, MeshRegistry, MeshRegistryEntry};

    fn entry(id: u16, opaque: bool, material: u16, model: MeshModel) -> MeshRegistryEntry {
        MeshRegistryEntry {
            id,
            opaque,
            emission: 0,
            material: [material; 6],
            fluid_height: 0,
            light_attenuation: 0,
            block_top_raw: 0,
            model,
        }
    }

    #[test]
    fn enclosed_uniform_solid_skips_lighting_while_single_air_neighbor_meshes() {
        let registry = MeshRegistry::try_new(
            &[
                entry(0, false, 0, MeshModel::Default),
                entry(1, true, 1, MeshModel::Default),
                entry(2, true, 2, MeshModel::Default),
                entry(3, false, 31, MeshModel::Default),
                entry(4, false, 90, MeshModel::StandingTorch),
            ],
            &[0, 0, 1, 0, 0],
            0,
            1,
        )
        .unwrap();
        let mut blocks = Box::new([2_u16; 110_592]);
        let present = [true; 9];
        let heights = Box::new([[0_i16; 256]; 9]);
        fn make_view<'a>(
            blocks: &'a [u16; 110_592],
            present: &'a [bool; 9],
            heights: &'a [[i16; 256]; 9],
            section_origin_y: i32,
            registry: &'a MeshRegistry,
        ) -> MeshView<'a> {
            MeshView {
                blocks,
                heights_present: present,
                heights,
                section_origin_y,
                registry,
            }
        }
        let mut scratch = MeshScratch::try_new().unwrap();
        scratch.levels.fill(0x5a);
        let view = make_view(&blocks, &present, &heights, 0, &registry);
        assert_eq!(can_skip_meshing(&view), Ok(true));
        assert!(NativeMesh.stage(&view, &mut scratch).unwrap().is_empty());
        assert!(scratch.levels.iter().all(|&level| level == 0x5a));
        assert!(mesh_scene(&view, &mut scratch, None).unwrap().is_empty());
        assert!(scratch.levels.iter().all(|&level| level == 0x5a));

        let invalid = make_view(&blocks, &present, &heights, i32::MAX, &registry);
        assert_eq!(can_skip_meshing(&invalid), Err(KernelError::InvalidInput));
        assert_eq!(
            NativeMesh.stage(&invalid, &mut scratch),
            Err(KernelError::InvalidInput)
        );
        assert_eq!(
            mesh_scene(&invalid, &mut scratch, None),
            Err(KernelError::InvalidInput)
        );

        blocks[typed_cell_index(4, 16, 5).unwrap()] = 0;
        let exposed = make_view(&blocks, &present, &heights, 0, &registry);
        assert_eq!(can_skip_meshing(&exposed), Ok(false));
        let quads = NativeMesh.stage(&exposed, &mut scratch).unwrap();
        assert_eq!(quads.len(), 1);
        assert_eq!(
            (quads[0].x(), quads[0].y(), quads[0].z(), quads[0].face()),
            (4, 15, 5, 3)
        );
        let scene_quads = mesh_scene(&exposed, &mut scratch, None).unwrap();
        assert_eq!(scene_quads.len(), 1);

        for special in [3_u16, 4_u16] {
            blocks[13 * 4096..14 * 4096].fill(special);
            let special_view = make_view(&blocks, &present, &heights, 0, &registry);
            assert_eq!(can_skip_meshing(&special_view), Ok(false));
        }
    }
}
