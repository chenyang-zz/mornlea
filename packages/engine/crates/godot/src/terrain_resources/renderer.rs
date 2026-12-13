use super::*;

impl TerrainRenderer {
    /// Assemble the table over one backend, the borrowed scenario RID,
    /// and the three borrowed per-surface-class material RIDs.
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

    /// Replace one whole section at `id.revision`.
    ///
    /// Rejection domain (no backend call, no state change): zero
    /// revision, a revision less than or equal to the stored one, or a
    /// geometry the table refuses — no non-empty surface class at all
    /// (removing a section is a drop, the presentation payload rule), a
    /// non-empty surface without indices, or a surface above the frozen
    /// per-section vertex bound.
    ///
    /// Success path: every surface of the new mesh is submitted, the
    /// instance registration attaches the finished mesh to the scenario,
    /// and only then is the old section freed — the old and new meshes
    /// coexist during the swap so a failure can never leave a hole.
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

    /// Drop one whole section at `id.revision`, freeing its RIDs exactly
    /// once. A drop of a section the table does not hold is a successful
    /// no-op; a drop at a revision less than or equal to the stored one
    /// (and a zero revision) is refused without any backend call.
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

    /// Session reset: free every held section in section-coordinate order
    /// (instance before mesh within each section), leaving an empty
    /// table that accepts fresh upserts.
    pub(crate) fn reset(&mut self) {
        for entry in std::mem::take(&mut self.sections).into_values() {
            self.free_section(&entry);
        }
        self.surfaces = 0;
    }

    /// The held section coordinates of one dimension, in coordinate
    /// order. Cheap by construction: a filtered walk of the ordered map.
    /// The budget stage consumes the iterator form in production; this
    /// snapshot form serves the tests that pin exact coordinate sets.
    #[cfg(test)]
    pub(crate) fn sections_in_dimension(&self, dimension: u32) -> Vec<SectionCoord> {
        self.sections
            .keys()
            .filter(|coord| coord.dimension == dimension)
            .copied()
            .collect()
    }

    /// The held section coordinates of one dimension, in coordinate order,
    /// without building a snapshot. The per-frame budget stage consumes
    /// this for out-of-view reclamation: a `BTreeMap::range` prefix over
    /// the dimension keeps the per-frame walk allocation-free and linear in
    /// held sections, so per-frame consumption is never quadratic and never
    /// copies the whole table into a throwaway `Vec`.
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

    /// The structural identity of one live section for the bridge's summary
    /// surface: the coordinate, the recorded presentation revision, and how
    /// many non-empty surface classes the section's mesh carries.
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

    /// Owner-side reclamation: free one held section by coordinate alone,
    /// with no revision arbitration, and report whether a section was
    /// freed. Producer operations go through [`TerrainRenderer::upsert_section`]
    /// and [`TerrainRenderer::drop_section`] with revision discipline;
    /// reclamation is the table owner reclaiming its own resources — the
    /// same ownership action [`TerrainRenderer::reset`] performs on every
    /// section at once — so no producer revision exists to compare and
    /// none is consulted. Removing an absent section is a no-op returning
    /// `false`.
    pub(crate) fn reclaim_section(&mut self, coord: SectionCoord) -> bool {
        if let Some(entry) = self.sections.remove(&coord) {
            self.surfaces -= entry.surfaces;
            self.free_section(&entry);
            true
        } else {
            false
        }
    }

    /// The pilot-report accounting snapshot.
    pub(crate) fn facts(&self) -> RendererFacts {
        RendererFacts {
            sections: self.sections.len(),
            surfaces: self.surfaces,
        }
    }

    /// Build one complete section entry without touching live state: the
    /// mesh is created and fully surfaced, the instance registration (the
    /// only step that makes anything visible) runs last, and on any
    /// failure the partially built new mesh is freed while the caller's
    /// old section stays untouched.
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
            // Preservation of old resources on failure: only the new mesh
            // (with however many surfaces landed inside it) is freed, and
            // no revision is recorded for the failed attempt.
            Err(word) => {
                self.backend.free_rid(mesh);
                Err(word)
            }
        }
    }

    /// Submit every non-empty surface class in stable order and report
    /// how many surfaces the mesh carries.
    fn submit_surfaces(&self, mesh: Rid, geometry: &SectionGeometry) -> Result<usize, u32> {
        let mut submitted = 0;
        for (surface, material) in self.surface_plan(geometry) {
            self.backend.mesh_add_surface(mesh, surface, material)?;
            submitted += 1;
        }
        Ok(submitted)
    }

    /// The non-empty surface classes with their material RIDs, in the
    /// stable opaque/cutout/water order.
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

    /// Free one section's RIDs exactly once, instance before mesh: the
    /// instance detaches from the scenario before the mesh it draws goes
    /// away, and the deterministic order is what the scripted free
    /// history asserts.
    fn free_section(&self, entry: &SectionEntry) {
        self.backend.free_rid(entry.instance);
        self.backend.free_rid(entry.mesh);
    }
}

impl Drop for TerrainRenderer {
    /// Drop is `reset`: an owner that forgets explicit teardown still
    /// frees every table-owned RID before the backend is dropped, so no
    /// mesh or instance outlives the table into engine shutdown.
    fn drop(&mut self) {
        self.reset();
    }
}
