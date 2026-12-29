use super::*;

#[godot_api(secondary)]
impl MornleaClientBridge {
    #[func]
    fn bind_mining_overlay(&mut self, material: Gd<ShaderMaterial>) -> bool {
        self.bind_mining_overlay_typed(material)
    }

    #[func]
    fn terrain_attach(
        &mut self,
        opaque: GString,
        cutout: GString,
        water: GString,
        scenario_source: GString,
    ) -> VarDictionary {
        let reply = |status: u32, detail: &str| {
            let mut result = VarDictionary::new();
            result.set("status", i64::from(status));
            result.set("detail", &GString::from(detail));
            result
        };
        let inputs = TerrainInputs {
            opaque: opaque.to_string(),
            cutout: cutout.to_string(),
            water: water.to_string(),
            scenario: scenario_source.to_string(),
        };
        match self.attach_terrain_typed(inputs) {
            Ok(()) => reply(abi::STATUS_OK, ""),
            Err((status, detail)) => reply(status, &detail),
        }
    }

    #[func]
    fn terrain_detach(&mut self) -> bool {
        self.detach_terrain_typed()
    }
}

impl MornleaClientBridge {
    pub(crate) fn bind_mining_overlay_typed(&mut self, material: Gd<ShaderMaterial>) -> bool {
        use ::client::contracts::ClientError;
        abi::boundary::guard_native(Self::on_main_thread(), || {
            let rid = material.get_rid();
            if rid.is_invalid() {
                return Err(ClientError::InvalidInput);
            }
            let atlas = self
                .atlas_texture()
                .map_err(|_| ClientError::InvalidState)?;
            atlas.bind_material(&material);
            self.terrain_atlas = Some(atlas);
            Ok(())
        })
        .is_ok()
    }

