//! The movement of things on this machine's graphics card (nothing without one).

use super::*;
use crate::render::tests::cull::{part, setup};
use crate::render::{gpu_check, Frame, MeshKind, PartDraw, Renderer};
use egui_wgpu::RenderState;

const SIZE: [u32; 2] = [320, 180];

struct World {
    r: Renderer,
    rs: RenderState,
    block: PartDraw,
    cam: Vec3,
    look: Vec3,
}

impl World {
    /// A wall 20 studs ahead, with nothing else in view.
    fn new() -> Option<World> {
        let (mut r, rs, block) = setup()?;
        r.motion.asked = true;
        r.set_item(Ref::new(), vec![part(block, MeshKind::Block, Vec3::new(0.0, 0.0, -21.0), Vec3::new(90.0, 60.0, 2.0))]);
        Some(World { r, rs, block, cam: Vec3::ZERO, look: Vec3::NEG_Z })
    }

    fn view_proj(&self) -> Mat4 {
        Mat4::perspective_infinite_reverse_rh(1.0, 16.0 / 9.0, 0.1) * Mat4::look_to_rh(Vec3::ZERO, self.look, Vec3::Y)
    }

    /// Where a point of the world is on the screen now, in pixels.
    fn on_screen(&self, p: Vec3) -> glam::Vec2 {
        let c = self.view_proj() * (p - self.cam).extend(1.0);
        glam::vec2((c.x / c.w * 0.5 + 0.5) * SIZE[0] as f32, (0.5 - c.y / c.w * 0.5) * SIZE[1] as f32)
    }

    fn draw(&mut self) {
        let mut globals: crate::render::Globals = bytemuck::Zeroable::zeroed();
        globals.view_proj = self.view_proj().to_cols_array_2d();
        globals.cam_pos = self.cam.extend(0.0).to_array();
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: self.view_proj() * Mat4::from_translation(-self.cam),
            fov_y: 1.0,
            lights: &[],
            shadows: false,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(self.cam, self.look, [0.5 * 16.0 / 9.0, 0.5], Vec3::Y, 0.2),
            lines: &[],
            sky: false,
            water: Default::default(),
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        self.r.render(&self.rs, SIZE, &frame);
        self.r.finish_frame(&self.rs);
        crate::render_thread::wait();
    }

    /// The movement at a point of the screen, in pixels.
    fn at(&self, p: glam::Vec2) -> glam::Vec2 {
        let all = self.r.motion.pixels(&self.rs.device, &self.rs.queue).unwrap();
        all[p.y as usize * SIZE[0] as usize + p.x as usize].into()
    }
}

#[track_caller]
fn near(a: glam::Vec2, b: glam::Vec2) {
    assert!((a - b).length() < 0.05, "{a} isn't {b}");
}

#[test]
fn a_still_world_moves_with_the_camera() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    w.draw();
    near(w.at(glam::vec2(100.0, 60.0)), glam::Vec2::ZERO);
    let point = Vec3::new(4.0, 2.0, -20.0);
    let before = w.on_screen(point);
    w.cam = Vec3::new(0.6, -0.2, -0.9);
    w.look = Vec3::new(0.05, 0.02, -1.0).normalize();
    w.draw();
    let now = w.on_screen(point);
    assert!((before - now).length() > 3.0);
    near(w.at(now), before - now);
}

#[test]
fn what_moves_has_its_own_movement() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let mover = Ref::new();
    let at = |x: f32, turn: f32| Xform { pos: Vec3::new(x, 0.0, -12.0), rot: glam::Mat3::from_rotation_z(turn) };
    let block = part(w.block, MeshKind::Block, Vec3::new(0.0, 0.0, -12.0), Vec3::splat(4.0));
    w.r.set_item(mover, vec![block]);
    w.draw();
    // (drawn for the first time: nothing to have moved from)
    near(w.at(glam::vec2(160.0, 90.0)), glam::Vec2::ZERO);
    w.draw();
    w.cam = Vec3::new(0.0, 0.3, 0.0);
    // A corner of its front, before and after it goes aside and turns.
    let corner = Vec3::new(1.5, 1.5, 2.0);
    let (old, new) = (at(0.0, 0.0), at(0.8, 0.2));
    let before = {
        let c = w.view_proj() * (old.pos + old.rot * corner).extend(1.0);
        glam::vec2((c.x / c.w * 0.5 + 0.5) * SIZE[0] as f32, (0.5 - c.y / c.w * 0.5) * SIZE[1] as f32)
    };
    assert!(w.r.move_item(mover, old, new));
    w.draw();
    let now = w.on_screen(new.pos + new.rot * corner);
    let here = now.floor() + 0.5;
    let got = w.at(here);
    assert!((got - (before - now)).length() < 0.25, "{got} isn't {}", before - now);
    // The wall beside it moves with the camera only.
    let wall = w.at(glam::vec2(20.0, 90.0));
    assert!(wall.x.abs() < 0.05 && wall.y < -1.0, "{wall}");
    // And once it stands still, so does its movement.
    w.draw();
    near(w.at(here), glam::Vec2::ZERO);
}

