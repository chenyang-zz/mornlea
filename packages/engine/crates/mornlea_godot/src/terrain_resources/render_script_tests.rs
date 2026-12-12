use super::{RenderBackend, TerrainMaterials, TerrainRenderer};
use crate::abi;
use crate::quad_decode::SurfaceGeometry;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// Borrowed caller-owned RIDs, far above the scripted allocator's
/// range so an accidental table free of them cannot alias an
/// allocated fake RID.
pub(crate) const SCRIPT_SCENARIO: Rid = Rid::new(900_000);
pub(crate) const SCRIPT_OPAQUE: Rid = Rid::new(900_001);
pub(crate) const SCRIPT_CUTOUT: Rid = Rid::new(900_002);
pub(crate) const SCRIPT_WATER: Rid = Rid::new(900_003);

/// One recorded backend interaction; tests assert on the event
/// history to prove submission order, material wiring, instance
/// origins, and the free sequence.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScriptEvent {
    MeshCreated {
        mesh: Rid,
    },
    SurfaceAdded {
        mesh: Rid,
        vertices: usize,
        material: Rid,
    },
    InstanceCreated {
        mesh: Rid,
        scenario: Rid,
        origin: Transform3D,
    },
    Freed {
        rid: Rid,
    },
}

/// The mutable half of the scripted backend.
struct ScriptState {
    next_rid: u64,
    allocated: Vec<u64>,
    live: BTreeSet<u64>,
    events: Vec<ScriptEvent>,
    fail_mesh_create: bool,
    /// Fail the mesh_add_surface call when this many surface calls
    /// remain; each successful call spends one.
    fail_surface_in: Option<usize>,
    fail_instance: bool,
}

impl ScriptState {
    /// Monotonic fake RID allocation; ids are never reused.
    fn allocate(&mut self) -> Rid {
        self.next_rid += 1;
        let rid = Rid::new(self.next_rid);
        self.live.insert(self.next_rid);
        self.allocated.push(self.next_rid);
        rid
    }
}

/// A scripted render backend shared with the test through an `Rc`, in
/// the bridge's `ScriptedCore` style: the renderer owns its boxed
/// copy while the test keeps scripting and inspecting the same
/// state. The backend doubles as the correctness oracle — freeing an
/// unknown or already-freed RID, or submitting to a freed mesh,
/// panics with a named message, so every test using it proves the
/// absence of double frees, leaks into the engine, and
/// use-after-free.
#[derive(Clone)]
pub(crate) struct ScriptedBackend {
    state: Rc<RefCell<ScriptState>>,
}

impl ScriptedBackend {
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(ScriptState {
                next_rid: 0,
                allocated: Vec::new(),
                live: BTreeSet::new(),
                events: Vec::new(),
                fail_mesh_create: false,
                fail_surface_in: None,
                fail_instance: false,
            })),
        }
    }

    /// Make the next mesh allocation fail once.
    pub(crate) fn fail_mesh_create(&self) {
        self.state.borrow_mut().fail_mesh_create = true;
    }

    /// Make the `remaining`-th surface submission from now fail
    /// (0 = the very next one); earlier calls succeed.
    pub(crate) fn fail_surface_in(&self, remaining: usize) {
        self.state.borrow_mut().fail_surface_in = Some(remaining);
    }

    /// Make the next instance registration fail once.
    pub(crate) fn fail_instance(&self) {
        self.state.borrow_mut().fail_instance = true;
    }

    /// Clear every injected failure.
    pub(crate) fn recover(&self) {
        let mut state = self.state.borrow_mut();
        state.fail_mesh_create = false;
        state.fail_surface_in = None;
        state.fail_instance = false;
    }

    pub(crate) fn events(&self) -> Vec<ScriptEvent> {
        self.state.borrow().events.clone()
    }

    pub(crate) fn is_alive(&self, rid: Rid) -> bool {
        self.state.borrow().live.contains(&rid.to_u64())
    }

    /// The freed RID ids in free order.
    pub(crate) fn free_history(&self) -> Vec<u64> {
        self.state
            .borrow()
            .events
            .iter()
            .filter_map(|event| match event {
                ScriptEvent::Freed { rid } => Some(rid.to_u64()),
                _ => None,
            })
            .collect()
    }

    /// Every id the backend ever allocated, in allocation order.
    pub(crate) fn allocated(&self) -> Vec<u64> {
        self.state.borrow().allocated.clone()
    }

    /// The ids still holding a live fake resource.
    pub(crate) fn live_ids(&self) -> Vec<u64> {
        self.state.borrow().live.iter().copied().collect()
    }

    pub(crate) fn renderer(&self) -> TerrainRenderer {
        TerrainRenderer::new(
            Box::new(self.clone()),
            SCRIPT_SCENARIO,
            TerrainMaterials {
                opaque: SCRIPT_OPAQUE,
                cutout: SCRIPT_CUTOUT,
                water: SCRIPT_WATER,
            },
        )
    }

    /// One scripted renderer plus the shared script handle, the
    /// seam-test assembly shared by the table and budget suites.
    pub(crate) fn scripted_renderer() -> (TerrainRenderer, ScriptedBackend) {
        let backend = ScriptedBackend::new();
        let renderer = backend.renderer();
        (renderer, backend)
    }
}

impl RenderBackend for ScriptedBackend {
    fn mesh_create(&self) -> Result<Rid, u32> {
        let mut state = self.state.borrow_mut();
        if state.fail_mesh_create {
            state.fail_mesh_create = false;
            return Err(abi::STATUS_INTERNAL);
        }
        let mesh = state.allocate();
        state.events.push(ScriptEvent::MeshCreated { mesh });
        Ok(mesh)
    }

    fn mesh_add_surface(
        &self,
        mesh: Rid,
        surface: &SurfaceGeometry,
        material: Rid,
    ) -> Result<(), u32> {
        let mut state = self.state.borrow_mut();
        assert!(
            state.live.contains(&mesh.to_u64()),
            "surface submitted to a freed or unknown mesh {}",
            mesh.to_u64()
        );
        if let Some(remaining) = state.fail_surface_in {
            if remaining == 0 {
                state.fail_surface_in = None;
                return Err(abi::STATUS_INTERNAL);
            }
            state.fail_surface_in = Some(remaining - 1);
        }
        state.events.push(ScriptEvent::SurfaceAdded {
            mesh,
            vertices: surface.vertices.len(),
            material,
        });
        Ok(())
    }

    fn instance_create(
        &self,
        mesh: Rid,
        scenario: Rid,
        transform: Transform3D,
    ) -> Result<Rid, u32> {
        let mut state = self.state.borrow_mut();
        assert!(
            state.live.contains(&mesh.to_u64()),
            "instance registered on a freed or unknown mesh {}",
            mesh.to_u64()
        );
        if state.fail_instance {
            state.fail_instance = false;
            return Err(abi::STATUS_INTERNAL);
        }
        let instance = state.allocate();
        state.events.push(ScriptEvent::InstanceCreated {
            mesh,
            scenario,
            origin: transform,
        });
        Ok(instance)
    }

    fn free_rid(&self, rid: Rid) {
        let mut state = self.state.borrow_mut();
        let id = rid.to_u64();
        assert!(
            state.live.remove(&id),
            "double free or foreign RID {id}: the table may free only RIDs it allocated"
        );
        state.events.push(ScriptEvent::Freed { rid });
    }
}
