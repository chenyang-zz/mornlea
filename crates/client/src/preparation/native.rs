use super::{PreparationPayload, PreparedGeometry, PreparedResourceKey};
use crate::ClientError;
use engine::native::contracts::{KernelError, LodQuad, LodScratch, MeshQuad, MeshScratch};
use engine::native::lod::NativeLod;
use engine::native::mesh::{NativeMesh, SceneLighting, can_skip_meshing, mesh_scene};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct NativePreparation {
    near: Option<MeshScratch>,
    far: Option<LodScratch>,
    history: VecDeque<(PreparedResourceKey, SceneLighting)>,
}

pub(super) const NEAR_SCRATCH_BYTES: usize = 110592 * 5 + 40960 * std::mem::size_of::<MeshQuad>();
pub(super) const NEAR_DESTINATION: usize =
    PreparedGeometry::MAX_SECTION_QUADS * size_of::<MeshQuad>() + 1;
const HISTORY_SLOTS: usize = 16;
const CACHE_BYTES: usize =
    HISTORY_SLOTS * (size_of::<(PreparedResourceKey, SceneLighting)>() + SceneLighting::MAX_BYTES);
pub(super) const STREAMING_SCRATCH_BYTES: usize = NEAR_SCRATCH_BYTES + CACHE_BYTES;
const FAR_SCRATCH_BYTES: usize =
    1156 * std::mem::size_of::<[i32; 2]>() + 3136 * std::mem::size_of::<LodQuad>();

fn kernel_error(error: KernelError) -> ClientError {
    match error {
        KernelError::Allocation
        | KernelError::OutputTooSmall { .. }
        | KernelError::ScratchTooSmall { .. }
        | KernelError::QueueOverflow => ClientError::Capacity,
        KernelError::OutputInvariant => ClientError::Internal,
        _ => ClientError::InvalidInput,
    }
}

impl NativePreparation {
    pub(super) fn new_streaming() -> Self {
        Self::default()
    }

    pub(super) fn release_far_scratch(&mut self) {
        self.far = None;
    }

    pub(super) fn bytes(&self) -> usize {
        usize::from(self.near.is_some()) * NEAR_SCRATCH_BYTES
            + usize::from(self.far.is_some()) * FAR_SCRATCH_BYTES
            + usize::from(!self.history.is_empty()) * CACHE_BYTES
    }

    pub(super) fn near_scratch_needed(&self) -> usize {
        usize::from(self.near.is_none()) * NEAR_SCRATCH_BYTES
    }

    pub(super) fn build(
        &mut self,
        payload: &PreparationPayload,
        available: usize,
    ) -> Result<PreparedGeometry, ClientError> {
        self.prepare(payload, available, None)
    }

    pub(super) fn build_streaming(
        &mut self,
        key: &PreparedResourceKey,
        payload: &PreparationPayload,
        available: usize,
    ) -> Result<PreparedGeometry, ClientError> {
        self.prepare(payload, available, Some(key))
    }

    fn prepare(
        &mut self,
        payload: &PreparationPayload,
        available: usize,
        scene: Option<&PreparedResourceKey>,
    ) -> Result<PreparedGeometry, ClientError> {
        let (scratch, destination) = match payload {
            PreparationPayload::Near(_) => (self.near_scratch_needed(), NEAR_DESTINATION),
            PreparationPayload::Far(_) => (
                if self.far.is_none() {
                    FAR_SCRATCH_BYTES
                } else {
                    0
                },
                PreparedGeometry::MAX_LOD_QUADS * std::mem::size_of::<LodQuad>() + 1,
            ),
        };
        let peak = self
            .bytes()
            .checked_add(scratch)
            .and_then(|bytes| bytes.checked_add(destination))
            .ok_or(ClientError::Capacity)?;
        if peak > available {
            return Err(ClientError::Capacity);
        }
        match payload {
            PreparationPayload::Near(view) => {
                if self.near.is_none() {
                    self.near = Some(MeshScratch::try_new().map_err(kernel_error)?);
                }
                let view = view.as_mesh_view();
                if can_skip_meshing(&view).map_err(kernel_error)? {
                    return PreparedGeometry::try_new(PreparedGeometry::Near(Vec::new()));
                }
                let scratch = self.near.as_mut().expect("initialized scratch");
                let quads = if let Some(key) = scene {
                    let cache = if !self.history.is_empty() || available - peak >= CACHE_BYTES {
                        Some(section_history(&mut self.history, key)?)
                    } else {
                        None
                    };
                    mesh_scene(&view, scratch, cache)
                } else {
                    NativeMesh.stage(&view, scratch)
                }
                .map_err(kernel_error)?;
                if quads.len() > PreparedGeometry::MAX_SECTION_QUADS {
                    return Err(ClientError::Capacity);
                }
                Ok(PreparedGeometry::Near(quads.to_vec()))
            }
            PreparationPayload::Far(request) => {
                if self.far.is_none() {
                    self.far = Some(LodScratch::try_new().map_err(kernel_error)?);
                }
                let quads = NativeLod
                    .stage(
                        &request.as_lod_request(),
                        self.far.as_mut().expect("initialized scratch"),
                    )
                    .map_err(kernel_error)?;
                PreparedGeometry::try_new(PreparedGeometry::Far(quads.to_vec()))
            }
        }
    }
}

