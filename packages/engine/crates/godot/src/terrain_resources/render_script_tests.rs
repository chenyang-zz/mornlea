use super::{RenderBackend, TerrainMaterials, TerrainRenderer};
use crate::abi;
use crate::quad_decode::SurfaceGeometry;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

pub(crate) const SCRIPT_SCENARIO: Rid = Rid::new(900_000);
pub(crate) const SCRIPT_OPAQUE: Rid = Rid::new(900_001);
pub(crate) const SCRIPT_CUTOUT: Rid = Rid::new(900_002);
pub(crate) const SCRIPT_WATER: Rid = Rid::new(900_003);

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

struct ScriptState {
    next_rid: u64,
    allocated: Vec<u64>,
    live: BTreeSet<u64>,
    events: Vec<ScriptEvent>,
    fail_mesh_create: bool,
    fail_surface_in: Option<usize>,
    fail_instance: bool,
}

impl ScriptState {
    fn allocate(&mut self) -> Rid {
        self.next_rid += 1;
        let rid = Rid::new(self.next_rid);
        self.live.insert(self.next_rid);
        self.allocated.push(self.next_rid);
        rid
    }
}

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

    pub(crate) fn fail_mesh_create(&self) {
        self.state.borrow_mut().fail_mesh_create = true;
    }

    pub(crate) fn fail_surface_in(&self, remaining: usize) {
        self.state.borrow_mut().fail_surface_in = Some(remaining);
    }

    pub(crate) fn fail_instance(&self) {
        self.state.borrow_mut().fail_instance = true;
    }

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

    pub(crate) fn allocated(&self) -> Vec<u64> {
        self.state.borrow().allocated.clone()
    }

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
