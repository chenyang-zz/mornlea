use super::*;
use crate::abi::boundary::{CoreTokenValue, FrameProjection};

pub(super) fn present_terrain(
    terrain: Option<&mut BridgeTerrain>,
    arena: &CoreArena,
    token: CoreTokenValue,
    epoch: ::client::SessionEpoch,
) -> Result<crate::terrain_bridge::RustTerrainReport, ::client::ClientError> {
    let terrain = terrain.ok_or(::client::ClientError::InvalidState)?;
    let (frame, endpoint) = arena.terrain_source(token, epoch)?;
    terrain.present(token, frame, |key| endpoint.prepared_resource(key))
}

pub(super) fn retire_terrain(terrain: Option<&mut BridgeTerrain>, arena: &CoreArena) {
    if let Some(terrain) = terrain
        && let Some(owner) = terrain.owner()
        && !arena.owns_terrain(owner)
    {
        terrain.reset();
    }
}

#[godot_api(secondary)]
impl MornleaClientBridge {
    #[func]
    fn open_core(&mut self, config: VarDictionary) -> VarDictionary {
        self.rust_call(
            || boundary_from_variant(&config.to_variant()),
            |arena, config| {
                arena.open_core_routine(
                    config,
                    std::sync::Arc::new(::client::contracts::StdMonotonicClock),
                    std::sync::Arc::new(::client::contracts::ConnectorRegistry::new()),
                )
            },
        )
    }

    #[func]
    fn connect_core(
        &mut self,
        token: VarDictionary,
        endpoint: VarDictionary,
        identity: VarDictionary,
    ) -> VarDictionary {
        self.rust_call3(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&endpoint.to_variant()),
            || boundary_from_variant(&identity.to_variant()),
            |arena, token, endpoint, identity| arena.connect_routine(token, endpoint, identity),
        )
    }

    #[func]
    fn submit_typed_input(
        &mut self,
        token: VarDictionary,
        epoch: GString,
        batch: VarDictionary,
    ) -> VarDictionary {
        self.rust_call3(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&Variant::from(epoch)),
            || boundary_from_input_batch(&batch),
            |arena, token, epoch, batch| arena.submit_routine(token, epoch, batch),
        )
    }

    #[func]
    fn step(&mut self, token: VarDictionary, epoch: GString, work: VarDictionary) -> VarDictionary {
        self.rust_call3(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&Variant::from(epoch)),
            || boundary_from_variant(&work.to_variant()),
            |arena, token, epoch, work| arena.step_routine(token, epoch, work),
        )
    }

    #[func]
    fn pull_typed_frame(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        self.epoch_call(token, epoch, |arena, token, epoch| {
            Self::rust_envelope::<true>(&arena.pull_frame_routine(token, epoch))
        })
    }

    #[func]
    fn pull_scene_frame(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        self.epoch_call(token, epoch, |arena, token, epoch| {
            let frame = arena.pull_projection_routine(token, epoch, FrameProjection::Scene);
            Self::rust_envelope::<false>(&frame)
        })
    }

    #[func]
    fn pull_ui_frame(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        self.epoch_call(token, epoch, |arena, token, epoch| {
            let frame = arena.pull_projection_routine(token, epoch, FrameProjection::Ui);
            Self::rust_envelope::<true>(&frame)
        })
    }

    #[func]
    fn pull_scene_ui_frame(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        self.epoch_call(token, epoch, |arena, token, epoch| {
            let frame = arena.pull_projection_routine(token, epoch, FrameProjection::SceneUi);
            Self::rust_envelope::<true>(&frame)
        })
    }

    #[func]
    fn present_terrain(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        use crate::abi::boundary::{decode_epoch, guard_native};
        use ::client::ClientError;

        let report = guard_native(Self::on_main_thread(), || {
            let token =
                CoreTokenValue::from_boundary(&boundary_from_variant(&token.to_variant())?)?;
            let epoch = decode_epoch(&boundary_from_variant(&Variant::from(epoch))?)?;
            present_terrain(self.terrain.as_mut(), &self.rust_cores, token, epoch)
        });
        let mut result = VarDictionary::new();
        let status = match report {
            Ok(report) => {
                result.set("live_sections", report.live_sections as i64);
                result.set("pending_uploads", report.pending_uploads as i64);
                result.set("upserts_submitted", report.ingest.upserts_submitted as i64);
                result.set("deferred_pending", report.ingest.deferred_pending as i64);
                result.set("uploads_applied", report.uploads.uploads_applied as i64);
                result.set("uploads_failed", report.uploads.uploads_failed as i64);
                result.set("uploads_discarded", report.uploads.uploads_discarded as i64);
                abi::STATUS_OK
            }
            Err(ClientError::Capacity) => abi::STATUS_INSUFFICIENT_CAPACITY,
            Err(ClientError::InvalidInput) => abi::STATUS_INPUT_REJECTED,
            Err(ClientError::InvalidState | ClientError::StaleEpoch) => abi::STATUS_INVALID_STATE,
            Err(_) => abi::STATUS_INTERNAL,
        };
        result.set("status", i64::from(status));
        result
    }

    #[func]
    fn family_table(&mut self, token: VarDictionary) -> VarDictionary {
        self.rust_call(
            || boundary_from_variant(&token.to_variant()),
            |arena, token| arena.family_table_routine(token),
        )
    }

    #[func]
    fn reset(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        self.epoch_call(token, epoch, |arena, token, epoch| {
            Self::rust_envelope::<false>(&arena.reset_routine(token, epoch))
        })
    }

    #[func]
    fn close(&mut self, token: VarDictionary) -> VarDictionary {
        self.rust_call(
            || boundary_from_variant(&token.to_variant()),
            |arena, token| arena.close_routine(token),
        )
    }
}