    pub(crate) fn attach_terrain_typed(
        &mut self,
        inputs: TerrainInputs,
    ) -> Result<(), (u32, String)> {
        if !Self::on_main_thread() {
            return Err((
                abi::STATUS_INTERNAL,
                "the terrain attach ran off the main thread".to_string(),
            ));
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if let Some(existing) = self.terrain.as_ref().map(|terrain| &terrain.inputs) {
                if *existing == inputs {
                    return Ok(());
                }
                return Err((
                    abi::STATUS_INVALID_STATE,
                    "the terrain renderer is already attached with different resources".to_string(),
                ));
            }
            let (terrain, atlas) = self.attach_terrain_resources(&inputs)?;
            self.terrain_atlas = Some(atlas);
            self.terrain = Some(terrain);
            Ok(())
        })) {
            Ok(result) => result,
            Err(_) => Err((abi::STATUS_PANIC, "the terrain attach panicked".to_string())),
        }
    }

    pub(crate) fn detach_terrain_typed(&mut self) -> bool {
        abi::boundary::guard_native(Self::on_main_thread(), || {
            self.terrain = None;
            Ok(())
        })
        .is_ok()
    }

    pub(crate) fn refresh_terrain_atlas(&self) {
        if !Self::on_main_thread() {
            return;
        }
        let Some(atlas) = self.terrain_atlas.as_ref() else {
            return;
        };
        let next_gen = crate::texture_pack::generation();
        if atlas.pixels.borrow().0 == next_gen {
            return;
        }
        let Some(next_pixels) = crate::texture_pack::active_pixels() else {
            return;
        };
        match create_layered_atlas_texture(&next_pixels) {
            Ok(new_rid) => {
                let packed = PackedByteArray::from_iter(next_pixels.iter().copied());
                atlas.replace(new_rid, next_gen, packed);
            }
            Err((_, detail)) => {
                godot_error!("[mornlea-terrain] atlas reload failed: {detail}");
            }
        }
    }

    pub(crate) fn uses_software_terrain_typed(&self) -> bool {
        abi::boundary::guard_native(Self::on_main_thread(), || {
            Ok(self
                .terrain
                .as_ref()
                .is_some_and(BridgeTerrain::uses_software_terrain))
        })
        .unwrap_or(false)
    }

    pub(crate) fn has_pending_near_uploads_typed(&self) -> bool {
        abi::boundary::guard_native(Self::on_main_thread(), || {
            Ok(self
                .terrain
                .as_ref()
                .is_some_and(BridgeTerrain::has_pending_near_uploads))
        })
        .unwrap_or(false)
    }

    pub(crate) fn set_terrain_atmosphere_typed(
        &self,
        atmosphere: crate::terrain_resources::TerrainAtmosphere,
    ) {
        let _ = abi::boundary::guard_native(Self::on_main_thread(), || {
            if let Some(terrain) = &self.terrain {
                terrain.set_atmosphere(atmosphere);
            }
            Ok(())
        });
    }

    pub(crate) fn upsert_far_tile_typed(
        &self,
        key: crate::terrain_resources::FarTileId,
        tile: crate::terrain_resources::SoftwareFarTile,
    ) {
        let _ = abi::boundary::guard_native(Self::on_main_thread(), || {
            if let Some(terrain) = &self.terrain {
                terrain.upsert_far_tile(key, tile);
            }
            Ok(())
        });
    }

    pub(crate) fn remove_far_tile_typed(&self, key: crate::terrain_resources::FarTileId) {
        let _ = abi::boundary::guard_native(Self::on_main_thread(), || {
            if let Some(terrain) = &self.terrain {
                terrain.remove_far_tile(key);
            }
            Ok(())
        });
    }

    pub(crate) fn clear_far_tiles_typed(&self) {
        let _ = abi::boundary::guard_native(Self::on_main_thread(), || {
            if let Some(terrain) = &self.terrain {
                terrain.clear_far_tiles();
            }
            Ok(())
        });
    }

    pub(crate) fn with_terrain_atlas_pixels<R>(&self, f: impl FnOnce(Option<&[u8]>) -> R) -> R {
        if !Self::on_main_thread() {
            return f(None);
        }
        if let Some(atlas) = self.terrain_atlas.as_ref() {
            let guard = atlas.pixels.borrow();
            f(Some(guard.1.as_slice()))
        } else {
            f(None)
        }
    }

    fn attach_terrain_resources(
        &self,
        inputs: &TerrainInputs,
    ) -> Result<(BridgeTerrain, Rc<TerrainAtlas>), (u32, String)> {
        let rejected = |detail: String| (abi::STATUS_INPUT_REJECTED, detail);
        let mut loader = ResourceLoader::singleton();
        let mut load_material =
            |path: &str, surface: &str| -> Result<Gd<ShaderMaterial>, (u32, String)> {
                let loaded = loader.load(path).ok_or_else(|| {
                    rejected(format!(
                        "the {surface} terrain material could not be loaded"
                    ))
                })?;
                let material = loaded.try_cast::<ShaderMaterial>().map_err(|_| {
                    rejected(format!(
                        "the {surface} terrain material is not a ShaderMaterial"
                    ))
                })?;
                let rid = material.get_rid();
                if rid.is_invalid() {
                    return Err(rejected(format!(
                        "the {surface} terrain material has no rendering-server RID"
                    )));
                }
                Ok(material)
            };
        let opaque = load_material(&inputs.opaque, "opaque")?;
        let cutout = load_material(&inputs.cutout, "cutout")?;
        let water = load_material(&inputs.water, "water")?;

        let scenario_node = self
            .to_gd()
            .try_get_node_as::<Node3D>(inputs.scenario.as_str())
            .ok_or_else(|| rejected("the terrain scenario node is missing".to_string()))?;
        let world = scenario_node.get_world_3d().ok_or_else(|| {
            rejected("the terrain scenario node is outside a 3D world".to_string())
        })?;
        let scenario_rid = world.get_scenario();
        if scenario_rid.is_invalid() {
            return Err(rejected(
                "the terrain scenario node has no rendering scenario".to_string(),
            ));
        }

        let atlas = self.atlas_texture()?;
        let bound_handles = [opaque.clone(), cutout.clone(), water.clone()];
        let material_resources = TerrainMaterialResources {
            opaque,
            cutout,
            water,
        };
        let materials: TerrainMaterials = material_resources.rids();
        let renderer = TerrainRenderer::new(
            production_render_backend(
                material_resources,
                &scenario_node,
                scenario_rid,
                Rc::clone(&atlas),
            )?,
            scenario_rid,
            materials,
        );
        let stage = TerrainBudgetStage::new(renderer)
            .map_err(|word| (word, "the terrain mesh worker could not start".to_string()))?;
        for material in &bound_handles {
            atlas.bind_material(material);
        }
        Ok((BridgeTerrain::assemble(stage, inputs.clone()), atlas))
    }

    fn atlas_texture(&self) -> Result<Rc<TerrainAtlas>, (u32, String)> {
        if let Some(atlas) = &self.terrain_atlas {
            return Ok(Rc::clone(atlas));
        }
        let rejected = |detail: String| (abi::STATUS_INPUT_REJECTED, detail) as (u32, String);
        let manifest_text = FileAccess::get_file_as_string(ATLAS_MANIFEST_PATH);
        let parsed = Json::parse_string(&manifest_text);
        let dictionary = parsed
            .try_to::<VarDictionary>()
            .map_err(|_| rejected("the atlas manifest is not a JSON object".to_string()))?;
        // Godot's JSON parse produces float variants for every JSON number.
        if variant_field::<f64>(&dictionary, "schema_version")
            != Some(ATLAS_MANIFEST_SCHEMA_VERSION as f64)
        {
            return Err(rejected(
                "the atlas manifest schema version is not supported".to_string(),
            ));
        }
        let atlas = dictionary
            .get("atlas")
            .and_then(|value| value.try_to::<VarDictionary>().ok())
            .ok_or_else(|| rejected("the atlas manifest has no atlas identity".to_string()))?;
        for (name, expected, description) in [
            ("format", ATLAS_FORMAT, "pixel format"),
            ("storage_order", ATLAS_STORAGE_ORDER, "storage order"),
            ("path", ATLAS_LAYER_NAME, "pixel file name"),
        ] {
            if variant_field::<GString>(&atlas, name)
                .map(|value| value.to_string())
                .as_deref()
                != Some(expected)
            {
                return Err(rejected(format!(
                    "the atlas manifest {description} is not {expected}"
                )));
            }
        }
        for (name, expected, description) in [
            ("width", ATLAS_LAYER_SIZE, "layer width"),
            ("height", ATLAS_LAYER_SIZE, "layer height"),
            ("mip_levels", ATLAS_MIP_LEVELS, "mip level count"),
        ] {
            if variant_field::<f64>(&atlas, name) != Some(expected as f64) {
                return Err(rejected(format!(
                    "the atlas manifest {description} is not {expected}"
                )));
            }
        }
        let layers = variant_field::<f64>(&atlas, "layers")
            .ok_or_else(|| rejected("the atlas manifest reports no layer count".to_string()))?;
        if !(layers >= 79.0 && layers.fract() == 0.0) {
            return Err(rejected(
                "the atlas is missing mining crack layers 69 through 78".to_string(),
            ));
        }
        let Some(active) = crate::texture_pack::active_pixels() else {
            return Err(rejected(
                "the active atlas pixels are unavailable".to_string(),
            ));
        };
        let generation = crate::texture_pack::generation();
        let pixel_bytes = active.as_ref();
        let layers_usize = pixel_bytes.len() / ATLAS_LAYER_BYTES;
        if layers_usize < 79 || pixel_bytes.len() != layers_usize * ATLAS_LAYER_BYTES {
            return Err(rejected(format!(
                "the active atlas carries {} bytes ({} full layers), want at least 79 layers of {}",
                pixel_bytes.len(),
                layers_usize,
                ATLAS_LAYER_BYTES
            )));
        }
        let atlas = create_layered_atlas_texture(pixel_bytes)?;
        let pixels = PackedByteArray::from_iter(pixel_bytes.iter().copied());
        Ok(Rc::new(TerrainAtlas {
            texture: Cell::new(atlas),
            pixels: Rc::new(RefCell::new((generation, pixels))),
            bound_materials: RefCell::new(Vec::new()),
        }))
    }

    pub(super) fn on_main_thread() -> bool {
        godot::init::is_main_thread()
    }
}

