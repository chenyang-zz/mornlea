use super::*;

#[godot_api(secondary)]
impl MornleaClientBridge {
    #[func]
    fn feature_families_json() -> GString {
        let mut json = String::from("[");
        for (index, descriptor) in PILOT_FAMILIES.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"family\":{},\"record_bytes\":{},\"record_limit\":{},\"version\":{}}}",
                descriptor.family,
                descriptor.record_bytes,
                descriptor.record_limit,
                descriptor.version
            ));
        }
        json.push(']');
        json.as_str().into()
    }

    #[func]
    fn producer_identity_json() -> GString {
        let identity = producer_identity();
        match identity.packed_version {
            Some(packed) => {
                let json = format!(
                    "{{\"available\":true,\"major\":{},\"minor\":{}}}",
                    packed >> 32,
                    packed & 0xFFFF_FFFF
                );
                json.as_str().into()
            }
            None => {
                let reason = identity
                    .failure
                    .map(ProducerLoadFailure::reason)
                    .unwrap_or("producer identity is unavailable");
                format!("{{\"available\":false,\"reason\":\"{reason}\"}}")
                    .as_str()
                    .into()
            }
        }
    }

    #[func]
    fn session_create(&mut self) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        i64::from(self.session.create())
    }

    #[func]
    fn session_connect(&mut self, address: GString) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        i64::from(self.session.connect(&address.to_string()))
    }

    #[func]
    fn session_poll(&mut self) -> VarDictionary {
        let polled = if Self::on_main_thread() {
            self.session.poll()
        } else {
            (abi::STATUS_INTERNAL, 0)
        };
        let mut result = VarDictionary::new();
        result.set("status", i64::from(polled.0));
        result.set("phase", i64::from(polled.1));
        result
    }

    #[func]
    fn session_submit(&mut self, batch: PackedByteArray) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        i64::from(self.session.submit(&batch.to_vec()))
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn session_submit_semantic(
        &mut self,
        move_x: i64,
        move_z: i64,
        jump: bool,
        mining: bool,
        eating: bool,
        sprinting: bool,
        sneaking: bool,
        yaw: f64,
        pitch: f64,
    ) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        i64::from(self.session.submit_semantic(
            move_x, move_z, jump, mining, eating, sprinting, sneaking, yaw, pitch,
        ))
    }

    #[func]
    fn session_step(&mut self, elapsed_ns: i64, message_budget: i64, mesh_budget: i64) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        let elapsed = elapsed_ns as u64;
        let messages = u32::try_from(message_budget).unwrap_or(u32::MAX);
        let meshes = u32::try_from(mesh_budget).unwrap_or(u32::MAX);
        i64::from(self.session.step(elapsed, messages, meshes))
    }

    #[func]
    fn pull_world(&mut self) -> VarDictionary {
        self.pull_dictionary(PullFamily::World)
    }

    #[func]
    fn pull_frame(&mut self) -> VarDictionary {
        self.pull_dictionary(PullFamily::Frame)
    }

    #[func]
    fn pull_status(&mut self) -> VarDictionary {
        self.pull_dictionary(PullFamily::Status)
    }

    #[func]
    fn session_status_typed(&mut self) -> VarDictionary {
        let decoded = if Self::on_main_thread() {
            self.session.status_typed()
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        let mut result = VarDictionary::new();
        match decoded {
            Ok(typed) => {
                result.set("status", i64::from(abi::STATUS_OK));
                result.set("phase", i64::from(typed.phase));
                result.set("terminal_cause", i64::from(typed.terminal_cause));
                // The counters are bounded by the step budgets in practice;
                // the saturation guard keeps the u64-to-i64 narrowing honest
                // if that bound is ever exceeded.
                result.set(
                    "steps_completed",
                    i64::try_from(typed.steps_completed).unwrap_or(i64::MAX),
                );
                result.set(
                    "messages_processed",
                    i64::try_from(typed.messages_processed).unwrap_or(i64::MAX),
                );
            }
            Err(word) => {
                result.set("status", i64::from(word));
                result.set("phase", 0);
                result.set("terminal_cause", 0);
                result.set("steps_completed", 0);
                result.set("messages_processed", 0);
            }
        }
        result
    }

    #[func]
    fn session_frame_typed(&mut self) -> VarDictionary {
        let decoded = if Self::on_main_thread() {
            self.session.frame_typed()
        } else {
            Err(abi::STATUS_INTERNAL)
        };
        let mut result = VarDictionary::new();
        match decoded {
            Ok(frame) => {
                Self::put_typed_frame(&mut result, &frame, abi::STATUS_OK);
            }
            Err(word) => {
                result.set("status", i64::from(word));
                Self::put_typed_frame_defaults(&mut result);
            }
        }
        result
    }

    #[func]
    fn pull_identity(&mut self) -> VarDictionary {
        self.pull_dictionary(PullFamily::Identity)
    }

    #[func]
    fn session_close(&mut self) -> i64 {
        if !Self::on_main_thread() {
            return i64::from(abi::STATUS_INTERNAL);
        }
        i64::from(self.session.close())
    }
}