#[test]
fn a_changed_part_that_stays_put_does_not_move() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let r = Ref::new();
    let block = part(w.block, MeshKind::Block, Vec3::new(0.0, 0.0, -12.0), Vec3::splat(4.0));
    w.r.set_item(r, vec![block]);
    w.draw();
    // Two changes in one frame: where the last frame had it counts.
    w.r.set_item(r, vec![PartDraw { xf: Xform { pos: Vec3::new(3.0, 0.0, -12.0), ..block.xf }, ..block }]);
    w.r.set_item(r, vec![PartDraw { color: [1.0, 0.0, 0.0], ..block }]);
    w.draw();
    near(w.at(glam::vec2(160.0, 90.0)), glam::Vec2::ZERO);
}

#[test]
fn nothing_is_kept_while_nobody_asks() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    w.draw();
    assert!(w.r.motion.texture().is_some());
    (w.r.motion.asked, w.r.motion.wanted) = (false, false);
    let r = Ref::new();
    let block = part(w.block, MeshKind::Block, Vec3::new(0.0, 0.0, -12.0), Vec3::splat(4.0));
    w.r.set_item(r, vec![block]);
    w.r.set_item(r, vec![block]);
    assert_eq!(w.r.motion.changed().count(), 0);
    w.draw();
    assert!(w.r.motion.texture().is_none());
}

#[test]
fn a_bending_mesh_moves_with_its_bones() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    // A square facing the camera, hung on one bone.
    let corners = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    let base = crate::skin::Base {
        positions: corners.map(|[x, y]| Vec3::new(x, y, 0.0)).to_vec(),
        normals: vec![Vec3::Z; 6],
        uvs: vec![],
        colors: vec![],
        extent: Vec3::ONE,
        center: Vec3::ZERO,
        skin: renge_core::mesh::Skin {
            bones: vec![],
            corner_bones: vec![[0; 4]; 6],
            corner_weights: vec![[1.0, 0.0, 0.0, 0.0]; 6],
            corner_vertex: vec![],
            vertex_bones: vec![],
            vertex_weights: vec![],
        },
        firsts: vec![],
        corner_unique: vec![],
        facs: None,
        whole: true,
    };
    let r = Ref::new();
    let mut slot = None;
    let mut bend = |w: &mut World, x: f32| {
        let palette = [Xform { pos: Vec3::new(x, 0.0, 0.0), rot: glam::Mat3::IDENTITY }];
        let req = crate::skin_gpu::Request { key: "square", base: &base, palette: &palette, scale: Vec3::splat(4.0), origin: Vec3::ZERO };
        slot = Some(w.r.skin_mesh(&w.rs.device, &w.rs.queue, slot, &req));
        let d = part(w.block, MeshKind::Block, Vec3::new(0.0, 0.0, -10.0), Vec3::splat(4.0));
        w.r.set_item(r, vec![PartDraw { custom_mesh: slot, ..d }]);
        w.draw();
    };
    bend(&mut w, 0.0);
    bend(&mut w, 0.0);
    near(w.at(glam::vec2(160.0, 90.0)), glam::Vec2::ZERO);
    bend(&mut w, 0.5);
    let step = w.on_screen(Vec3::new(0.0, 0.0, -10.0)) - w.on_screen(Vec3::new(0.5, 0.0, -10.0));
    near(w.at(glam::vec2(165.0, 90.0)), step);
    near(w.at(glam::vec2(20.0, 90.0)), glam::Vec2::ZERO);
    // Held there, it stands still again.
    w.draw();
    near(w.at(glam::vec2(165.0, 90.0)), glam::Vec2::ZERO);
}

#[test]
fn half_floats_are_read_right() {
    for (bits, want) in [(0x3c00u16, 1.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0001, 5.960_464_5e-8), (0, 0.0)] {
        let [a, b] = bits.to_le_bytes();
        assert_eq!(half(a, b), want);
    }
}

#[test]
fn how_far_away_a_still_point_was() {
    let near = renge_core::mech::NEAR;
    let seen = |cam: Vec3, turn: f32| {
        let view = Mat4::from_rotation_x(turn * 0.4) * Mat4::from_rotation_y(turn);
        Seen {
            view_proj: Mat4::perspective_infinite_reverse_rh(1.2, 1.5, near) * view,
            cam,
            sway: 0.0,
            time: 0.0,
            wave: [0.0; 4],
        }
    };
    let (was, now) = (seen(Vec3::new(3.0, 5.0, -2.0), 0.1), seen(Vec3::new(4.0, 5.5, -3.0), 0.35));
    let k = depth_was(reproject(&now, &was));
    for point in [Vec3::new(2.0, 3.0, -30.0), Vec3::new(-20.0, 8.0, -60.0), Vec3::new(5.0, 1.0, -12.0)] {
        let clip = now.view_proj * (point - now.cam).extend(1.0);
        let (x, y) = (clip.x / clip.w, clip.y / clip.w);
        let far = clip.w * (x * k[0] + y * k[1] + k[3]) + k[2];
        let truth = (was.view_proj * (point - was.cam).extend(1.0)).w;
        assert!((far - truth).abs() < 0.01, "{point}: {far} instead of {truth}");
    }
}
