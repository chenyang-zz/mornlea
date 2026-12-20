use super::*;

impl ServerRenderBackend {
    fn server() -> Gd<RenderingServer> {
        RenderingServer::singleton()
    }

    fn on_main_thread() -> bool {
        godot::init::is_main_thread()
    }
}

impl RenderBackend for ServerRenderBackend {
    fn mesh_create(&self) -> Result<Rid, u32> {
        if !Self::on_main_thread() {
            return Err(abi::STATUS_INTERNAL);
        }
        let mut server = Self::server();
        let mesh = server.mesh_create();
        if mesh.is_valid() {
            Ok(mesh)
        } else {
            Err(abi::STATUS_INTERNAL)
        }
    }

    fn mesh_add_surface(
        &self,
        mesh: Rid,
        surface: &SurfaceGeometry,
        material: Rid,
    ) -> Result<(), u32> {
        if !Self::on_main_thread() {
            return Err(abi::STATUS_INTERNAL);
        }
        // The table skips empty surface classes; reaching this with an
        // empty geometry would submit a degenerate Godot surface.
        if surface.vertices.is_empty() || surface.indices.is_empty() {
            return Err(abi::STATUS_INPUT_REJECTED);
        }
        if let Some(pass) = &self.software
            && material != self.materials[2].get_rid()
        {
            if !surface.vertices.len().is_multiple_of(4) {
                return Err(abi::STATUS_INPUT_REJECTED);
            }
            pass.scene.borrow_mut().stage(
                mesh,
                &surface.vertices,
                material == self.materials[1].get_rid(),
            );
            return Ok(());
        }
        let arrays = build_surface_arrays(surface);
        let mut server = Self::server();
        let before = server.mesh_get_surface_count(mesh);
        server
            .mesh_add_surface_from_arrays_ex(mesh, PrimitiveType::TRIANGLES, &arrays)
            .compress_format(custom0_format_flags())
            .done();
        let after = server.mesh_get_surface_count(mesh);
        // The low-level call returns nothing; a surface count that did not
        // grow by exactly one means Godot rejected the arrays.
        if after != before + 1 {
            return Err(abi::STATUS_INTERNAL);
        }
        server.mesh_surface_set_material(mesh, after - 1, material);
        Ok(())
    }

    fn instance_create(
        &self,
        mesh: Rid,
        scenario: Rid,
        transform: Transform3D,
    ) -> Result<Rid, u32> {
        if !Self::on_main_thread() {
            return Err(abi::STATUS_INTERNAL);
        }
        let mut server = Self::server();
        let instance = server.instance_create();
        if instance.is_invalid() {
            return Err(abi::STATUS_INTERNAL);
        }
        if let Some(pass) = &self.software {
            pass.scene
                .borrow_mut()
                .place(mesh, transform.origin.to_array());
            // Only water needs a spatial mesh on the Apple software driver.
            if server.mesh_get_surface_count(mesh) == 0 {
                return Ok(instance);
            }
        }
        // The three registrations report misuse through Godot's own error
        // log and have no decodable failure; the valid instance RID is the
        // caller's to free either way.
        server.instance_set_base(instance, mesh);
        server.instance_set_scenario(instance, scenario);
        server.instance_set_transform(instance, transform);
        Ok(instance)
    }

    fn free_rid(&self, rid: Rid) {
        if !Self::on_main_thread() {
            // A wrong-thread free must never touch the engine; refuse it
            // loudly instead of racing the render thread. The scripted
            // backend treats any unaccounted free as a test failure, so a
            // table bug that reaches this branch is caught in tests.
            godot_error!("[mornlea-terrain] refusing off-main-thread RID free");
            return;
        }
        if let Some(pass) = &self.software {
            pass.scene.borrow_mut().remove(rid);
        }
        Self::server().free_rid(rid);
    }
}
