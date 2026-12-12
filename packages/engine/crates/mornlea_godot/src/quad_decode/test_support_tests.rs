use super::{
    SHIFT_AO, SHIFT_CORNER2, SHIFT_CORNER3, SHIFT_FACE, SHIFT_H, SHIFT_LIGHT, SHIFT_MAT,
    SHIFT_PLANT_BACK, SHIFT_W, SHIFT_X, SHIFT_Y, SHIFT_Z,
};

/// Build one packed quad bit-exactly, mirroring `mesh.Quad.Pack` and the
/// engine's `Quad::pack`. Test-shared fixture in the `test_status_record`
/// style: the decode tests below and the mesh-prepare worker tests
/// construct raw words through it so the bit-layout knowledge is written
/// once, independent of the decode under test.
#[derive(Clone, Copy)]
pub(crate) struct TestQuad {
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) z: u8,
    pub(crate) w: u8,
    pub(crate) h: u8,
    pub(crate) corners: [u8; 4],
    pub(crate) back: bool,
    pub(crate) face: u8,
    pub(crate) material: u16,
    pub(crate) ao: u8,
    pub(crate) light: u8,
}

impl Default for TestQuad {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            w: 1,
            h: 1,
            corners: [0; 4],
            back: false,
            face: 3,
            material: 0,
            ao: 0,
            light: 0,
        }
    }
}

impl TestQuad {
    /// Pack with the producer's exact three-way layout: cross diagonals
    /// borrow bits 12..19 for the front/back flag, corner-height quads for
    /// corners 0 and 1, and merged quads store `w-1`/`h-1`.
    pub(crate) fn pack(self) -> u64 {
        let (low, high) = if self.face >= 6 {
            (u64::from(self.back) << SHIFT_PLANT_BACK, 0)
        } else if self.corners == [0; 4] {
            (
                u64::from(self.w - 1) << SHIFT_W | u64::from(self.h - 1) << SHIFT_H,
                0,
            )
        } else {
            (
                u64::from(self.corners[0]) << SHIFT_W | u64::from(self.corners[1]) << SHIFT_H,
                u64::from(self.corners[2]) << SHIFT_CORNER2
                    | u64::from(self.corners[3]) << SHIFT_CORNER3,
            )
        };
        u64::from(self.x) << SHIFT_X
            | u64::from(self.y) << SHIFT_Y
            | u64::from(self.z) << SHIFT_Z
            | low
            | u64::from(self.face) << SHIFT_FACE
            | u64::from(self.material) << SHIFT_MAT
            | u64::from(self.ao) << SHIFT_AO
            | u64::from(self.light) << SHIFT_LIGHT
            | high
    }
}
