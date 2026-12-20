use super::*;

#[godot_api(secondary)]
impl MornleaClientBridge {
    #[func]
    fn bind_mining_overlay(&mut self, material: Gd<ShaderMaterial>) -> bool {
        use ::client_core::contracts::ClientError;
        abi::boundary::guard_native(Self::on_main_thread(), || {
            let rid = material.get_rid();
            if rid.is_invalid() {
                return Err(ClientError::InvalidInput);
            }
            let atlas = self
                .atlas_texture()
                .map_err(|_| ClientError::InvalidState)?;
            RenderingServer::singleton().material_set_param(
                rid,
                "atlas",
                &Variant::from(atlas.texture),
            );
            self.terrain_atlas = Some(atlas);
            Ok(())
        })
        .is_ok()
    }

    #[func]
    fn terrain_attach(
        &mut self,
        opaque: GString,
        cutout: GString,
        water: GString,
        scenario_source: GString,
    ) -> VarDictionary {
        let fail = |status: u32, detail: &str| {
            let mut result = VarDictionary::new();
            result.set("status", i64::from(status));
            result.set("detail", &GString::from(detail));
            result
        };
        if !Self::on_main_thread() {
            return fail(
                abi::STATUS_INTERNAL,
                "the terrain attach ran off the main thread",
            );
        }
        let inputs = TerrainInputs {
            opaque: opaque.to_string(),
            cutout: cutout.to_string(),
            water: water.to_string(),
            scenario: scenario_source.to_string(),
        };
        if let Some(existing) = self.session.terrain_inputs() {
            if *existing == inputs {
                let mut result = VarDictionary::new();
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("detail", &GString::from(""));
                return result;
            }
            return fail(
                abi::STATUS_INVALID_STATE,
                "the terrain renderer is already attached with different resources",
            );
        }
        match self.attach_terrain_resources(&inputs) {
            Ok((terrain, atlas)) => {
                self.terrain_atlas = Some(atlas);
                self.session.attach_terrain(terrain);
                let mut result = VarDictionary::new();
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("detail", &GString::from(""));
                result
            }
            Err((status, detail)) => fail(status, &detail),
        }
    }

