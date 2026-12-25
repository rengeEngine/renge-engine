//! Shaders drawn on this machine's graphics card (nothing without one).

use super::*;
use crate::render::tests::cull::{part, setup};
use crate::render::{gpu_check, Frame, LightRaw, MeshKind, PartDraw, Renderer};
use egui_wgpu::RenderState;
use renge_core::shader_class::TEMPLATES;

const CAMERA: Vec3 = Vec3::new(0.0, 12.0, 24.0);

struct World {
    r: Renderer,
    rs: RenderState,
    block: PartDraw,
    item: Ref,
    shader: Ref,
    lamps: Vec<LightRaw>,
    time: f32,
}

fn look(source: &str, params: Vec<Param>) -> Look {
    Look { source: source.into(), params, textures: Default::default() }
}

fn number(name: &str, n: f32) -> Param {
    Param { name: name.into(), kind: ParamKind::Number, value: [n, 0.0, 0.0, 0.0] }
}

impl World {
    /// A gray block over a floor, seen from above.
    fn new() -> Option<World> {
        let (mut r, rs, block) = setup()?;
        let block = PartDraw { color: [0.4; 3], material: 2.0, material_id: 272, ..block };
        r.set_item(Ref::new(), vec![part(block, MeshKind::Block, Vec3::new(0.0, -0.5, 0.0), Vec3::new(80.0, 1.0, 80.0))]);
        // (beside it, so that left and right aren't the same)
        r.set_item(Ref::new(), vec![part(block, MeshKind::Block, Vec3::new(9.0, 2.0, -4.0), Vec3::splat(4.0))]);
        let mut w = World { r, rs, block, item: Ref::new(), shader: Ref::new(), lamps: Vec::new(), time: 2.0 };
        w.place();
        Some(w)
    }

    fn place(&mut self) {
        let shader = self.r.shaders.tag(self.shader);
        let d = PartDraw { shader, ..part(self.block, MeshKind::Block, Vec3::new(0.0, 4.0, 0.0), Vec3::splat(6.0)) };
        self.r.set_item(self.item, vec![d]);
    }

    fn set(&mut self, look: Look) {
        self.r.shaders.set(vec![(self.shader, Some(("Mine".into(), look)))]);
        self.place();
    }

    /// One frame in a new place's light, looking down at the block.
    fn draw(&mut self) {
        let cam = crate::camera::Camera { pos: CAMERA, yaw: 0.0, pitch: -0.36, fov_deg: 50.0, ..Default::default() };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 180.0));
        let light = [Vec3::splat(0.5); 6];
        let fl = crate::lighting::globals(&renge_core::doc::Document::new_place(), &cam, rect, 0, true, &light, &light);
        let mut globals = fl.globals;
        if !self.lamps.is_empty() {
            // Night, and each lamp with its own shadow map.
            globals.params[0] = self.lamps.len() as f32;
            globals.sun_color = [0.0; 4];
            globals.bloom[2] = 1.0;
            globals.perf[0] = 2.0;
        }
        let frame = Frame {
            globals,
            postfx: Default::default(),
            quality: None,
            cull_view_proj: cam.view_proj(rect),
            fov_y: cam.fov_deg.to_radians(),
            lights: &self.lamps,
            shadows: true,
            immediate_shadows: true,
            sun_cascades: crate::sun_shadow::cascades(cam.pos, cam.forward(), [0.83, 0.47], fl.sun, 0.2),
            lines: &[],
            sky: false,
            // (some templates are as the part is when they start)
            water: crate::water::WaterLook { time: self.time, ..Default::default() },
            clouds: None,
            probe: None,
            wireframe: false,
            adorn: &[],
        };
        self.r.render(&self.rs, [320, 180], &frame);
        self.r.finish_frame(&self.rs);
    }

    /// The picture once everything is compiled.
    fn picture(&mut self) -> Vec<u8> {
        let started = std::time::Instant::now();
        loop {
            self.draw();
            if !self.r.shaders.compiling() {
                break;
            }
            assert!(started.elapsed().as_secs() < 120, "still compiling");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // (once more with what the last one asked for)
        self.draw();
        self.r.read_frame(&self.rs).unwrap().2
    }

    fn told(&mut self) -> Vec<String> {
        self.r.shaders.take_messages().into_iter().map(|m| m.text).collect()
    }
}

/// How many pixels are clearly different.
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 8)).count()
}

const RED: &str = "fn surface(in: SurfaceInput) -> Surface { var s = part_surface(in); s.color = vec3f(0.0); s.emission = vec3f(params.Red, 0.0, 0.0); return s; }";

