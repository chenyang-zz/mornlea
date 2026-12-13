use super::records::*;
use super::*;

impl BridgeTerrain {
    /// Assemble over one already-built stage (worker spawned, renderer
    /// wired). The caller owns the Godot-resource half of the attach.
    pub(crate) fn assemble(stage: TerrainBudgetStage, inputs: TerrainInputs) -> Self {
        Self {
            stage,
            inputs,
            camera_dimension: 0,
            deferred: VecDeque::new(),
            deferred_quad_bytes: 0,
            rust: None,
        }
    }

    /// Ingest one pulled `MCW1` world-batch record: decode it fail-closed,
    /// replay any deferred remainder from earlier calls first, then feed the
    /// record's operations in order under the ingest bounds. An empty record
    /// is the family's no-batch outcome (most frames publish none) and still
    /// replays deferred work; a malformed record is a producer contract
    /// violation and fails closed without touching the stage.
    pub(crate) fn ingest(&mut self, record: &[u8]) -> Result<TerrainIngestSummary, u32> {
        let ops = if record.is_empty() {
            Vec::new()
        } else {
            decode_world_record(record)?
        };
        let mut summary = TerrainIngestSummary {
            operations: ops.len(),
            record_quad_bytes: record
                .len()
                .saturating_sub(abi::WORLD_HEADER_BYTES + ops.len() * WORLD_OPERATION_BYTES),
            ..TerrainIngestSummary::default()
        };
        // The producer streams the camera's dimension; the frame family
        // carries none, so the newest batch's first operation decides it.
        if let Some(first) = ops.first() {
            self.camera_dimension = first.id.dimension;
        }
        // A newer operation supersedes a queued predecessor for the same
        // section: replaying the stale one afterwards could only be refused
        // by the RID table's revision discipline, so dropping it early keeps
        // the queue at the live set.
        let fresh: std::collections::HashSet<SectionCoord> =
            ops.iter().map(|op| SectionCoord::of(op.id)).collect();
        self.retain_deferred(|coord| !fresh.contains(&coord));

        self.replay_deferred(&mut summary);
        for op in &ops {
            if op.upsert {
                self.submit_or_defer_upsert(op.id, decode_packed_quads(op.quads)?, &mut summary)?;
            } else {
                self.apply_or_defer_drop(op.id, &mut summary);
            }
        }
        summary.deferred_pending = self.deferred.len();
        Ok(summary)
    }

    /// Drive exactly one stage frame from one pulled `MCF1` frame record:
    /// derive the camera section (floor of the camera block position over
    /// sixteen, the authoritative streaming rule) and call `frame` once.
    /// An empty record is the family's before-first-step outcome; the
    /// origin column is the honest fallback camera for that drive, exactly
    /// like a not-ready camera's validated zero position.
    pub(crate) fn frame(&mut self, frame_record: &[u8]) -> Result<TerrainFrameSummary, u32> {
        let camera = if frame_record.is_empty() {
            CameraSection {
                dimension: self.camera_dimension,
                x: 0,
                z: 0,
            }
        } else {
            let position = decode_camera_position(frame_record)?;
            CameraSection {
                dimension: self.camera_dimension,
                x: camera_section_axis(position[0]),
                z: camera_section_axis(position[2]),
            }
        };
        let report = self.stage.frame(camera);
        Ok(TerrainFrameSummary { camera, report })
    }

    /// Session reset: the stage discards its queues and sections under its
    /// strictly monotonic epoch rule, and the bridge forgets its deferred
    /// remainder (those operations belonged to the retired session).
    pub(crate) fn reset(&mut self) {
        self.stage.reset();
        self.rust = None;
        self.deferred.clear();
        self.deferred_quad_bytes = 0;
        self.camera_dimension = 0;
    }

    /// The stage's accounting snapshot for the summary surface.
    pub(crate) fn facts(&self) -> crate::terrain_budget::TerrainBudgetFacts {
        self.stage.facts()
    }

    /// The live section inventory for the no-stale-section proof.
    pub(crate) fn section_summaries(&self) -> Vec<SectionSummary> {
        self.stage.section_summaries()
    }

