use crate::lod::{LodFace as ShellFace, sample_field_into, visit_lod_shell};
use crate::native::contracts::KernelError;
use crate::native::contracts::world::{LodFace, LodOp, LodQuad, LodRequest, LodScratch, LodStep};

/// Zero-sized native provider for bounded LOD shell generation.
///
/// Ownership: the provider is stateless and keeps no storage of its own.
/// Window samples and staged quads live in the caller-owned `LodScratch`, so a
/// warm caller reuses one allocation across every step size and tile; the only
/// per-call allocation is the claimed mask inside the shared walk. Quads are
/// staged first and only the used prefix is published into `dst` after the
/// exact required count is known, so a short destination never receives a
/// partial shell and surplus slots stay untouched.
pub struct NativeLod;

/// Maps the shell face onto the contract face at the typed boundary; the two
/// enums share discriminants but stay independent contracts.
fn map_face(face: ShellFace) -> LodFace {
    match face {
        ShellFace::Top => LodFace::Top,
        ShellFace::NegX => LodFace::NegX,
        ShellFace::PosX => LodFace::PosX,
        ShellFace::NegZ => LodFace::NegZ,
        ShellFace::PosZ => LodFace::PosZ,
    }
}

impl LodOp for NativeLod {
    fn build(
        &self,
        request: &LodRequest<'_>,
        scratch: &mut LodScratch,
        dst: &mut [LodQuad],
    ) -> Result<usize, KernelError> {
        super::copy_quads(self.stage(request, scratch)?, dst)
    }
}

impl NativeLod {
    /// Borrows the complete shell. The tile and its sampling border must fit in i32.
    pub fn stage<'a>(
        &self,
        request: &LodRequest<'_>,
        scratch: &'a mut LodScratch,
    ) -> Result<&'a [LodQuad], KernelError> {
        for tile in request.tile {
            let base = tile.checked_mul(64).ok_or(KernelError::InvalidInput)?;
            base.checked_add(64).ok_or(KernelError::InvalidInput)?;
            base.checked_sub(8).ok_or(KernelError::InvalidInput)?;
        }
        let legacy = request.params.as_legacy();
        let step = match request.step {
            LodStep::Two => 2,
            LodStep::Four => 4,
            LodStep::Eight => 8,
        };
        let LodScratch { samples, stage } = scratch;
        let field = sample_field_into(&legacy, request.tile[0], request.tile[1], step, samples);
        let mut len = 0usize;
        visit_lod_shell(&field, legacy.materials.air, |quad| {
            stage[len] = LodQuad {
                x: quad.x,
                z: quad.z,
                y: quad.y,
                w: quad.w,
                d: quad.d,
                face: map_face(quad.face),
                material: quad.material,
                shade: quad.shade,
            };
            len += 1;
            true
        });
        Ok(&stage[..len])
    }
}
