use super::*;

impl CoreArena {
    pub fn open_core_routine(
        &mut self,
        config: &BoundaryValue,
        clock: Arc<dyn MonotonicClock>,
        connectors: Arc<ConnectorRegistry>,
    ) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let spec = boundary::decode_open_core(config)?;
            self.open(&spec, clock, connectors)
                .map(CoreTokenValue::to_boundary)
        }))
    }

    pub fn connect_routine(
        &mut self,
        token: &BoundaryValue,
        endpoint: &BoundaryValue,
        identity: &BoundaryValue,
    ) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            let endpoint = boundary::decode_endpoint(endpoint)?;
            let identity = boundary::decode_identity(identity)?;
            self.connect(token, endpoint, identity)
                .map(|epoch| boundary::u64_text(epoch.get()))
        }))
    }

    pub fn submit_routine(
        &mut self,
        token: &BoundaryValue,
        epoch: &BoundaryValue,
        batch: &BoundaryValue,
    ) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let batch = boundary::decode_input_batch(batch)?;
            let epoch = boundary::decode_epoch(epoch)?;
            if epoch != batch.epoch() {
                return Err(ClientError::StaleEpoch);
            }
            let token = CoreTokenValue::from_boundary(token)?;
            self.submit(token, batch)
                .map(|receipt| boundary::render_receipt(&receipt))
        }))
    }

    pub fn step_routine(
        &mut self,
        token: &BoundaryValue,
        epoch: &BoundaryValue,
        work: &BoundaryValue,
    ) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            let epoch = boundary::decode_epoch(epoch)?;
            let work = boundary::decode_work(work)?;
            self.step(token, epoch, work)
                .map(|report| boundary::render_step_report(&report))
        }))
    }

    pub fn pull_frame_routine(
        &mut self,
        token: &BoundaryValue,
        epoch: &BoundaryValue,
    ) -> Cow<'_, BoundaryValue> {
        match guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            let epoch = boundary::decode_epoch(epoch)?;
            self.pull_envelope(token, epoch)
        }) {
            Ok(envelope) => Cow::Borrowed(envelope),
            Err(error) => Cow::Owned(boundary::outcome(Err(error))),
        }
    }

    pub(crate) fn pull_projection_routine(
        &mut self,
        token: &BoundaryValue,
        epoch: &BoundaryValue,
        projection: boundary::FrameProjection,
    ) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            let epoch = boundary::decode_epoch(epoch)?;
            self.pull_projection(token, epoch, projection)
        }))
    }

    pub fn family_table_routine(&mut self, token: &BoundaryValue) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            self.family_table(token)
        }))
    }

    pub fn reset_routine(&mut self, token: &BoundaryValue, epoch: &BoundaryValue) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            let epoch = boundary::decode_epoch(epoch)?;
            self.reset(token, epoch)
                .map(|epoch| boundary::u64_text(epoch.get()))
        }))
    }

    pub fn close_routine(&mut self, token: &BoundaryValue) -> BoundaryValue {
        boundary::outcome(guarded(|| {
            let token = CoreTokenValue::from_boundary(token)?;
            self.close(token).map(|()| BoundaryValue::Null)
        }))
    }
}