    /// The structural summary the headless terrain check asserts against:
    /// one object with the live section inventory (dimension, section
    /// coordinates, revision, surface count) and the stage facts. Section
    /// order is the RID table's coordinate order, so the summary is
    /// deterministic for one state.
    pub(crate) fn summary_json(&self) -> String {
        let facts = self.facts();
        let mut json = String::from("{\"status\":0,\"sections\":[");
        for (index, summary) in self.section_summaries().iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"dimension\":{},\"x\":{},\"y\":{},\"z\":{},\"revision\":{},\"surfaces\":{}}}",
                summary.coord.dimension,
                summary.coord.x,
                summary.coord.y,
                summary.coord.z,
                summary.revision,
                summary.surfaces
            ));
        }
        json.push_str(&format!(
            "],\"facts\":{{\"epoch\":{},\"frames\":{},\"resets\":{},\"packed_input_bytes\":{},\
\"expanded_output_bytes\":{},\"prepare_duration_ns\":{},\"upload_duration_ns\":{},\
\"uploads_applied\":{},\"uploads_failed\":{},\"uploads_discarded\":{},\"reclaimed_sections\":{},\
\"producer_drops_applied\":{},\"live_sections\":{},\"live_surfaces\":{},\"live_rids\":{},\
\"peak_sections\":{},\"peak_surfaces\":{},\"peak_rids\":{}}}}}",
            facts.epoch,
            facts.frames,
            facts.resets,
            facts.packed_input_bytes,
            facts.expanded_output_bytes,
            facts.prepare_duration.as_nanos(),
            facts.upload_duration.as_nanos(),
            facts.uploads_applied,
            facts.uploads_failed,
            facts.uploads_discarded,
            facts.reclaimed_sections,
            facts.producer_drops_applied,
            facts.live_sections,
            facts.live_surfaces,
            facts.live_rids,
            facts.peak_sections,
            facts.peak_surfaces,
            facts.peak_rids
        ));
        json
    }

    /// Replay the deferred queue under the ingest bounds, preserving order:
    /// the first refused upsert stops the replay at the queue head.
    pub(super) fn replay_deferred(&mut self, summary: &mut TerrainIngestSummary) {
        let mut drops = INGEST_DROP_LIMIT;
        while let Some(op) = self.deferred.pop_front() {
            let cost = op.quad_bytes();
            match op {
                DeferredOp::Upsert { id, packed } => {
                    match self.stage.submit(id, packed) {
                        Submit::Queued => {
                            self.deferred_quad_bytes -= cost;
                            summary.upserts_replayed += 1;
                        }
                        refused => {
                            // The queue is still full: hand the payload back
                            // to the queue head and stop replaying in order.
                            let packed = match refused {
                                Submit::Full { packed } | Submit::Closed { packed } => packed,
                                Submit::Queued => unreachable!("matched above"),
                            };
                            self.deferred.push_front(DeferredOp::Upsert { id, packed });
                            break;
                        }
                    }
                }
                DeferredOp::Drop { id } => {
                    if drops == 0 {
                        self.deferred.push_front(DeferredOp::Drop { id });
                        break;
                    }
                    drops -= 1;
                    match self.stage.drop_section(id) {
                        Ok(()) => summary.drops_replayed += 1,
                        Err(_) => summary.drops_refused += 1,
                    }
                }
            }
        }
    }

    /// Submit one upsert, deferring it with its payload when the worker
    /// queue refuses. Fails closed when the retention bound is exceeded.
    pub(super) fn submit_or_defer_upsert(
        &mut self,
        id: SectionId,
        packed: Vec<u64>,
        summary: &mut TerrainIngestSummary,
    ) -> Result<(), u32> {
        let cost = packed.len() * QUAD_BYTES;
        match self.stage.submit(id, packed) {
            Submit::Queued => {
                summary.upserts_submitted += 1;
                return Ok(());
            }
            refused => {
                let packed = match refused {
                    Submit::Full { packed } | Submit::Closed { packed } => packed,
                    Submit::Queued => unreachable!("matched above"),
                };
                if self.deferred_quad_bytes + cost > DEFERRED_QUAD_BYTES {
                    // More than one undrained maximal batch: a streaming
                    // contract violation, never a silent drop.
                    return Err(abi::STATUS_INSUFFICIENT_CAPACITY);
                }
                self.deferred_quad_bytes += cost;
                self.deferred.push_back(DeferredOp::Upsert { id, packed });
                summary.upserts_deferred += 1;
            }
        }
        Ok(())
    }

    /// Apply one producer drop under the per-call bound, deferring the
    /// remainder. A refused drop (stale or zero revision) is a legal
    /// producer-side arbitration outcome, counted and consumed.
    pub(super) fn apply_or_defer_drop(
        &mut self,
        id: SectionId,
        summary: &mut TerrainIngestSummary,
    ) {
        let applied = summary.drops_applied + summary.drops_replayed + summary.drops_refused;
        if applied >= INGEST_DROP_LIMIT {
            self.deferred.push_back(DeferredOp::Drop { id });
            summary.drops_deferred += 1;
            return;
        }
        match self.stage.drop_section(id) {
            Ok(()) => summary.drops_applied += 1,
            Err(_) => summary.drops_refused += 1,
        }
    }

    /// Drop deferred entries selected by `keep` (retained when true),
    /// keeping the byte accounting exact.
    pub(super) fn retain_deferred(&mut self, keep: impl Fn(SectionCoord) -> bool) {
        let mut index = 0;
        while index < self.deferred.len() {
            let coord = self.deferred[index].coord();
            if keep(coord) {
                index += 1;
            } else {
                let removed = self.deferred.remove(index);
                self.deferred_quad_bytes -= removed.map(|op| op.quad_bytes()).unwrap_or(0);
            }
        }
    }
}
