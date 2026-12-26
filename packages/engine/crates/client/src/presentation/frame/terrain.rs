use super::*;

impl TerrainRecord {
    /// Publishes a terrain record whose visibility tag must match the key
    /// tag: a near section is `Near`, a far tile is `Far`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_new(
        header: RecordHeader,
        dimension: domain::Dimension,
        key: TerrainKey,
        content_revision: u64,
        generation: u64,
        material: TerrainMaterial,
        visibility: TerrainVisibility,
        light: LightSummary,
        resource: Option<PreparedResourceKey>,
    ) -> Result<Self, ClientError> {
        let matches = matches!(
            (&key, &visibility),
            (TerrainKey::Section(_), TerrainVisibility::Near)
                | (TerrainKey::LodTile(_), TerrainVisibility::Far)
        );
        if !matches {
            return Err(ClientError::InvalidInput);
        }
        Ok(Self {
            header,
            dimension,
            key,
            content_revision,
            generation,
            material,
            visibility,
            light,
            resource,
        })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn dimension(&self) -> domain::Dimension {
        self.dimension
    }

    pub fn key(&self) -> &TerrainKey {
        &self.key
    }

    pub fn content_revision(&self) -> u64 {
        self.content_revision
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn material(&self) -> &TerrainMaterial {
        &self.material
    }

    pub fn visibility(&self) -> &TerrainVisibility {
        &self.visibility
    }

    pub fn light(&self) -> &LightSummary {
        &self.light
    }

    pub fn resource(&self) -> Option<&PreparedResourceKey> {
        self.resource.as_ref()
    }
}
