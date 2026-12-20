use super::*;

/// The Godot-independent lifecycle state of one bridge-held client session.
///
/// The bridge holds at most one producer handle plus one set of reusable
/// FFI-side pull buffers (see `crate::pull_buffers`): every pull still hands
/// Python an owned `Vec<u8>` copy, so nothing here needs destruction beyond
/// the idempotent handle release. Every method returns the producer status
/// vocabulary (or the local invalid-state word for calls made without a
/// session), mapping every status word without panicking.
pub(crate) struct BridgeSession {
    calls: Box<dyn CoreCalls>,
    handle: Option<ClientHandle>,
    buffers: PullBufferSet,
    /// The bridge-owned terrain pipeline, attached once by the world
    /// feature's activation. Survives producer-session closes (its `reset`
    /// rides every close) so re-entry reuses the same stage under a
    /// strictly greater stage epoch. The atlas texture RID stays with the
    /// node layer because freeing it is an engine call this Godot-free
    /// struct must never make.
    terrain: Option<BridgeTerrain>,
}

impl BridgeSession {
    pub(crate) fn new(calls: Box<dyn CoreCalls>) -> Self {
        Self {
            calls,
            handle: None,
            buffers: PullBufferSet::default(),
            terrain: None,
        }
    }

    /// Create one producer session requesting the pinned pilot families at
    /// their pinned contract versions. A bridge holds at most one session, so
    /// a second create without a close reports invalid state locally. The
    /// buffers' served identities reset on success because wire epochs are
    /// per producer session and a fresh session's epoch space restarts.
    pub(crate) fn create(&mut self) -> u32 {
        if self.handle.is_some()
            || self
                .terrain
                .as_ref()
                .and_then(BridgeTerrain::owner)
                .is_some()
        {
            return abi::STATUS_INVALID_STATE;
        }
        let mut requested = Vec::with_capacity(PILOT_FAMILIES.len());
        for descriptor in &PILOT_FAMILIES {
            requested.push((u64::from(descriptor.version) << 32) | u64::from(descriptor.family));
        }
        match self
            .calls
            .create_session(abi::ABI_MAJOR, abi::ABI_MINOR, &requested)
        {
            Ok(handle) => {
                self.handle = Some(handle);
                self.buffers.reset_served_identities();
                abi::STATUS_OK
            }
            Err(word) => word,
        }
    }

    /// Begin one asynchronous connection; the producer owns every address
    /// domain check and never blocks the calling thread.
    pub(crate) fn connect(&mut self, address: &str) -> u32 {
        let Some(handle) = self.handle else {
            return abi::STATUS_INVALID_STATE;
        };
        self.calls.connect_begin(handle, address.as_bytes())
    }

    /// Poll the connection phase: the status word plus the phase word, which
    /// is meaningful only on success.
    pub(crate) fn poll(&mut self) -> (u32, u32) {
        let Some(handle) = self.handle else {
            return (abi::STATUS_INVALID_STATE, 0);
        };
        match self.calls.connect_poll(handle) {
            Ok(phase) => (abi::STATUS_OK, phase),
            Err(word) => (word, 0),
        }
    }

    /// Submit one complete input-family batch; the batch bytes are passed
    /// through to the producer unchanged.
    pub(crate) fn submit(&mut self, batch: &[u8]) -> u32 {
        let Some(handle) = self.handle else {
            return abi::STATUS_INVALID_STATE;
        };
        self.calls.submit_input(handle, batch)
    }

