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

/// Near chunks that can hide this tile's tops and cliff skirts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LodCoverage {
    covered: u16,
    neighbors: [u16; 4],
}

impl LodCoverage {
    /// Each mask uses bit `4 * z + x` in its own tile. Neighbors are ordered
    /// -X, +X, -Z, +Z. Only pairs of covered chunks across a shared edge
    /// affect a skirt, so changes elsewhere leave this cache key unchanged.
    pub fn new(covered: u16, neighbors: [u16; 4]) -> Self {
        let [west, east, north, south] = neighbors;
        Self {
            covered,
            neighbors: [
                west & ((covered & 0x1111) << 3),
                east & ((covered & 0x8888) >> 3),
                north & (covered << 12),
                south & (covered >> 12),
            ],
        }
    }

    pub fn covered(self) -> u16 {
        self.covered
    }

    /// No top or outer skirt can remain visible.
    pub fn enclosed(self) -> bool {
        self == Self::new(u16::MAX, [u16::MAX; 4])
    }

    fn exposed_skirt(self, quad: LodQuad) -> bool {
        match skirt_neighbor(quad) {
            Some(SkirtNeighbor::Local(bit)) => self.covered & bit == 0,
            Some(SkirtNeighbor::Across(side, bit)) => self.neighbors[side] & bit == 0,
            None => false,
        }
    }
}

enum SkirtNeighbor {
    Local(u16),
    Across(usize, u16),
}

fn skirt_neighbor(quad: LodQuad) -> Option<SkirtNeighbor> {
    let (x, z) = (quad.x.rem_euclid(64), quad.z.rem_euclid(64));
    let (x, z) = match quad.face {
        LodFace::Top => return None,
        LodFace::NegX => (x - 1, z),
        LodFace::PosX => (x + 1, z),
        LodFace::NegZ => (x, z - 1),
        LodFace::PosZ => (x, z + 1),
    };
    let bit = chunk_bit(x.div_euclid(16), z.div_euclid(16));
    Some(match (x, z) {
        (-1, _) => SkirtNeighbor::Across(0, bit),
        (64, _) => SkirtNeighbor::Across(1, bit),
        (_, -1) => SkirtNeighbor::Across(2, bit),
        (_, 64) => SkirtNeighbor::Across(3, bit),
        _ => SkirtNeighbor::Local(bit),
    })
}

/// Neighbor chunks needed to hide every outer skirt once the tile is covered.
/// The four masks use the order and coordinates of [`LodCoverage::new`].
pub fn boundary_edges(quads: &[LodQuad]) -> [u16; 4] {
    let mut edges = [0; 4];
    for &quad in quads {
        if let Some(SkirtNeighbor::Across(side, bit)) = skirt_neighbor(quad) {
            edges[side] |= bit;
        }
    }
    edges
}

fn chunk_bit(x: i32, z: i32) -> u16 {
    1 << (4 * z.rem_euclid(4) + x.rem_euclid(4))
}

/// Clips a native shell to the chunks still visible in its 4 x 4 tile.
/// Unaffected quads stay intact. Split tops emit in row order at their
/// original position in the stream. Each piece spans at least one sampling
/// window because every supported step divides the chunk width.
pub fn clipped_quads(
    quads: &[LodQuad],
    coverage: LodCoverage,
) -> impl Iterator<Item = LodQuad> + '_ {
    let hidden = move |(x, z)| coverage.covered & chunk_bit(x, z) != 0;
    quads.iter().copied().flat_map(move |quad| {
        let chunks = owning_chunks(quad);
        let touched = coverage.covered != 0 && chunks.clone().any(hidden);
        let whole = (!touched || coverage.exposed_skirt(quad)).then_some(quad);
        let pieces = (touched && quad.face == LodFace::Top)
            .then_some(chunks)
            .into_iter()
            .flatten()
            .filter_map(move |chunk| {
                if hidden(chunk) {
                    return None;
                }
                let (left, front) = (chunk.0 * 16, chunk.1 * 16);
                let x = quad.x.max(left);
                let z = quad.z.max(front);
                Some(LodQuad {
                    x,
                    z,
                    w: ((quad.x + i32::from(quad.w)).min(left + 16) - x) as u16,
                    d: ((quad.z + i32::from(quad.d)).min(front + 16) - z) as u16,
                    ..quad
                })
            });
        whole.into_iter().chain(pieces)
    })
}

fn owning_chunks(quad: LodQuad) -> impl Iterator<Item = (i32, i32)> + Clone {
    let (span_x, span_z) = if quad.face == LodFace::Top {
        (quad.w, quad.d)
    } else {
        (1, 1)
    };
    let axis =
        |start: i32, width| start.div_euclid(16)..=(start + i32::from(width) - 1).div_euclid(16);
    axis(quad.z, span_z).flat_map(move |z| axis(quad.x, span_x).map(move |x| (x, z)))
}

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
