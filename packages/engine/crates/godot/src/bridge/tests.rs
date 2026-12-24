use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use ::client::{
    ClientEndpoint, ClientError, ClientIdentity, ClientLimits, ClientWorkBudget, ConfirmedRevision,
    Endpoint, FamilyFrame, FamilyOperation, FamilyRecords, InputBatch, InputReceipt, LightSummary,
    PreparedGeometry, PreparedResourceKey, PresentationFrame, RecordHeader, SectionKey,
    SessionEpoch, SessionPhase, SessionRecord, StepReport, TerrainKey, TerrainMaterial,
    TerrainRecord, TerrainVisibility,
};
use domain::{ChunkPos, Dimension};

use super::api_rust::{present_terrain, retire_terrain};
use crate::abi::boundary::CoreOpenSpec;
use crate::rust_core::CoreArena;
use crate::terrain_bridge::{BridgeTerrain, TerrainInputs};
use crate::terrain_budget::TerrainBudgetStage;
use crate::terrain_resources::render_script::ScriptedBackend;

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_STEP: Duration = Duration::from_millis(1);

struct StubState {
    epoch: SessionEpoch,
    frame_index: Cell<u64>,
    refuse_close: Cell<bool>,
    panic_on_close: Cell<bool>,
    close_calls: Cell<usize>,
    pending_changes: RefCell<Vec<TerrainRecord>>,
}

struct StubEndpoint {
    state: Rc<StubState>,
}

impl StubEndpoint {
    fn new() -> (Self, Rc<StubState>) {
        let state = Rc::new(StubState {
            epoch: SessionEpoch::try_new(1).unwrap(),
            frame_index: Cell::new(1),
            refuse_close: Cell::new(false),
            panic_on_close: Cell::new(false),
            close_calls: Cell::new(0),
            pending_changes: RefCell::new(Vec::new()),
        });
        (
            Self {
                state: Rc::clone(&state),
            },
            state,
        )
    }
}

impl ClientEndpoint for StubEndpoint {
    fn connect(&mut self, _: Endpoint, _: ClientIdentity) -> Result<SessionEpoch, ClientError> {
        Ok(self.state.epoch)
    }

    fn submit_input(
        &mut self,
        _: SessionEpoch,
        _: InputBatch,
    ) -> Result<InputReceipt, ClientError> {
        Ok(InputReceipt::Noop)
    }

    fn step(
        &mut self,
        epoch: SessionEpoch,
        _: ClientWorkBudget,
    ) -> Result<StepReport, ClientError> {
        if epoch != self.state.epoch {
            return Err(ClientError::StaleEpoch);
        }
        let next = self.state.frame_index.get() + 1;
        self.state.frame_index.set(next);
        Ok(
            StepReport::try_new(epoch, ConfirmedRevision::new(1), next, 0, 0, 0, 0, 0, None)
                .unwrap(),
        )
    }

    fn snapshot(&self, epoch: SessionEpoch) -> Result<Arc<PresentationFrame>, ClientError> {
        if epoch != self.state.epoch {
            return Err(ClientError::StaleEpoch);
        }
        let header = RecordHeader::try_new(
            epoch,
            ConfirmedRevision::new(1),
            None,
            FamilyOperation::Upsert,
        )
        .unwrap();
        let status = SessionRecord::try_new(header, SessionPhase::Admitted, None, None).unwrap();
        let changes = self.state.pending_changes.borrow_mut().drain(..).collect();
        let families = [
            FamilyRecords::Session(vec![status]),
            FamilyRecords::Terrain(changes),
        ]
        .into_iter()
        .map(|records| FamilyFrame::try_new(records.key(), records).unwrap())
        .collect();
        Ok(Arc::new(
            PresentationFrame::try_new(
                epoch,
                ConfirmedRevision::new(1),
                self.state.frame_index.get(),
                families,
            )
            .unwrap(),
        ))
    }

    fn prepared_resource(
        &self,
        _: &PreparedResourceKey,
    ) -> Result<Arc<PreparedGeometry>, ClientError> {
        Ok(Arc::new(PreparedGeometry::Near(vec![Default::default()])))
    }

    fn reset(&mut self, epoch: SessionEpoch) -> Result<SessionEpoch, ClientError> {
        if epoch != self.state.epoch {
            return Err(ClientError::StaleEpoch);
        }
        SessionEpoch::try_new(epoch.get() + 1)
    }

    fn close(&mut self) -> Result<(), ClientError> {
        self.state.close_calls.set(self.state.close_calls.get() + 1);
        if self.state.panic_on_close.get() {
            panic!("close panic isolation probe");
        }
        if self.state.refuse_close.get() {
            return Err(ClientError::Io);
        }
        Ok(())
    }
}

fn terrain_upsert(epoch: SessionEpoch, x: i32) -> TerrainRecord {
    let header = RecordHeader::try_new(
        epoch,
        ConfirmedRevision::new(1),
        None,
        FamilyOperation::Upsert,
    )
    .unwrap();
    let dimension = Dimension::OVERWORLD;
    let key = TerrainKey::Section(SectionKey::try_new(ChunkPos::new(x, 0), 8).unwrap());
    let resource = PreparedResourceKey::try_new(epoch, dimension, key, 1, 1, 1).unwrap();
    TerrainRecord::try_new(
        header,
        dimension,
        key,
        1,
        1,
        TerrainMaterial::Opaque,
        TerrainVisibility::Near,
        LightSummary::try_new(15, 0).unwrap(),
        Some(resource),
    )
    .unwrap()
}

