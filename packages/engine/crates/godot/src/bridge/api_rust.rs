use super::*;

#[godot_api(secondary)]
impl MornleaClientBridge {
    #[func]
    fn open_core(&mut self, config: VarDictionary) -> VarDictionary {
        self.rust_call(
            || boundary_from_variant(&config.to_variant()),
            |arena, config| {
                arena.open_core_routine(
                    config,
                    std::sync::Arc::new(::client_core::contracts::StdMonotonicClock),
                    std::sync::Arc::new(::client_core::contracts::ConnectorRegistry::new()),
                )
            },
        )
    }

    #[func]
    fn connect(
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
        self.rust_call2(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&Variant::from(epoch)),
            |arena, token, epoch| arena.pull_frame_routine(token, epoch),
        )
    }

    #[func]
    fn pull_scene_frame(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        use crate::abi::boundary::{CoreTokenValue, decode_epoch, outcome};

        self.rust_call2(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&Variant::from(epoch)),
            |arena, token, epoch| {
                outcome(crate::client_core::rust_core::guarded(|| {
                    arena.pull_scene(CoreTokenValue::from_boundary(token)?, decode_epoch(epoch)?)
                }))
            },
        )
    }

    #[func]
    fn present_terrain(&mut self, token: VarDictionary, epoch: GString) -> VarDictionary {
        use crate::abi::boundary::{CoreTokenValue, decode_epoch, guard_native};
        use ::client_core::ClientError;

        let report = guard_native(Self::on_main_thread(), || {
            let token =
                CoreTokenValue::from_boundary(&boundary_from_variant(&token.to_variant())?)?;
            let epoch = decode_epoch(&boundary_from_variant(&Variant::from(epoch))?)?;
            self.session.present_terrain(&self.rust_cores, token, epoch)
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
        self.rust_call2(
            || boundary_from_variant(&token.to_variant()),
            || boundary_from_variant(&Variant::from(epoch)),
            |arena, token, epoch| arena.reset_routine(token, epoch),
        )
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
    fn rust_envelope(&mut self, value: crate::abi::boundary::BoundaryValue) -> VarDictionary {
        match variant_from_boundary(&value).try_to::<VarDictionary>() {
            Ok(dictionary) => dictionary,
            Err(_) => VarDictionary::new(),
        }
    }

    pub(super) fn rust_call<T>(
        &mut self,
        arguments: impl FnOnce() -> Result<T, ::client_core::contracts::ClientError>,
        call: impl FnOnce(
            &mut crate::client_core::rust_core::CoreArena,
            &T,
        ) -> crate::abi::boundary::BoundaryValue,
    ) -> VarDictionary {
        use crate::abi::boundary;
        let result = boundary::guard_native(Self::on_main_thread(), || {
            let arguments = arguments()?;
            let value = call(&mut self.rust_cores, &arguments);
            self.session.retire_terrain(&self.rust_cores);
            Ok(self.rust_envelope(value))
        });
        match result {
            Ok(value) => value,
            Err(error) => {
                // The failure envelope is bounded too; a secondary engine panic
                // must still never unwind across the native method boundary.
                boundary::guard_native(true, || {
                    Ok(self.rust_envelope(boundary::outcome(Err(error))))
                })
                .unwrap_or_default()
            }
        }
    }

    fn rust_call2(
        &mut self,
        first: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client_core::contracts::ClientError,
        >,
        second: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client_core::contracts::ClientError,
        >,
        call: impl FnOnce(
            &mut crate::client_core::rust_core::CoreArena,
            &crate::abi::boundary::BoundaryValue,
            &crate::abi::boundary::BoundaryValue,
        ) -> crate::abi::boundary::BoundaryValue,
    ) -> VarDictionary {
        self.rust_call(
            || crate::abi::boundary::join_arguments2(first(), second()),
            |arena, (first, second)| call(arena, first, second),
        )
    }

    fn rust_call3(
        &mut self,
        first: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client_core::contracts::ClientError,
        >,
        second: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client_core::contracts::ClientError,
        >,
        third: impl FnOnce() -> Result<
            crate::abi::boundary::BoundaryValue,
            ::client_core::contracts::ClientError,
        >,
        call: impl FnOnce(
            &mut crate::client_core::rust_core::CoreArena,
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
