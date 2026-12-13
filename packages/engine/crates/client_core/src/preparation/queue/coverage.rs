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

impl PreparationQueue {
    pub(super) fn release_geometry(&mut self, unit: RetainedUnit) -> u64 {
        let mut bytes = unit.view_bytes();
        if matches!(unit.geometry.as_ref(), PreparedGeometry::Near(_))
            || Arc::strong_count(&unit.geometry) == 1
            || !self
                .retained
                .iter()
                .any(|other| Arc::ptr_eq(&other.geometry, &unit.geometry))
        {
            bytes += geometry_allocation(&unit.geometry);
        }
        self.charge -= bytes;
        bytes as u64
    }

    pub(crate) fn near_surfaces(&self) -> impl Iterator<Item = (PreparedResourceKey, u32)> {
        self.retained.iter().filter_map(|unit| {
            (unit.surface_sections != 0 && unit.geometry.quads() != 0)
                .then_some((unit.key, unit.surface_sections))
        })
    }

    pub(crate) fn cutouts(&self) -> impl Iterator<Item = (PreparedResourceKey, u16)> {
        self.retained.iter().filter_map(|unit| {
            let (mask, _) = unit.cutout.as_ref()?;
            Some((unit.key, *mask))
        })
    }

    /// Reuse the sampled shell even when coverage shrinks. Keep a published
    /// view readable until commit. An unpublished candidate can reuse its slot.
    pub(crate) fn stage_cutout(
        &mut self,
        source: PreparedResourceKey,
        key: PreparedResourceKey,
        mask: u16,
        published: bool,
    ) -> Result<(), ClientError> {
        let held = self.pending.len() + self.completed.len() + self.retained.len();
        if published && held >= self.limits.preparation_results() {
            return Err(ClientError::Capacity);
        }
        let index = self
            .retained
            .iter()
            .position(|unit| unit.key == source)
            .ok_or(ClientError::InvalidInput)?;
        let unit = &self.retained[index];
        let PreparedGeometry::Far(quads) = unit.geometry.as_ref() else {
            return Err(ClientError::InvalidInput);
        };
        let cutout = if mask == 0 {
            None
        } else {
            let len = clipped_quads(quads, mask).count();
            if len > PreparedGeometry::MAX_LOD_QUADS
                || self
                    .charge()
                    .checked_add(1 + len * size_of::<LodQuad>())
                    .is_none_or(|total| total > self.limits.preparation_bytes())
            {
                return Err(ClientError::Capacity);
            }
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
        if published {
            self.retained.push_back(next);
        } else {
            self.charge -= unit.view_bytes();
            self.retained[index] = next;
        }
        self.bump_high_water(&key, true);
        Ok(())
    }
}
