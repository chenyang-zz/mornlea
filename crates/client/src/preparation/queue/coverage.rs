use super::*;
use engine::native::lod::clipped_quads;

pub(super) fn surface_sections(payload: &PreparationPayload) -> u32 {
    let PreparationPayload::Near(view) = payload else {
        return 0;
    };
    const CENTER: usize = 4;
    if !view.heights_present()[CENTER] {
        return 0;
    }
    let mut required = 0;
    for &height in &view.heights()[CENTER] {
        let section = (i32::from(height) - MIN_Y).div_euclid(16);
        if (0..i32::from(SectionKey::SECTIONS_PER_CHUNK)).contains(&section) {
            required |= 1 << section;
        }
    }
    required
}

impl RetainedUnit {
    pub(super) fn visible(&self) -> &Arc<PreparedGeometry> {
        self.cutout
            .as_ref()
            .map_or(&self.geometry, |(_, view)| view)
    }

    fn view_bytes(&self) -> usize {
        self.cutout
            .as_ref()
            .map_or(0, |(_, view)| geometry_allocation(view))
    }
}

impl RetainedSlot {
    pub(super) fn units(&self) -> impl Iterator<Item = &RetainedUnit> {
        std::iter::once(&self.current).chain(&self.proposed)
    }

    pub(super) fn bytes(&self) -> usize {
        let mut bytes = geometry_allocation(&self.current.geometry) + self.current.view_bytes();
        if let Some(next) = &self.proposed {
            bytes += next.view_bytes();
            if !Arc::ptr_eq(&self.current.geometry, &next.geometry) {
                bytes += geometry_allocation(&next.geometry);
            }
        }
        bytes
    }
}

impl PreparationQueue {
    pub(crate) fn replacement_source(
        &self,
        candidate: &PreparedResourceKey,
    ) -> Option<PreparedResourceKey> {
        self.retained.iter().find_map(|slot| {
            (slot.proposed.as_ref()?.key == *candidate).then_some(slot.current.key)
        })
    }

    /// Retiring the current key promotes its replacement. Forgetting the
    /// proposal instead leaves the previous frame intact.
    pub fn forget(&mut self, key: &PreparedResourceKey) -> Result<u64, ClientError> {
        let Some(index) = self
            .retained
            .iter()
            .position(|slot| slot.units().any(|u| u.key == *key))
        else {
            return Ok(0);
        };
        self.refresh.take_if(|(_, source)| source == key);
        let slot = &mut self.retained[index];
        let before = slot.bytes();
        let released = if let Some(next) = slot.proposed.take() {
            if slot.current.key == *key {
                slot.current = next;
            }
            before - slot.bytes()
        } else {
            self.retained.remove(index);
            before
        };
        self.charge -= released;
        self.prune_high_water(key);
        Ok(released as u64)
    }

    pub(crate) fn near_surfaces(&self) -> impl Iterator<Item = (PreparedResourceKey, u32)> {
        self.retained
            .iter()
            .flat_map(RetainedSlot::units)
            .filter_map(|unit| {
                (unit.surface_sections != 0 && unit.geometry.quads() != 0)
                    .then_some((unit.key, unit.surface_sections))
            })
    }

    pub(crate) fn cutouts(&self) -> impl Iterator<Item = (PreparedResourceKey, LodCoverage)> {
        self.retained
            .iter()
            .flat_map(RetainedSlot::units)
            .filter_map(|unit| {
                let (mask, _) = unit.cutout.as_ref()?;
                Some((unit.key, *mask))
            })
    }

    pub(crate) fn needs_boundary_shell(&self, key: PreparedResourceKey, mask: LodCoverage) -> bool {
        let coverage = if self.occupied_slots() < self.limits.preparation_results() {
            LodCoverage::new(u16::MAX, [0; 4])
        } else if mask.enclosed() {
            return false;
        } else {
            mask
        };
        clipped_quads(self.shell_quads(key), coverage)
            .next()
            .is_some()
    }

    fn shell_quads(&self, key: PreparedResourceKey) -> &[LodQuad] {
        let source = self
            .retained
            .iter()
            .flat_map(RetainedSlot::units)
            .find(|unit| unit.key == key);
        match source.map(|unit| unit.geometry.as_ref()) {
            Some(PreparedGeometry::Far(quads)) => quads,
            _ => &[],
        }
    }

    pub(crate) fn boundary_edges(&self, key: PreparedResourceKey) -> [u16; 4] {
        engine::native::lod::boundary_edges(self.shell_quads(key))
    }

    fn check_extra_bytes(&self, bytes: usize) -> Result<(), ClientError> {
        if self
            .charge()
            .checked_add(bytes)
            .is_none_or(|total| total > self.limits.preparation_bytes())
        {
            return Err(ClientError::Capacity);
        }
        Ok(())
    }

    pub(super) fn stage_shell(
        &mut self,
        source: PreparedResourceKey,
        key: PreparedResourceKey,
        geometry: PreparedGeometry,
    ) -> Result<(), ClientError> {
        if source.epoch() != key.epoch()
            || source.dimension() != key.dimension()
            || !matches!(source.key(), TerrainKey::Section(_))
            || !matches!(key.key(), TerrainKey::LodTile(_))
            || !matches!(geometry, PreparedGeometry::Far(_))
            || self.is_stale_delivery(&key)
        {
            return Err(ClientError::InvalidInput);
        }
        let geometry = PreparedGeometry::try_new(geometry)?;
        let bytes = geometry_allocation(&geometry);
        self.check_extra_bytes(bytes)?;
        let slot = self
            .retained
            .iter_mut()
            .find(|slot| slot.current.key == source)
            .ok_or(ClientError::InvalidInput)?;
        if slot.proposed.is_some() || self.refresh.is_some_and(|(_, reserved)| reserved == source) {
            return Err(ClientError::Capacity);
        }
        slot.proposed = Some(RetainedUnit {
            key,
            geometry: Arc::new(geometry),
            surface_sections: 0,
            cutout: None,
        });
        self.charge += bytes;
        self.bump_high_water(&key, true);
        Ok(())
    }