fn section_history<'a>(
    history: &'a mut VecDeque<(PreparedResourceKey, SceneLighting)>,
    key: &PreparedResourceKey,
) -> Result<&'a mut SceneLighting, ClientError> {
    if history.is_empty() {
        history
            .try_reserve_exact(HISTORY_SLOTS)
            .map_err(|_| ClientError::Capacity)?;
    }
    let previous = history.iter().position(|(old, _)| {
        old.epoch() == key.epoch() && old.dimension() == key.dimension() && old.key() == key.key()
    });
    let lighting = if let Some(index) = previous {
        history.remove(index).expect("retained section").1
    } else if history.len() == HISTORY_SLOTS {
        let (_, mut oldest) = history.pop_front().expect("full history");
        oldest.invalidate();
        oldest
    } else {
        SceneLighting::default()
    };
    history.push_back((*key, lighting));
    Ok(&mut history.back_mut().expect("inserted section").1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preparation::{
        ChunkPos, Dimension, OwnedMeshView, SectionKey, SessionEpoch, TerrainKey,
    };

    fn key(x: i32, generation: u64) -> PreparedResourceKey {
        PreparedResourceKey::try_new(
            SessionEpoch::try_new(1).unwrap(),
            Dimension::OVERWORLD,
            TerrainKey::Section(SectionKey::try_new(ChunkPos::new(x, 0), 4).unwrap()),
            generation,
            1,
            generation,
        )
        .unwrap()
    }

    #[test]
    fn oversized_scene_is_rejected_before_retaining_geometry() {
        use engine::native::contracts::{MeshModel, MeshRegistry};
        let registry = crate::runtime_data::mesh_registry().unwrap();
        let mut entries = registry.entries().to_vec();
        let stone = entries.iter_mut().find(|e| e.id == 2).unwrap();
        stone.opaque = false;
        stone.model = MeshModel::StandingTorch;
        stone.material = [31; 6];
        let ranges: Vec<(u32, u8)> = (0..registry.entries().len())
            .scan(0u32, |offset, row| {
                let len = registry.sub_boxes(row as u16).len();
                let start = *offset;
                *offset += len as u32;
                Some((start, len as u8))
            })
            .collect();
        let sub_boxes: Vec<_> = (0..registry.entries().len())
            .flat_map(|row| registry.sub_boxes(row as u16).iter().copied())
            .collect();
        let registry = MeshRegistry::try_new_with_boxes(
            &entries,
            registry.visibility(),
            &sub_boxes,
            &ranges,
            registry.air(),
            registry.barrier(),
        )
        .unwrap();
        let payload = PreparationPayload::Near(
            OwnedMeshView::try_new(
                vec![2; 110592].into_boxed_slice().try_into().unwrap(),
                [false; 9],
                Box::new([[0; 256]; 9]),
                0,
                registry.into(),
            )
            .unwrap(),
        );
        let mut worker = NativePreparation::new_streaming();
        assert_eq!(
            worker.build_streaming(&key(0, 1), &payload, usize::MAX),
            Err(ClientError::Capacity)
        );
    }

    #[test]
    fn retained_edits_match_full_fallback_at_both_capacity_limits() {
        let mut worker = NativePreparation::new_streaming();
        let mut serial = NativePreparation::new_streaming();
        let dst = PreparedGeometry::MAX_SECTION_QUADS * size_of::<MeshQuad>() + 1;
        println!(
            "near={NEAR_SCRATCH_BYTES} cache={CACHE_BYTES} total={STREAMING_SCRATCH_BYTES} slot={} dst={dst}",
            CACHE_BYTES / HISTORY_SLOTS
        );
        let registry = crate::runtime_data::mesh_registry().unwrap();
        for (generation, id) in [(1, 0), (2, 71), (3, 0)] {
            let mut blocks: Box<[u16; 110592]> =
                vec![0; 110592].into_boxed_slice().try_into().unwrap();
            blocks[13 * 4096 + 8 * 16 + 8] = 2;
            blocks[13 * 4096 + 256 + 8 * 16 + 8] = id;
            let payload = PreparationPayload::Near(
                OwnedMeshView::try_new(
                    blocks,
                    [true; 9],
                    Box::new([[0; 256]; 9]),
                    0,
                    registry.clone(),
                )
                .unwrap(),
            );
            let k = key(0, generation);
            assert_eq!(
                serial.build_streaming(&k, &payload, NEAR_SCRATCH_BYTES + dst - 1),
                Err(ClientError::Capacity)
            );
            let full = serial
                .build_streaming(&k, &payload, NEAR_SCRATCH_BYTES + dst)
                .unwrap();
            assert_eq!(serial.bytes(), NEAR_SCRATCH_BYTES);
            let result = worker
                .build_streaming(&k, &payload, STREAMING_SCRATCH_BYTES + dst)
                .unwrap();
            assert_eq!(result, full);
            assert_eq!(worker.bytes(), STREAMING_SCRATCH_BYTES);
            assert_eq!(worker.history.len(), 1);
            assert_eq!(worker.history[0].0, k);
        }
        for x in 1..=HISTORY_SLOTS {
            section_history(&mut worker.history, &key(x as i32, 1)).unwrap();
        }
        assert_eq!(worker.history.len(), HISTORY_SLOTS);
        assert_eq!(worker.history.front().unwrap().0, key(1, 1));
        assert_eq!(worker.bytes(), STREAMING_SCRATCH_BYTES);
    }
}