fn create_layered_atlas_texture(pixel_bytes: &[u8]) -> Result<Rid, (u32, String)> {
    let rejected = |detail: String| (abi::STATUS_INPUT_REJECTED, detail);
    if pixel_bytes.is_empty() || !pixel_bytes.len().is_multiple_of(ATLAS_LAYER_BYTES) {
        return Err(rejected(format!(
            "the atlas pixels carry {} bytes, not a multiple of {}",
            pixel_bytes.len(),
            ATLAS_LAYER_BYTES
        )));
    }
    let layers_usize = pixel_bytes.len() / ATLAS_LAYER_BYTES;
    let mut images = Array::<Gd<godot::classes::Image>>::new();
    for layer in 0..layers_usize {
        let start = layer * ATLAS_LAYER_BYTES;
        let data = PackedByteArray::from_iter(
            pixel_bytes[start..start + ATLAS_LAYER_BYTES]
                .iter()
                .copied(),
        );
        let image = godot::classes::Image::create_from_data(
            ATLAS_LAYER_SIZE as i32,
            ATLAS_LAYER_SIZE as i32,
            true,
            ImageFormat::RGBA8,
            &data,
        )
        .ok_or_else(|| rejected("an atlas layer could not be decoded".to_string()))?;
        images.push(&image);
    }
    let atlas = RenderingServer::singleton()
        .texture_2d_layered_create(&images, TextureLayeredType::LAYERED_2D_ARRAY);
    if atlas.is_invalid() {
        return Err(rejected(
            "the layered atlas texture could not be created".to_string(),
        ));
    }
    Ok(atlas)
}