impl MornleaClientBridge {
    pub(crate) fn open_core_typed(
        &mut self,
        spec: &crate::abi::boundary::CoreOpenSpec,
    ) -> Result<CoreTokenValue, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let token = self.rust_cores.open(
                spec,
                std::sync::Arc::new(::client::contracts::StdMonotonicClock),
                std::sync::Arc::new(::client::contracts::ConnectorRegistry::new()),
            )?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(token)
        })
    }

    pub(crate) fn connect_core_typed(
        &mut self,
        token: CoreTokenValue,
        endpoint: ::client::contracts::Endpoint,
        identity: ::client::contracts::ClientIdentity,
    ) -> Result<::client::SessionEpoch, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let epoch = self.rust_cores.connect(token, endpoint, identity)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(epoch)
        })
    }

    pub(crate) fn submit_input_typed(
        &mut self,
        token: CoreTokenValue,
        batch: ::client::input::InputBatch,
    ) -> Result<::client::contracts::InputReceipt, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let receipt = self.rust_cores.submit(token, batch)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(receipt)
        })
    }

    pub(crate) fn step_typed(
        &mut self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
        work: ::client::contracts::ClientWorkBudget,
    ) -> Result<::client::contracts::StepReport, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let report = self.rust_cores.step(token, epoch, work)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(report)
        })
    }

    pub(crate) fn pull_frame_typed(
        &mut self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
    ) -> Result<std::sync::Arc<::client::PresentationFrame>, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let frame = self.rust_cores.pull_typed_snapshot(token, epoch)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(frame)
        })
    }

    pub(crate) fn pull_typed_frame_variant(
        &mut self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
    ) -> Result<VarDictionary, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let frame = self.rust_cores.pull_typed_snapshot(token, epoch)?;
            let rendered =
                crate::abi::boundary::render_frame(&frame, &self.rust_cores.slot_limits(token)?)?;
            let dict =
                variant_from_boundary::<true>(&rendered, &mut std::collections::HashMap::new())
                    .try_to::<VarDictionary>()
                    .map_err(|_| ::client::contracts::ClientError::Internal)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(dict)
        })
    }

    pub(crate) fn present_terrain_typed(
        &mut self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
    ) -> Result<crate::terrain_bridge::RustTerrainReport, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            present_terrain(self.terrain.as_mut(), &self.rust_cores, token, epoch)
        })
    }

    pub(crate) fn reset_typed(
        &mut self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
    ) -> Result<::client::SessionEpoch, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            let next = self.rust_cores.reset(token, epoch)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(next)
        })
    }

    pub(crate) fn disconnect_core_typed(
        &mut self,
        token: CoreTokenValue,
    ) -> Result<(), ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.disconnect(token)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(())
        })
    }

    pub(crate) fn close_typed(
        &mut self,
        token: CoreTokenValue,
    ) -> Result<(), ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.close(token)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(())
        })
    }

    pub(crate) fn family_descriptors_typed(
        &self,
        token: CoreTokenValue,
    ) -> Result<
        &'static [crate::feature_negotiation::ProducerFamilyDescriptor],
        ::client::contracts::ClientError,
    > {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.validate_live_token(token)?;
            Ok(crate::feature_negotiation::RUST_PRODUCER_FAMILIES.as_slice())
        })
    }

    pub(crate) fn query_crosshair_target_typed(
        &self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
        look: domain::LookAngles,
    ) -> Result<::client::CrosshairTarget, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.crosshair_target(token, epoch, look)
        })
    }

    pub(crate) fn query_camera_pullback_typed(
        &self,
        token: CoreTokenValue,
        epoch: ::client::SessionEpoch,
        eye: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Result<f32, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores
                .camera_pullback(token, epoch, eye, direction, max_distance)
        })
    }

    pub(crate) fn prepared_resource_typed(
        &self,
        token: CoreTokenValue,
        key: &::client::PreparedResourceKey,
    ) -> Result<std::sync::Arc<::client::PreparedGeometry>, ::client::contracts::ClientError> {
        crate::abi::boundary::guard_native(Self::on_main_thread(), || {
            self.rust_cores.prepared_resource(token, key)
        })
    }

    fn rust_envelope<const READ_ONLY: bool>(
        value: &crate::abi::boundary::BoundaryValue,
    ) -> VarDictionary {
        variant_from_boundary::<READ_ONLY>(value, &mut std::collections::HashMap::new())
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    }

    pub(super) fn rust_call<T>(
        &mut self,
        arguments: impl FnOnce() -> Result<T, ::client::contracts::ClientError>,
        call: impl FnOnce(&mut CoreArena, &T) -> crate::abi::boundary::BoundaryValue,
    ) -> VarDictionary {
        self.guarded_reply(|arena| {
            let arguments = arguments()?;
            Ok(Self::rust_envelope::<false>(&call(arena, &arguments)))
        })
    }

    fn guarded_reply(
        &mut self,
        reply: impl FnOnce(&mut CoreArena) -> Result<VarDictionary, ::client::contracts::ClientError>,
    ) -> VarDictionary {
        use crate::abi::boundary;
        let result = boundary::guard_native(Self::on_main_thread(), || {
            let envelope = reply(&mut self.rust_cores)?;
            retire_terrain(self.terrain.as_mut(), &self.rust_cores);
            Ok(envelope)
        });
        match result {
            Ok(value) => value,
            Err(error) => boundary::guard_native(true, || {
                Ok(Self::rust_envelope::<false>(&boundary::outcome(Err(error))))
            })
            .unwrap_or_default(),
        }
    }

    fn epoch_call(
        &mut self,
        token: VarDictionary,
        epoch: GString,
        call: impl FnOnce(
            &mut CoreArena,
            &crate::abi::boundary::BoundaryValue,
            &crate::abi::boundary::BoundaryValue,
        ) -> VarDictionary,
    ) -> VarDictionary {
        self.guarded_reply(|arena| {
            let (token, epoch) = abi::boundary::join_arguments2(
                boundary_from_variant(&token.to_variant()),
                boundary_from_variant(&Variant::from(epoch)),
            )?;
            Ok(call(arena, &token, &epoch))
        })
    }

    fn rust_call3(
        &mut self,
        first: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client::contracts::ClientError,
        >,
        second: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client::contracts::ClientError,
        >,
        third: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client::contracts::ClientError,
        >,
        call: impl FnOnce(
            &mut CoreArena,
            &crate::abi::boundary::BoundaryValue,
            &crate::abi::boundary::BoundaryValue,
            &crate::abi::boundary::BoundaryValue,
        ) -> crate::abi::boundary::BoundaryValue,
    ) -> VarDictionary {
        self.rust_call(
            || crate::abi::boundary::join_arguments3(first(), second(), third()),
            |arena, (first, second, third)| call(arena, first, second, third),
        )
    }
}