fn open_spec() -> CoreOpenSpec {
    CoreOpenSpec {
        limits: ClientLimits::try_new().unwrap(),
        hello_ms: 5000,
        login_ms: 10000,
        connector_capability: 1,
    }
}

fn test_terrain() -> (BridgeTerrain, ScriptedBackend) {
    let (renderer, script) = ScriptedBackend::scripted_renderer();
    let stage = TerrainBudgetStage::new(renderer).expect("stage starts");
    let inputs = TerrainInputs {
        opaque: "res://test/opaque.tres".into(),
        cutout: "res://test/cutout.tres".into(),
        water: "res://test/water.tres".into(),
        scenario: "/root/ScenarioNode".into(),
    };
    (BridgeTerrain::assemble(stage, inputs), script)
}

#[test]
fn present_terrain_requires_attached_terrain() {
    let (endpoint, state) = StubEndpoint::new();
    let mut arena = CoreArena::new();
    let token = arena
        .open_with_endpoint(&open_spec(), Box::new(endpoint))
        .unwrap();
    arena.pull_frame(token, state.epoch).unwrap();

    let result = present_terrain(None, &arena, token, state.epoch);
    assert!(matches!(result, Err(ClientError::InvalidState)));
}

#[test]
fn bridge_terrain_retires_only_after_ownership_ends_and_frees_on_drop() {
    let (endpoint, state) = StubEndpoint::new();
    let mut arena = CoreArena::new();
    let token = arena
        .open_with_endpoint(&open_spec(), Box::new(endpoint))
        .unwrap();
    let (terrain, script) = test_terrain();
    let mut terrain = Some(terrain);

    state
        .pending_changes
        .borrow_mut()
        .push(terrain_upsert(state.epoch, 0));
    arena.pull_frame(token, state.epoch).unwrap();
    let report = present_terrain(terrain.as_mut(), &arena, token, state.epoch).unwrap();
    assert_eq!(report.ingest.upserts_submitted, 1);
    assert_eq!(terrain.as_ref().unwrap().owner(), Some(token));

    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        state.frame_index.set(state.frame_index.get() + 1);
        arena.pull_frame(token, state.epoch).unwrap();
        let report = present_terrain(terrain.as_mut(), &arena, token, state.epoch).unwrap();
        if report.live_sections == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "section never went live");
        thread::sleep(POLL_STEP);
    }
    assert!(!script.live_ids().is_empty());

    state.refuse_close.set(true);
    assert_eq!(arena.close(token), Err(ClientError::Io));
    assert_eq!(arena.releases(), 0);
    retire_terrain(terrain.as_mut(), &arena);
    assert_eq!(terrain.as_ref().unwrap().owner(), Some(token));
    assert!(!script.live_ids().is_empty());

    state.refuse_close.set(false);
    arena.close(token).unwrap();
    assert_eq!(arena.releases(), 1);
    assert_eq!(arena.visible_frame(token), Err(ClientError::InvalidState));
    retire_terrain(terrain.as_mut(), &arena);
    assert_eq!(terrain.as_ref().unwrap().owner(), None);
    assert_eq!(terrain.as_ref().unwrap().facts().live_sections, 0);
    assert_eq!(terrain.as_ref().unwrap().facts().resets, 1);
    assert!(script.live_ids().is_empty());

    let (endpoint2, state2) = StubEndpoint::new();
    let token2 = arena
        .open_with_endpoint(&open_spec(), Box::new(endpoint2))
        .unwrap();
    state2
        .pending_changes
        .borrow_mut()
        .push(terrain_upsert(state2.epoch, 1));
    arena.pull_frame(token2, state2.epoch).unwrap();
    present_terrain(terrain.as_mut(), &arena, token2, state2.epoch).unwrap();
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        state2.frame_index.set(state2.frame_index.get() + 1);
        arena.pull_frame(token2, state2.epoch).unwrap();
        let report = present_terrain(terrain.as_mut(), &arena, token2, state2.epoch).unwrap();
        if report.live_sections == 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "re-entry section never went live"
        );
        thread::sleep(POLL_STEP);
    }
    assert!(!script.live_ids().is_empty());
    terrain.take();
    assert!(terrain.is_none());
    assert!(script.live_ids().is_empty());
    assert!(!script.allocated().is_empty());
}

#[test]
fn core_arena_close_all_isolates_panic_and_drop_closes_remaining_slots() {
    let mut arena = CoreArena::new();
    let (panicking_endpoint, panicking_state) = StubEndpoint::new();
    let (healthy_endpoint, healthy_state) = StubEndpoint::new();
    panicking_state.panic_on_close.set(true);

    let first = arena
        .open_with_endpoint(&open_spec(), Box::new(panicking_endpoint))
        .unwrap();
    let second = arena
        .open_with_endpoint(&open_spec(), Box::new(healthy_endpoint))
        .unwrap();

    assert_eq!(arena.close_all(), Err(ClientError::Internal));
    assert_eq!(panicking_state.close_calls.get(), 1);
    assert_eq!(healthy_state.close_calls.get(), 1);
    assert_eq!(arena.releases(), 1);
    assert_eq!(arena.visible_frame(second), Err(ClientError::InvalidState));
    assert!(arena.family_table(first).is_ok());

    panicking_state.panic_on_close.set(false);
    drop(arena);
    assert_eq!(panicking_state.close_calls.get(), 2);
}
