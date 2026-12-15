//! Typed native mesh/light provider surface.
//!
//! This module owns the validated registry constructor, the typed light build
//! and the staged geometry provider for the mesh/light lane. The borrowed
//! section view and the reusable scratch are the frozen contract types
//! ([`MeshView`] and [`MeshScratch`]); geometry is emitted by the shared
//! `greedy` core into the scratch's fixed quad stage and published only after
//! the complete stream and its exact count are known.
//!
//! Validation order is fixed: a typed registry is fully validated before any
//! light or geometry work, and the light entry re-validates the view's registry
//! so an externally constructed view can never reach the solver with a table
//! the byte lane would have rejected.

mod incremental;
pub use incremental::SceneLighting;

use crate::native::contracts::KernelError;
use crate::native::contracts::mesh::{
    MeshOp, MeshQuad, MeshRegistry, MeshRegistryEntry, MeshScratch, MeshView,
};

/// Builds a fully validated typed registry snapshot.
///
/// `MeshRegistry::try_new` owns the frozen structural contract (entry count,
/// strict id order and visibility word count). The shared semantic pass in
/// `crate::input` then closes the remaining ranges — light attenuation, short
/// block top height, fluid/short-block exclusivity and the sentinel rules — so
/// callers that hand the registry to the light lane are guaranteed the same
/// acceptance the byte parser grants.
pub fn try_new_registry(
    entries: &[MeshRegistryEntry],
    visibility: &[u64],
    air: u16,
    barrier: u16,
) -> Result<MeshRegistry, KernelError> {
    let registry = MeshRegistry::try_new(entries, visibility, air, barrier)?;
    crate::input::validate_typed_registry(&registry)?;
    Ok(registry)
}

/// Builds sky and block light for one typed section view into `scratch`.
///
/// The registry embedded in the view is validated first, including for an
/// all-air section, so a semantically invalid table fails before the solver
/// reads any block. On success the scratch owns the complete level volume and
/// an empty queue; reusing the same scratch for another view resets both before
/// that build. A rejected call may leave partial levels in the scratch but
/// publishes no light result. Present height columns require a representable
/// origin-relative sample window; absent columns never use that arithmetic.
pub fn build_light(view: &MeshView<'_>, scratch: &mut MeshScratch) -> Result<(), KernelError> {
    validate_view(view)?;
    crate::light::build_light_view(view, scratch)
}

fn validate_view(view: &MeshView<'_>) -> Result<(), KernelError> {
    crate::input::validate_typed_registry(view.registry)?;
    // Native callers receive a typed rejection before the shared solver adds
    // neighborhood offsets. The transitional ABI retains its own admission.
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
    if !center_is_air(view) {
        return Ok(false);
    }
    validate_view(view)?;
    Ok(true)
}

fn center_is_air(view: &MeshView<'_>) -> bool {
    // The center is section 13 of the 3x3x3 neighborhood.
    view.blocks[13 * 4096..14 * 4096]
        .iter()
        .all(|&block| block == view.registry.air())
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
    if center_is_air(view) {
        return Ok(&[]);
    }
    let access = crate::greedy::TypedMeshAccess::new(view);
    let MeshScratch {
        levels,
        queue,
        stage,
    } = scratch;
    let light = crate::light::LightScratch::new(&mut levels[..], &mut queue[..]);
    let mut staged = crate::greedy::MeshStage::new(&mut stage[..]);
    crate::greedy::mesh_geometry(&access, &light, &mut staged)?;
    Ok(staged.output())
}