#[test]
fn every_template_draws() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let plain = w.picture();
    for t in TEMPLATES {
        w.r.shaders.set_screens(if t.screen { std::slice::from_ref(&w.shader) } else { &[] });
        w.shader = Ref::new();
        if t.screen {
            w.r.shaders.set_screens(&[w.shader]);
        }
        w.set(look(t.source, t.params()));
        let drawn = w.picture();
        assert_eq!(w.told(), Vec::<String>::new(), "{}", t.name);
        assert!(changed(&plain, &drawn) > 100, "{} changes nothing", t.name);
        w.r.shaders.set(vec![(w.shader, None)]);
        w.place();
        assert_eq!(changed(&plain, &w.picture()), 0, "{} leaves something behind", t.name);
    }
}

#[test]
fn values_change_without_compiling_and_mistakes_keep_what_worked() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let plain = w.picture();
    // A mistake at first: the plain part.
    w.set(look("fn surface(in: SurfaceInput) -> Surface {\n    return nothing;\n}", vec![]));
    assert_eq!(changed(&plain, &w.picture()), 0);
    let told = w.told();
    assert!(told.len() == 1 && told[0].starts_with("line 2, column 12"), "{told:?}");
    // Then it's right.
    w.set(look(RED, vec![number("Red", 1.0)]));
    let red = w.picture();
    assert!(changed(&plain, &red) > 300);
    let compiled = |w: &World| w.r.shaders.slots.iter().filter_map(|s| s.now.as_ref()).map(|p| (Arc::as_ptr(p), p.uses().len())).collect::<Vec<_>>();
    let before = compiled(&w);
    // Another value: the same pipelines, another picture.
    w.set(look(RED, vec![number("Red", 0.2)]));
    let dark = w.picture();
    assert!(changed(&red, &dark) > 300);
    assert_eq!(compiled(&w), before);
    // A mistake now keeps the last one that worked, whatever it is.
    for bad in ["", "fn surface(", "\u{0}\u{1}\u{7f}é", "fn surface(in: SurfaceInput) -> f32 { return 1.0; }", "fn screen(in: ScreenInput) -> vec4f { return in.color; }", "fn helper() {}"] {
        w.set(look(bad, vec![number("Red", 0.2)]));
        assert_eq!(changed(&dark, &w.picture()), 0, "{bad:?}");
        assert_eq!(w.told().len(), 1, "{bad:?}");
    }
}

#[test]
fn shaders_that_look_the_same_share_a_place() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let many: Vec<Ref> = (0..300).map(|_| Ref::new()).collect();
    let all = |red: f32| many.iter().map(|r| (*r, Some(("Mine".to_owned(), look(RED, vec![number("Red", red)]))))).collect::<Vec<_>>();
    assert_eq!(w.r.shaders.set(all(1.0)).len(), 300);
    w.picture();
    assert_eq!(w.r.shaders.slots.len(), 1);
    // All of them changed by one loop: they stay together, no part is redone.
    assert!(w.r.shaders.set(all(0.5)).is_empty());
    // One leaves; its new place draws with what's compiled already.
    let one = vec![(many[7], Some(("Mine".to_owned(), look(RED, vec![number("Red", 0.1)]))))];
    assert_eq!(w.r.shaders.set(one), vec![many[7]]);
    assert_eq!(place(w.r.shaders.tag(many[7])), 2);
    assert!(w.r.shaders.slots[1].now.is_some());
    // More values than there are places: told, not drawn, nothing breaks.
    let each = many.iter().enumerate().map(|(i, r)| (*r, Some(("Mine".to_owned(), look(RED, vec![number("Red", i as f32)]))))).collect();
    w.r.shaders.set(each);
    w.picture();
    assert_eq!(w.r.shaders.slots.len(), MOST);
    assert!(w.told().iter().any(|m| m.contains("more than 255")));
    w.r.shaders.set(many.iter().map(|r| (*r, None)).collect());
    assert!(w.r.shaders.is_empty());
}

#[test]
fn moved_points_and_holes_reach_the_shadow() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let plain = w.picture();
    let up = "fn vertex(in: VertexInput) -> vec3f { return in.position + vec3f(0.0, params.Up, 0.0); }";
    w.set(look(up, vec![number("Up", 6.0)]));
    let high = w.picture();
    assert!(changed(&plain, &high) > 300, "the points stay where they were");
    let side = "fn vertex(in: VertexInput) -> vec3f { return in.position * vec3f(1.0, 1.0, 2.2); }";
    w.set(look(side, vec![]));
    assert!(changed(&plain, &w.picture()) > 300);
    let gone = "fn surface(in: SurfaceInput) -> Surface { discard; return part_surface(in); }";
    w.set(look(gone, vec![]));
    let gone = w.picture();
    w.r.set_item(w.item, vec![]);
    let empty = w.picture();
    assert_eq!(changed(&gone, &empty), 0, "a part with nothing but holes leaves a shadow");
}

