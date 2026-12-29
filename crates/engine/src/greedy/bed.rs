use crate::light::LightScratch;
use crate::quad::{Face, Quad};

use super::QuadStage;
use super::table::GreedyTable;

pub(crate) const BED_TOP_RAW: u8 = 8;

#[cfg(test)]
pub(crate) const BED_QUADS_PER_CELL: usize = 5;

pub(super) fn emit_bed_row<S: QuadStage>(
    table: &GreedyTable,
    light: &LightScratch<'_>,
    row: u16,
    cell: [usize; 3],
    stage: &mut S,
) -> Result<(), S::Error> {
    let materials = table.material[usize::from(row)];
    let light_above = light.at(cell[0] as i32, cell[1] as i32 + 1, cell[2] as i32);
    let top_raw = BED_TOP_RAW;
    let sides: [(Face, u16, [u8; 4]); 4] = [
        (Face::NegX, materials[0], [0, top_raw, top_raw, 0]),
        (Face::PosX, materials[1], [0, top_raw, top_raw, 0]),
        (Face::NegZ, materials[4], [0, 0, top_raw, top_raw]),
        (Face::PosZ, materials[5], [0, 0, top_raw, top_raw]),
    ];
    for (face, material, corners) in sides {
        stage.push(Quad {
            x: cell[0] as u8,
            y: cell[1] as u8,
            z: cell[2] as u8,
            w: 1,
            h: 1,
            face,
            material,
            ao: 0xff,
            light: light_above,
            corners,
            back: false,
        })?;
    }
    stage.push(Quad {
        x: cell[0] as u8,
        y: cell[1] as u8,
        z: cell[2] as u8,
        w: 1,
        h: 1,
        face: Face::PosY,
        material: materials[3],
        ao: 0xff,
        light: light_above,
        corners: [top_raw; 4],
        back: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{BED_QUADS_PER_CELL, BED_TOP_RAW, emit_bed_row};
    use crate::greedy::table::GreedyTable;
    use crate::input::MeshInput;
    use crate::light::{LIGHT_VOLUME, LightScratch};
    use crate::quad::{Face, Quad};

    use super::super::support_tests::{ENTRY_BYTES, REGISTRY_OFFSET};

    const ENTRIES: usize = 3;
    const BED_ID: u16 = 76;
    const BED_TOP_MATERIAL: u16 = 700;
    const BED_SIDE_MATERIAL: u16 = 91;

    fn bed_input() -> MeshInput<'static> {
        let words_per_row = 1;
        let mut bytes =
            vec![0; REGISTRY_OFFSET + ENTRIES * ENTRY_BYTES + ENTRIES * words_per_row * 8];
        bytes[0..4].copy_from_slice(b"MGM1");
        bytes[8..10].copy_from_slice(&(ENTRIES as u16).to_le_bytes());
        bytes[10..12].copy_from_slice(&(words_per_row as u16).to_le_bytes());
        bytes[12..14].copy_from_slice(&0_u16.to_le_bytes());
        bytes[14..16].copy_from_slice(&1_u16.to_le_bytes());
        let mut write_entry = |index: usize, id: u16, opaque: bool, model: u8| {
            let entry = REGISTRY_OFFSET + index * ENTRY_BYTES;
            bytes[entry..entry + 2].copy_from_slice(&id.to_le_bytes());
            bytes[entry + 2] = u8::from(opaque);
            for face in 0..6 {
                let material = if face == 3 {
                    BED_TOP_MATERIAL
                } else {
                    BED_SIDE_MATERIAL
                };
                bytes[entry + 4 + face * 2..entry + 6 + face * 2]
                    .copy_from_slice(&material.to_le_bytes());
            }
            bytes[entry + 19] = model;
        };
        write_entry(0, 0, false, 0);
        write_entry(1, 1, true, 0);
        write_entry(2, BED_ID, false, 6);
        let cell = 16 + (13 * 4096 + ((8 << 8) | (8 << 4) | 8)) * 2;
        bytes[cell..cell + 2].copy_from_slice(&BED_ID.to_le_bytes());
        MeshInput::parse(Box::leak(bytes.into_boxed_slice())).unwrap()
    }

    #[test]
    fn bed_cell_emits_half_height_slab_quads() {
        let input = bed_input();
        let table = GreedyTable::from_mesh_input(&input);
        let row = table.row_of(BED_ID);
        let light = LightScratch::new(
            Box::leak(vec![0; LIGHT_VOLUME].into_boxed_slice()),
            Box::leak(vec![0; LIGHT_VOLUME].into_boxed_slice()),
        );
        let mut output = vec![0_u64; 6 * 4096];
        let count = {
            let mut stage = super::super::PackedStage {
                output: &mut output,
                written: 0,
            };
            emit_bed_row(&table, &light, row, [8, 8, 8], &mut stage).unwrap();
            stage.written
        };
        assert_eq!(count, BED_QUADS_PER_CELL);

        let quads: Vec<Quad> = output[..count].iter().copied().map(Quad::unpack).collect();
        let top = BED_TOP_RAW;
        let want = [
            (Face::NegX, BED_SIDE_MATERIAL, [0, top, top, 0]),
            (Face::PosX, BED_SIDE_MATERIAL, [0, top, top, 0]),
            (Face::NegZ, BED_SIDE_MATERIAL, [0, 0, top, top]),
            (Face::PosZ, BED_SIDE_MATERIAL, [0, 0, top, top]),
            (Face::PosY, BED_TOP_MATERIAL, [top, top, top, top]),
        ];
        for (quad, (face, material, corners)) in quads.iter().zip(want.iter()) {
            assert_eq!(quad.face, *face);
            assert_eq!(quad.corners, *corners);
            assert_eq!((quad.w, quad.h), (1, 1));
            assert!(!quad.back);
            assert_eq!(quad.material, *material);
            assert_eq!(quad.ao, 0xff);
            assert_eq!((quad.x, quad.y, quad.z), (8, 8, 8));
        }
    }
}
