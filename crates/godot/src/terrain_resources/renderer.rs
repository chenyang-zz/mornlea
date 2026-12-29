use super::*;

impl TerrainRenderer {
    pub(crate) fn new(
        backend: Box<dyn RenderBackend>,
        scenario: Rid,
        materials: TerrainMaterials,
    ) -> Self {
        Self {
            backend,
            scenario,
            materials,
            sections: BTreeMap::new(),
            surfaces: 0,
        }
    }

    pub(crate) fn upsert_section(
        &mut self,
        id: SectionId,
        geometry: &SectionGeometry,
    ) -> Result<(), u32> {
        if id.revision == 0 {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        validate_geometry(geometry)?;
        let coord = SectionCoord::of(id);
        if let Some(entry) = self.sections.get(&coord)
            && id.revision <= entry.revision
        {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        let new_entry = self.build_section(&coord, id.revision, geometry)?;
        self.surfaces += new_entry.surfaces;
        if let Some(old) = self.sections.insert(coord, new_entry) {
            self.surfaces -= old.surfaces;
            self.free_section(&old);
        }
        Ok(())
    }

    pub(crate) fn contains_section(&self, coord: SectionCoord) -> bool {
        self.sections.contains_key(&coord)
    }

    pub(crate) fn drop_section(&mut self, id: SectionId) -> Result<(), u32> {
        if id.revision == 0 {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        let coord = SectionCoord::of(id);
        if let Some(entry) = self.sections.get(&coord)
            && id.revision <= entry.revision
        {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        if let Some(entry) = self.sections.remove(&coord) {
            self.surfaces -= entry.surfaces;
            self.free_section(&entry);
        }
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        for entry in std::mem::take(&mut self.sections).into_values() {
            self.free_section(&entry);
        }
        self.surfaces = 0;
    }

    pub(crate) fn is_software(&self) -> bool {
        self.backend.is_software()
    }

    #[cfg(test)]
    pub(crate) fn set_daylight(&self, daylight: f32) {
        self.backend.set_daylight(daylight);
    }

    pub(crate) fn set_atmosphere(&self, atmosphere: SkyAtmosphere) {
        self.backend.set_atmosphere(atmosphere);
    }

    #[cfg(test)]
    pub(crate) fn set_sky_light_floor(&self, sky_light_floor: f32) {
        self.backend.set_sky_light_floor(sky_light_floor);
    }

    pub(crate) fn upsert_far_tile(&self, key: FarTileKey, origin: [f32; 3], quads: &[FarQuad]) {
        self.backend.upsert_far_tile(key, origin, quads);
    }

    pub(crate) fn remove_far_tile(&self, key: FarTileKey) {
        self.backend.remove_far_tile(key);
    }

    pub(crate) fn clear_far_tiles(&self) {
        self.backend.clear_far_tiles();
    }

    #[cfg(test)]
    pub(crate) fn sections_in_dimension(&self, dimension: u32) -> Vec<SectionCoord> {
        self.sections_in_dimension_iter(dimension).collect()
    }

    pub(crate) fn sections_in_dimension_iter(
        &self,
        dimension: u32,
    ) -> impl Iterator<Item = SectionCoord> + '_ {
        let first = SectionCoord {
            dimension,
            x: i32::MIN,
            y: i32::MIN,
            z: i32::MIN,
        };
        let last = SectionCoord {
            dimension,
            x: i32::MAX,
            y: i32::MAX,
            z: i32::MAX,
        };
        self.sections.range(first..=last).map(|(coord, _)| *coord)
    }

    #[cfg(test)]
    pub(crate) fn section_summaries(&self) -> Vec<SectionSummary> {
        self.sections
            .iter()
            .map(|(coord, entry)| SectionSummary {
                coord: *coord,
                revision: entry.revision,
                surfaces: entry.surfaces,
            })
            .collect()
    }

    pub(crate) fn reclaim_section(&mut self, coord: SectionCoord) -> bool {
        if let Some(entry) = self.sections.remove(&coord) {
            self.surfaces -= entry.surfaces;
            self.free_section(&entry);
            true
        } else {
            false
        }
    }

    pub(crate) fn facts(&self) -> RendererFacts {
        RendererFacts {
            sections: self.sections.len(),
            surfaces: self.surfaces,
        }
    }

    fn build_section(
        &self,
        coord: &SectionCoord,
        revision: u64,
        geometry: &SectionGeometry,
    ) -> Result<SectionEntry, u32> {
        let mesh = self.backend.mesh_create()?;
        let built = match self.submit_surfaces(mesh, geometry) {
            Ok(surfaces) => {
                match self
                    .backend
                    .instance_create(mesh, self.scenario, section_transform(coord))
                {
                    Ok(instance) => Ok(SectionEntry {
                        revision,
                        mesh,
                        instance,
                        surfaces,
                    }),
                    Err(word) => Err(word),
                }
            }
            Err(word) => Err(word),
        };
        match built {
            Ok(entry) => Ok(entry),
            Err(word) => {
                self.backend.free_rid(mesh);
                Err(word)
            }
        }
    }

    fn submit_surfaces(&self, mesh: Rid, geometry: &SectionGeometry) -> Result<usize, u32> {
        let mut submitted = 0;
        for (surface, material) in self.surface_plan(geometry) {
            self.backend.mesh_add_surface(mesh, surface, material)?;
            submitted += 1;
        }
        Ok(submitted)
    }

    fn surface_plan<'a>(
        &'a self,
        geometry: &'a crate::quad_decode::SectionGeometry,
    ) -> impl Iterator<Item = (&'a SurfaceGeometry, Rid)> {
        let classes = [
            (&geometry.opaque, self.materials.opaque),
            (&geometry.cutout, self.materials.cutout),
            (&geometry.water, self.materials.water),
        ];
        classes
            .into_iter()
            .filter(|(surface, _)| !surface.vertices.is_empty())
    }

    fn free_section(&self, entry: &SectionEntry) {
        self.backend.free_rid(entry.instance);
        self.backend.free_rid(entry.mesh);
    }
}

impl Drop for TerrainRenderer {
    fn drop(&mut self) {
        self.reset();
    }
}