    #[func]
    fn terrain_ingest_world(&mut self) -> VarDictionary {
        let ingested = if Self::on_main_thread() {
            self.session.terrain_ingest()
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        let mut result = VarDictionary::new();
        match ingested {
            Ok(summary) => {
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("operations", summary.operations as i64);
                result.set("record_quad_bytes", summary.record_quad_bytes as i64);
                result.set("upserts_submitted", summary.upserts_submitted as i64);
                result.set("upserts_deferred", summary.upserts_deferred as i64);
                result.set("upserts_replayed", summary.upserts_replayed as i64);
                result.set("drops_applied", summary.drops_applied as i64);
                result.set("drops_refused", summary.drops_refused as i64);
                result.set("drops_deferred", summary.drops_deferred as i64);
                result.set("drops_replayed", summary.drops_replayed as i64);
                result.set("deferred_pending", summary.deferred_pending as i64);
            }
            Err(word) => {
                result.set("status", i64::from(word));
            }
        }
        result
    }

    #[func]
    fn terrain_frame(&mut self) -> VarDictionary {
        let driven = if Self::on_main_thread() {
            self.session.terrain_frame()
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        let mut result = VarDictionary::new();
        match driven {
            Ok(summary) => {
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("camera_dimension", i64::from(summary.camera.dimension));
                result.set("camera_x", i64::from(summary.camera.x));
                result.set("camera_z", i64::from(summary.camera.z));
                result.set(
                    "reclaimed_sections",
                    summary.report.reclaimed_sections as i64,
                );
                result.set(
                    "reclamation_pending",
                    i64::from(summary.report.reclamation_pending),
                );
                result.set("drained_results", summary.report.drained_results as i64);
                result.set("uploads_applied", summary.report.uploads_applied as i64);
                result.set("uploads_failed", summary.report.uploads_failed as i64);
                result.set("uploads_discarded", summary.report.uploads_discarded as i64);
            }
            Err(word) => {
                result.set("status", i64::from(word));
            }
        }
        result
    }

    #[func]
    fn terrain_sections_json(&mut self) -> GString {
        let summary = if Self::on_main_thread() {
            self.session.terrain_summary()
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        match summary {
            Ok(json) => GString::from(json.as_str()),
            Err(word) => GString::from(format!("{{\"status\":{}}}", word).as_str()),
        }
    }
}

impl MornleaClientBridge {
    pub(super) fn pull_dictionary(&mut self, family: PullFamily) -> VarDictionary {
        let outcome = if Self::on_main_thread() {
            self.session.pull(family)
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        let mut result = VarDictionary::new();
        match outcome {
            Ok(record) => {
                let record_array = PackedByteArray::from(record);
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("record", &record_array);
            }
            Err(word) => {
                let empty = PackedByteArray::new();
                result.set("status", i64::from(word));
                result.set("record", &empty);
            }
        }
        result
    }

    pub(super) fn put_typed_frame_defaults(result: &mut VarDictionary) {
        result.set("hud_ready", false);
        result.set("health", 0i64);
        result.set("hunger", 0i64);
        result.set("oxygen", 0i64);
        result.set("environment_ready", false);
        result.set("environment_server_tick", 0i64);
        result.set("world_time_ticks", 0i64);
        result.set("day_phase_offset", 0i64);
        result.set("weather", 0i64);
        result.set("season", 0i64);
        result.set("season_progress", 0i64);
        result.set("temperature", 0i64);
        result.set("daylight", 0.0f64);
        result.set("sky_r", 0.0f64);
        result.set("sky_g", 0.0f64);
        result.set("sky_b", 0.0f64);
        result.set("revision", 0i64);
        result.set("epoch", 0i64);
        result.set("camera_ready", false);
        result.set("position_x", 0.0f64);
        result.set("position_y", 0.0f64);
        result.set("position_z", 0.0f64);
        result.set("yaw", 0.0f64);
        result.set("pitch", 0.0f64);
        result.set("fov_y", 0.0f64);
        result.set("aspect", 0.0f64);
        result.set("near", 0.0f64);
        result.set("far", 0.0f64);
        result.set("entity_server_tick", 0i64);
        result.set("entities", &VarArray::new());
        result.set("target_visible", false);
        result.set("target_x", 0i64);
        result.set("target_y", 0i64);
        result.set("target_z", 0i64);
        result.set("target_name", String::new());
        result.set("phase", 0i64);
        result.set("error", 0i64);
    }

    pub(super) fn put_typed_frame(result: &mut VarDictionary, frame: &TypedFrame, status: u32) {
        result.set("hud_ready", frame.hud_ready);
        result.set("health", i64::from(frame.health));
        result.set("hunger", i64::from(frame.hunger));
        result.set("oxygen", i64::from(frame.oxygen));
        result.set("environment_ready", frame.environment_ready);
        result.set(
            "environment_server_tick",
            i64::try_from(frame.environment_server_tick).unwrap_or(i64::MAX),
        );
        result.set(
            "world_time_ticks",
            i64::try_from(frame.world_time_ticks).unwrap_or(i64::MAX),
        );
        result.set("day_phase_offset", i64::from(frame.day_phase_offset));
        result.set("weather", i64::from(frame.weather));
        result.set("season", i64::from(frame.season));
        result.set("season_progress", i64::from(frame.season_progress));
        result.set("temperature", i64::from(frame.temperature));
        result.set("daylight", f64::from(frame.daylight));
        result.set("sky_r", f64::from(frame.sky_color[0]));
        result.set("sky_g", f64::from(frame.sky_color[1]));
        result.set("sky_b", f64::from(frame.sky_color[2]));
        result.set("status", i64::from(status));
        result.set(
            "revision",
            i64::try_from(frame.revision).unwrap_or(i64::MAX),
        );
        result.set("epoch", i64::try_from(frame.epoch).unwrap_or(i64::MAX));
        result.set("camera_ready", frame.camera_ready);
        result.set("position_x", f64::from(frame.position[0]));
        result.set("position_y", f64::from(frame.position[1]));
        result.set("position_z", f64::from(frame.position[2]));
        result.set("yaw", f64::from(frame.yaw));
        result.set("pitch", f64::from(frame.pitch));
        result.set("fov_y", f64::from(frame.fov_y));
        result.set("aspect", f64::from(frame.aspect));
        result.set("near", f64::from(frame.near));
        result.set("far", f64::from(frame.far));
        result.set(
            "entity_server_tick",
            i64::try_from(frame.entity_server_tick).unwrap_or(i64::MAX),
        );
        let mut entities = VarArray::new();
        for entity in &frame.entities {
            let mut typed = VarDictionary::new();
            typed.set("kind", i64::from(entity.kind));
            typed.set("player_id", entity.player_id_text());
            typed.set("dimension", i64::from(entity.dimension));
            typed.set("position_x", f64::from(entity.position[0]));
            typed.set("position_y", f64::from(entity.position[1]));
            typed.set("position_z", f64::from(entity.position[2]));
            typed.set("yaw", f64::from(entity.yaw));
            typed.set("pitch", f64::from(entity.pitch));
            entities.push(&typed.to_variant());
        }
        result.set("entities", &entities);
        result.set("target_visible", frame.target_visible);
        result.set("target_x", i64::from(frame.target_position[0]));
        result.set("target_y", i64::from(frame.target_position[1]));
        result.set("target_z", i64::from(frame.target_position[2]));
        result.set("target_name", frame.target_name.clone());
        result.set("phase", i64::from(frame.phase));
        result.set("error", i64::from(frame.error));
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
        let materials = TerrainMaterials {
            opaque: opaque.get_rid(),
            cutout: cutout.get_rid(),
            water: water.get_rid(),
        };

        let renderer = TerrainRenderer::new(
            production_render_backend(
                TerrainMaterialResources {
                    opaque,
                    cutout,
                    water,
                },
                &scenario_node,
                scenario_rid,
                Rc::clone(&atlas),
            )?,
            scenario_rid,
            materials,
        );
        let stage = TerrainBudgetStage::new(renderer)
            .map_err(|word| (word, "the terrain mesh worker could not start".to_string()))?;
        let mut server = RenderingServer::singleton();
        for material in [materials.opaque, materials.cutout, materials.water] {
            server.material_set_param(material, "atlas", &Variant::from(atlas.texture));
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
        // Godot's JSON parse produces float variants for every JSON number,
        // so numeric manifest fields are read as f64 and compared by value.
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
        let pixels = FileAccess::get_file_as_bytes(ATLAS_PIXELS_PATH);
        let pixel_bytes = pixels.as_slice();
        // Fail closed on the layer count before any image is built: the
        // pixel file's own byte length divided by the per-layer mip-chain
        // size is the only reachable layer count, so a corrupted huge
        // integral float (or any mismatch) is a manifest violation instead
        // of a build loop the caller cannot bound.
        let layers_usize = pixel_bytes.len() / ATLAS_LAYER_BYTES;
        if layers_usize < 1 || layers_usize as f64 != layers {
            return Err(rejected(format!(
                "the atlas manifest layer count {} disagrees with the pixel file's {} bytes ({} full layers)",
                layers,
                pixel_bytes.len(),
                layers_usize
            )));
        }
        if pixel_bytes.len() != layers_usize * ATLAS_LAYER_BYTES {
            return Err(rejected(format!(
                "the atlas pixel file carries {} bytes, want {} layers of {}",
                pixel_bytes.len(),
                layers,
                ATLAS_LAYER_BYTES
            )));
        }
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
        Ok(Rc::new(TerrainAtlas {
            texture: atlas,
            pixels,
        }))
    }

    pub(super) fn on_main_thread() -> bool {
        godot::init::is_main_thread()
    }
}
