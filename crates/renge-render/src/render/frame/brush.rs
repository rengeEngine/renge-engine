//! Draws runs of instances, binding a mesh or texture only when it changes.

use super::*;

pub(super) struct Brush<'a> {
    meshes: &'a [Mesh],
    fine_meshes: &'a [Mesh],
    shaders: &'a custom::CustomShaders,
    textures: &'a [wgpu::BindGroup],
    lods: MeshLodView,
    /// This frame's instances (`instance_buf`).
    raw: &'a [InstanceRaw],
    /// The mesh (slot 0 vertices and indices) and texture (group 1) the
    /// current pass has bound, so runs of one mesh across cells bind it
    /// once. `unbind` whenever a pass begins or anything else binds those.
    bound_mesh: Bound,
    bound_tex: std::cell::Cell<usize>,
    /// Draw calls made, but for the uncounted.
    pub(super) calls: std::cell::Cell<usize>,
}

impl<'a> Brush<'a> {
    pub(super) fn new(
        meshes: &'a [Mesh],
        fine_meshes: &'a [Mesh],
        shaders: &'a custom::CustomShaders,
        textures: &'a [wgpu::BindGroup],
        lods: MeshLodView,
        raw: &'a [InstanceRaw],
    ) -> Self {
        Brush {
            meshes, fine_meshes, shaders, textures, lods, raw,
            bound_mesh: std::cell::Cell::new(UNBOUND),
            bound_tex: std::cell::Cell::new(usize::MAX),
            calls: std::cell::Cell::new(0),
        }
    }

    pub(super) fn unbind(&self) {
        self.bound_mesh.set(UNBOUND);
        self.bound_tex.set(usize::MAX);
    }

    pub(super) fn count(&self) {
        self.calls.set(self.calls.get() + 1);
    }

    /// How coarse a mesh a run of `instance_buf` is drawn with.
    pub(super) fn lod(&self, key: (usize, usize), range: std::ops::Range<u32>) -> usize {
        mesh_of(self.meshes, self.fine_meshes, self.shaders, key)
            .map_or(0, |mesh| mesh.scene_lod(self.lods, &self.raw[range.start as usize..range.end as usize]))
    }

    /// One instanced draw for a run of (mesh, texture).
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>, lod: usize) {
        let instances = u64::from(range.end - range.start);
        let Some(triangles) = self.bind_and_draw(pass, key, range, lod) else { return };
        renge_core::bench::perf::draw(renge_core::bench::perf::SCENE, 1, triangles * instances);
        draw_top::add(0, key.0, triangles, instances);
        self.count();
    }

    /// As `draw`, for the passes that aren't the picture itself (the probe's
    /// faces, depth): left out of the counts of what is drawn.
    pub(super) fn draw_uncounted(&self, pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>, lod: usize) {
        self.bind_and_draw(pass, key, range, lod);
    }

    /// As `draw`, for a run of `instance_buf`.
    pub(super) fn draw_moving(&self, pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>) {
        self.draw(pass, key, range.clone(), self.lod(key, range));
    }

    pub(super) fn draw_moving_uncounted(&self, pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>) {
        self.draw_uncounted(pass, key, range.clone(), self.lod(key, range));
    }

    /// The triangles of one instance; None when there's no such mesh.
    fn bind_and_draw(&self, pass: &mut wgpu::RenderPass, key: (usize, usize), range: std::ops::Range<u32>, lod: usize) -> Option<u64> {
        let mesh = mesh_of(self.meshes, self.fine_meshes, self.shaders, key)?;
        let tex = if key_tex(key.1) < self.textures.len() { key_tex(key.1) } else { 0 };
        if self.bound_tex.get() != tex {
            pass.set_bind_group(1, &self.textures[tex], &[]);
            self.bound_tex.set(tex);
        }
        let corners = mesh.lod_corners(lod);
        let triangles = u64::from((corners.end - corners.start) / 3);
        mesh.draw_bound_range(pass, range, corners, &self.bound_mesh);
        Some(triangles)
    }
}
