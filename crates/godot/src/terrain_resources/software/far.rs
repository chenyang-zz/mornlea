#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SoftwareFarQuad {
    pub(crate) corners: [[f32; 3]; 4],
    pub(crate) shade: f32,
    pub(crate) atlas_layer: Option<u16>,
    pub(crate) fallback_linear_rgb: [f32; 3],
    pub(crate) cull_face: u8,
    pub(crate) block_light: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SoftwareFarTile {
    pub(crate) origin: [f32; 3],
    pub(crate) quads: Vec<SoftwareFarQuad>,
}

impl SoftwareFarTile {
    pub(crate) fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }
}

pub(super) struct PlacedFarTile {
    pub(super) origin: [f32; 3],
    pub(super) bounds: ([f32; 3], [f32; 3]),
    pub(super) quads: Vec<SoftwareFarQuad>,
}

impl PlacedFarTile {
    pub(super) fn from_tile(tile: SoftwareFarTile) -> Option<Self> {
        if tile.quads.is_empty() {
            return None;
        }
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for quad in &tile.quads {
            for corner in &quad.corners {
                for axis in 0..3 {
                    min[axis] = min[axis].min(corner[axis]);
                    max[axis] = max[axis].max(corner[axis]);
                }
            }
        }
        Some(Self {
            origin: tile.origin,
            bounds: (min, max),
            quads: tile.quads,
        })
    }

    pub(super) fn as_surface(&self) -> FarSurface<'_> {
        FarSurface {
            origin: self.origin,
            bounds: Some(self.bounds),
            quads: &self.quads,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FarSurface<'a> {
    pub(super) origin: [f32; 3],
    pub(super) bounds: Option<([f32; 3], [f32; 3])>,
    pub(super) quads: &'a [SoftwareFarQuad],
}