#[test]
fn moved_points_and_holes_reach_a_lamps_shadow() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    if !w.r.has_local_light_shadows() {
        return;
    }
    let lamp = |shadow: f32| LightRaw {
        pos_range: [-7.0, 14.0, 3.0, 50.0],
        color: [4.0, 4.0, 4.0, 0.0],
        dir: [0.0, -1.0, 0.0, 0.0],
        surface_u: [1.0, 0.0, 0.0, 0.0],
        surface_v: [0.0, 0.0, 1.0, 0.0],
        extra: [0.0, 0.0, shadow, if shadow > 0.0 { 0.0 } else { -1.0 }],
    };
    w.lamps = vec![lamp(0.0)];
    let without = w.picture();
    w.lamps = vec![lamp(1.0)];
    let seen = changed(&without, &w.picture());
    assert!(seen > 100, "the lamp has no shadow to look at: {seen}");
    // Moved by its shader, or really there: the same.
    w.set(look("fn vertex(in: VertexInput) -> vec3f { return in.position + vec3f(3.0, 1.0, 0.0); }", vec![]));
    let moved = w.picture();
    let there = part(w.block, MeshKind::Block, Vec3::new(3.0, 5.0, 0.0), Vec3::splat(6.0));
    w.r.set_item(w.item, vec![there]);
    let there = w.picture();
    let off = changed(&moved, &there);
    assert!(off < seen / 10, "{off} pixels aren't where they would be, of {seen}");
    w.set(look("fn surface(in: SurfaceInput) -> Surface { discard; return part_surface(in); }", vec![]));
    let gone = w.picture();
    w.r.set_item(w.item, vec![]);
    assert_eq!(changed(&gone, &w.picture()), 0, "a part with nothing but holes leaves a shadow");
}

#[test]
fn screen_shaders_run_one_after_another() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    let plain = w.picture();
    let (a, b) = (Ref::new(), Ref::new());
    let mut set = |w: &mut World, r: Ref, code: &str| w.r.shaders.set(vec![(r, Some(("Over".into(), look(code, vec![]))))]);
    w.r.shaders.set_screens(&[a, b]);
    // Turned over twice is the picture as it was.
    let over = "fn screen(in: ScreenInput) -> vec4f { return scene_color(vec2f(1.0 - in.uv.x, in.uv.y)); }";
    set(&mut w, a, over);
    let once = w.picture();
    assert!(changed(&plain, &once) > 100);
    set(&mut w, b, over);
    assert_eq!(changed(&plain, &w.picture()), 0);
    set(&mut w, b, "fn screen(in: ScreenInput) -> vec4f { return vec4f(1.0, 0.0, 0.0, 1.0); }");
    let red = w.picture();
    assert!(red.chunks_exact(4).all(|p| p == [255, 0, 0, 255]), "{:?}", &red[..4]);
    // One for parts, here: told, and the picture is left alone.
    set(&mut w, b, RED.replace("params.Red", "1.0").as_str());
    w.picture();
    assert!(w.told().iter().any(|m| m.contains("screen function")));
    w.r.shaders.set_screens(&[]);
    assert_eq!(changed(&plain, &w.picture()), 0);
}

#[test]
fn a_shader_that_moves_points_tells_how_far() {
    let _guard = gpu_check::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut w) = World::new() else { return };
    w.r.motion.asked = true;
    w.set(look("fn vertex(in: VertexInput) -> vec3f { return in.position + vec3f(TIME - 2.0, 0.0, 0.0); }", vec![]));
    // (its movement is compiled once something was drawn with it)
    w.picture();
    w.picture();
    for slot in &w.r.shaders.slots {
        for (u, made) in slot.now.as_ref().unwrap().uses().iter() {
            assert!(matches!(made, Made::Ready(_)), "{u:?}: {}", if let Made::Failed(why) = made { why } else { "waiting" });
        }
    }
    let still = w.r.motion.pixels(&w.rs.device, &w.rs.queue).unwrap();
    assert!(still.iter().all(|m| m[0].abs() + m[1].abs() < 0.01));
    w.time = 2.5;
    w.draw();
    let moved = w.r.motion.pixels(&w.rs.device, &w.rs.queue).unwrap();
    // Half a stud to the right, some 22 studs away: the way back is to the left.
    let middle = moved[84 * 320 + 160];
    assert!((-6.0..-3.0).contains(&middle[0]) && middle[1].abs() < 0.2, "{middle:?}");
    // Only the block itself.
    let share = moved.iter().filter(|m| m[0] < -1.0).count() as f32 / moved.len() as f32;
    assert!((0.03..0.3).contains(&share), "{share}");
}