    /// Encode one complete semantic desktop intent into the producer-owned
    /// MCN1 record. Python supplies only typed device state; wire identity,
    /// event ordering, and numeric validation stay on this Rust boundary.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_semantic(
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
    ) -> u32 {
        if !(-1..=1).contains(&move_x) || !(-1..=1).contains(&move_z) {
            return abi::STATUS_INPUT_REJECTED;
        }
        let yaw = yaw as f32;
        let pitch = pitch as f32;
        if !yaw.is_finite()
            || !pitch.is_finite()
            || pitch.abs() > core::f32::consts::FRAC_PI_2 - 0.01
        {
            return abi::STATUS_INPUT_REJECTED;
        }
        let mut batch = vec![0u8; abi::INPUT_HEADER_BYTES + 7 * 16];
        batch[0..4].copy_from_slice(&abi::MAGIC_INPUT.to_le_bytes());
        batch[4..8].copy_from_slice(&abi::INPUT_VERSION.to_le_bytes());
        batch[8..12].copy_from_slice(&7u32.to_le_bytes());
        let mut event = |index: usize, action: u32, value: u32, aux: u32| {
            let start = abi::INPUT_HEADER_BYTES + index * 16;
            batch[start..start + 4].copy_from_slice(&action.to_le_bytes());
            batch[start + 4..start + 8].copy_from_slice(&value.to_le_bytes());
            batch[start + 8..start + 12].copy_from_slice(&aux.to_le_bytes());
        };
        event(0, 1, move_x as i32 as u32, move_z as i32 as u32);
        event(1, 2, yaw.to_bits(), pitch.to_bits());
        for (index, action, pressed) in [
            (2, 3, jump),
            (3, 4, mining),
            (4, 5, eating),
            (5, 6, sprinting),
            (6, 7, sneaking),
        ] {
            event(index, action, u32::from(pressed), 0);
        }
        self.submit(&batch)
    }

    /// Drive exactly one bounded step; the frozen request record is encoded
    /// by the client-core seam.
    pub(crate) fn step(&mut self, elapsed_ns: u64, message_budget: u32, mesh_budget: u32) -> u32 {
        let Some(handle) = self.handle else {
            return abi::STATUS_INVALID_STATE;
        };
        let request = client_core::encode_step_request(elapsed_ns, message_budget, mesh_budget);
        self.calls.step(handle, &request)
    }

    /// Pull one family record through the two-phase protocol into the
    /// family's reusable FFI-side buffer, returning an owned byte vector.
    pub(crate) fn pull(&mut self, family: PullFamily) -> Result<Vec<u8>, u32> {
        let Some(handle) = self.handle else {
            return Err(abi::STATUS_INVALID_STATE);
        };
        let calls = self.calls.as_ref();
        let buffer = self.buffers.for_family(family);
        pull_via_buffer(calls, family, handle, buffer)
    }

    /// Pull the status record set and decode it into its typed semantic
    /// fields. This is the Python-facing status surface: record decoding is
    /// Rust-owned (design decision 4 of the pilot migration), so consumers
    /// receive typed values and never record bytes. Every failure — a
    /// missing session, a producer error word, or a record set the decoder
    /// rejects — surfaces as the failing status word.
    pub(crate) fn status_typed(&mut self) -> Result<TypedStatus, u32> {
        self.pull(PullFamily::Status)
            .and_then(|record| decode_status_record(&record))
    }

    /// Pull and decode the retained frame into semantic camera and target
    /// values. Record parsing stays Rust-owned so Python never depends on the
    /// client-core wire layout or invents a value after a producer failure.
    pub(crate) fn frame_typed(&mut self) -> Result<TypedFrame, u32> {
        let mut frame = decode_frame_record(&self.pull(PullFamily::Frame)?)?;
        let environment = self.pull(PullFamily::Environment)?;
        apply_environment_projection(&mut frame, &environment)?;
        Ok(frame)
    }

    /// Release the session idempotently: the first close destroys the handle
    /// (which also cancels and joins an in-flight connection) and every later
    /// close is a local no-op that still reports success. The buffers' served
    /// identities reset so a later session's fresh epoch space cannot be
    /// mistaken for a stale one. The terrain stage resets on every close:
    /// world re-entry and teardown both ride this one path, and the stage's
    /// strictly monotonic epochs keep the retired session's in-flight work
    /// from ever resurfacing.
    pub(crate) fn close(&mut self) -> u32 {
        if let Some(terrain) = self.terrain.as_mut() {
            terrain.reset();
        }
        let Some(handle) = self.handle.take() else {
            return abi::STATUS_OK;
        };
        self.buffers.reset_served_identities();
        self.calls.destroy_session(handle)
    }

    /// Store an assembled terrain pipeline; the attach path (bridge node)
    /// owns the Godot-resource half and hands the finished stage over.
    pub(crate) fn attach_terrain(&mut self, terrain: BridgeTerrain) {
        self.terrain = Some(terrain);
    }

    /// Drop the attached terrain pipeline during node teardown so backend
    /// passes and callbacks release before the owning atlas RID is freed.
    pub(crate) fn detach_terrain(&mut self) {
        self.terrain = None;
    }

    /// One renderer may consume the pilot or one token-bound Rust publication.
    pub(super) fn present_terrain(
        &mut self,
        arena: &client_core::rust_core::CoreArena,
        token: abi::boundary::CoreTokenValue,
        epoch: ::client_core::SessionEpoch,
    ) -> Result<crate::terrain_bridge::RustTerrainReport, ::client_core::ClientError> {
        use ::client_core::ClientError;
        if self.handle.is_some() {
            return Err(ClientError::InvalidState);
        }
        let terrain = self.terrain.as_mut().ok_or(ClientError::InvalidState)?;
        let (frame, endpoint) = arena.terrain_source(token, epoch)?;
        terrain.present(token, frame, |key| endpoint.prepared_resource(key))
    }

    /// Reset and close invalidate the pulled frame only on success. A refused
    /// close must leave the token and its renderer intact for retry.
    pub(super) fn retire_terrain(&mut self, arena: &client_core::rust_core::CoreArena) {
        if let Some(terrain) = self.terrain.as_mut()
            && let Some(owner) = terrain.owner()
            && !arena.owns_terrain(owner)
        {
            terrain.reset();
        }
    }

    /// The attached inputs, for idempotent re-attachment checks.
    pub(crate) fn terrain_inputs(&self) -> Option<&TerrainInputs> {
        self.terrain.as_ref().map(|terrain| &terrain.inputs)
    }

    /// Pull the pending world batch and feed it through the terrain
    /// pipeline. Fails with the local invalid-state word before any pull
    /// when no pipeline is attached, so an unattached session never
    /// consumes a batch it cannot render.
    pub(crate) fn terrain_ingest(&mut self) -> Result<TerrainIngestSummary, u32> {
        self.terrain.as_mut().ok_or(abi::STATUS_INVALID_STATE)?;
        let record = self.pull(PullFamily::World)?;
        self.terrain
            .as_mut()
            .expect("terrain checked above the pull")
            .ingest(&record)
    }

    /// Pull the frame snapshot and drive exactly one terrain frame from the
    /// derived camera. Like the ingest path, an unattached pipeline fails
    /// before any pull.
    pub(crate) fn terrain_frame(&mut self) -> Result<TerrainFrameSummary, u32> {
        self.terrain.as_mut().ok_or(abi::STATUS_INVALID_STATE)?;
        let record = self.pull(PullFamily::Frame)?;
        self.terrain
            .as_mut()
            .expect("terrain checked above the pull")
            .frame(&record)
    }

    /// The structural terrain summary JSON, or the local invalid-state
    /// marker when no pipeline is attached.
    pub(crate) fn terrain_summary(&self) -> Result<String, u32> {
        let terrain = self.terrain.as_ref().ok_or(abi::STATUS_INVALID_STATE)?;
        Ok(terrain.summary_json())
    }
}

impl Drop for BridgeSession {
    fn drop(&mut self) {
        // Godot frees the node during scene teardown; the handle release lands
        // here, before the boxed core-call table drops, so the producer
        // session is always destroyed before any library state goes away.
        self.close();
    }
}