    pub(crate) fn stage_cutout(
        &mut self,
        source: PreparedResourceKey,
        key: PreparedResourceKey,
        mask: LodCoverage,
        state: CutoutSource,
    ) -> Result<(), ClientError> {
        if source.epoch() != key.epoch()
            || source.dimension() != key.dimension()
            || source.key() != key.key()
            || source == key
        {
            return Err(ClientError::InvalidInput);
        }
        let index = self
            .retained
            .iter()
            .position(|slot| slot.units().any(|u| u.key == source))
            .ok_or(ClientError::InvalidInput)?;
        let slot = &self.retained[index];
        let unit = match (&slot.proposed, &state) {
            (None, _) => &slot.current,
            (Some(next), CutoutSource::Candidate) if next.key == source => next,
            (Some(_), _) => return Err(ClientError::Capacity),
        };
        let PreparedGeometry::Far(quads) = unit.geometry.as_ref() else {
            return Err(ClientError::InvalidInput);
        };
        let cutout = if mask.covered() == 0 {
            None
        } else {
            let len = clipped_quads(quads, mask).count();
            if len > PreparedGeometry::MAX_LOD_QUADS {
                return Err(ClientError::Capacity);
            }
            self.check_extra_bytes(1 + len * size_of::<LodQuad>())?;
            let mut view = Vec::with_capacity(len);
            view.extend(clipped_quads(quads, mask));
            Some((mask, Arc::new(PreparedGeometry::Far(view))))
        };
        let next = RetainedUnit {
            key,
            geometry: Arc::clone(&unit.geometry),
            surface_sections: 0,
            cutout,
        };
        self.charge += next.view_bytes();
        match state {
            CutoutSource::Published => self.retained[index].proposed = Some(next),
            CutoutSource::Candidate => {
                self.charge -= unit.view_bytes();
                let slot = &mut self.retained[index];
                *slot.proposed.as_mut().unwrap_or(&mut slot.current) = next;
            }
        }
        self.bump_high_water(&key, true);
        Ok(())
    }
}

#[test]
fn replacing_a_near_slot_can_reclip_and_reverse_before_commit() {
    let epoch = SessionEpoch::try_new(1).unwrap();
    let key = |terrain, id| {
        PreparedResourceKey::try_new(epoch, Dimension::OVERWORLD, terrain, 1, 1, id).unwrap()
    };
    let section = SectionKey::try_new(ChunkPos::new(0, 0), 0).unwrap();
    let near = key(TerrainKey::Section(section), 1);
    let far = key(TerrainKey::LodTile(TilePos::new(0, 0)), 2);
    let clipped = key(*far.key(), 3);
    let view = OwnedMeshView::try_new(
        vec![0; 110592].into_boxed_slice().try_into().unwrap(),
        [false; 9],
        Box::new([[0; 256]; 9]),
        MIN_Y,
        crate::runtime_data::mesh_registry().unwrap(),
    )
    .unwrap();
    let mut queue = PreparationQueue::new(ClientLimits::try_new().unwrap());
    queue
        .try_submit(PreparationJob::try_new(near, PreparationPayload::Near(view)).unwrap())
        .unwrap();
    queue.work(ClientWorkBudget::try_new(0, 1).unwrap());
    queue.poll_ready().unwrap().outcome().as_ref().unwrap();
    let original = queue.prepared_resource(&near).unwrap();
    let baseline = queue.charge();
    let shell = || PreparedGeometry::Far(vec![LodQuad::default()]);
    let shell_bytes = 1 + size_of::<LodQuad>();

    for commit in [false, true] {
        queue.stage_shell(near, far, shell()).unwrap();
        assert_eq!(queue.charge(), baseline + shell_bytes);
        queue
            .stage_cutout(
                far,
                clipped,
                LodCoverage::new(1, [0; 4]),
                CutoutSource::Candidate,
            )
            .unwrap();
        assert_eq!(queue.charge(), baseline + shell_bytes + 1);
        assert!(queue.prepared_resource(&far).is_err());
        assert_eq!(queue.prepared_resource(&clipped).unwrap().quads(), 0);
        assert_eq!(queue.replacement_source(&clipped), Some(near));
        assert!(Arc::ptr_eq(
            &original,
            &queue.prepared_resource(&near).unwrap()
        ));
        assert_eq!(queue.retained_resources(), 1);
        if commit {
            assert_eq!(queue.forget(&near).unwrap(), 1);
            assert!(!queue.owns_key(&near));
            assert!(queue.owns_key(&clipped));
            assert_eq!(queue.replacement_source(&clipped), None);
        } else {
            assert_eq!(queue.forget(&clipped).unwrap(), (shell_bytes + 1) as u64);
            assert_eq!(queue.charge(), baseline);
            assert_eq!(queue.forget(&clipped).unwrap(), 0);
        }
    }
    let charged = queue.charge();
    assert_eq!(queue.invalidate(epoch).bytes_released(), charged as u64);
    assert_eq!(queue.charge(), 0);
}
