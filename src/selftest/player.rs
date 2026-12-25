//! Self-test step for Classic's default player scripts in Play: the
//! PlayerModule (ControlModule + CameraModule), Animate and Health come from
//! the Studio install and drive the character and camera. Expected numbers
//! were measured in offline Studio .

use egui::{Event, Key, Modifiers, PointerButton, Vec2};
use glam::Vec3;
use rbx_dom_weak::types::{Ref, Variant};

use super::{key, SelfTest, Step};
use crate::app::Editor;
use renge_core::doc::Document;
use renge_engine::runtime::Side;

/// What the step has seen so far.
#[derive(Default)]
pub(super) struct PlayerTest {
    started: u64,
    notes: Vec<String>,
    ok: bool,
    start: Option<Vec3>,
    ground: f32,
    top: f32,
    yaw0: f32,
    /// Output lines before Play started.
    mark: usize,
}

/// The client's DataModel (shown, or waiting in other_doc).
fn client_doc(ed: &Editor) -> Option<&Document> {
    let s = ed.game.play.as_ref()?;
    if s.showing == Side::Client {
        Some(&ed.game.doc)
    } else {
        ed.game.play_other_doc()
    }
}

fn child(d: &Document, parent: Ref, name: &str) -> Option<Ref> {
    renge_core::default_scripts::child_named(d, parent, name)
}

/// (camera-to-focus distance, yaw in degrees) of the client's CurrentCamera.
fn client_camera(ed: &Editor) -> Option<(f32, f32)> {
    let d = client_doc(ed)?;
    let ws = d.workspace()?;
    let cam = match d.prop(ws, "CurrentCamera") {
        Some(Variant::Ref(c)) => c,
        _ => return None,
    };
    let cf = renge_render::scene::xform_of(d, cam)?;
    let focus = match d.prop(cam, "Focus") {
        Some(Variant::CFrame(f)) => Vec3::new(f.position.x, f.position.y, f.position.z),
        _ => return None,
    };
    let look = -cf.rot.z_axis;
    Some((
        (cf.pos - focus).length(),
        (-look.x).atan2(-look.z).to_degrees(),
    ))
}

fn character_pos(ed: &Editor) -> Option<Vec3> {
    ed.game.play.as_ref()?.character.as_ref().map(|c| c.body.pos)
}

impl SelfTest {
    /// Phases 60..=69 (68–69: the game-lock step).
    pub(super) fn tick_player(&mut self, f: u64, ed: &mut Editor) -> bool {
        let t = f.saturating_sub(self.pm.started);
        let vp = ed.game.viewport_rect;
        match self.r4.phase {
            60 => {
                ed.set_document(Document::new_place());
                ed.start_play(renge_engine::runtime::RunMode::Play);
                self.pm = PlayerTest {
                    started: f,
                    ok: true,
                    mark: ed.game.log.len(),
                    ..Default::default()
                };
                self.r4.phase = 61;
            }
            // The camera behind the player.
            61 if t >= 40 => {
                let cam = client_camera(ed);
                let errors = ed.game.log[self.pm.mark.min(ed.game.log.len())..]
                    .iter()
                    .filter(|l| matches!(l.level, crate::app::Level::Error))
                    .count();
                let start_ok = cam.is_some_and(|(d, _)| (d - 12.0).abs() < 0.1);
                self.pm.ok &= start_ok && errors == 0;
                self.pm.notes.push(format!(
                    "camera starts {:.2} studs from its focus (12); {errors} errors",
                    cam.map(|c| c.0).unwrap_or(0.0)
                ));
                self.pm.start = character_pos(ed);
                self.queue.push(key(Key::W, true, Modifiers::NONE));
                self.r4.phase = 62;
                self.pm.started = f;
            }
            // Walking: W held 1 s.
            62 if t >= 60 => {
                self.queue.push(key(Key::W, false, Modifiers::NONE));
                let walked = match (self.pm.start, character_pos(ed)) {
                    (Some(a), Some(b)) => Vec3::new(b.x - a.x, 0.0, b.z - a.z).length(),
                    _ => 0.0,
                };
                self.pm.ok &= (walked - 16.0).abs() < 1.5;
                self.pm.notes.push(format!("W for 1 s walked {walked:.1} studs (16 studs/s)"));
                self.r4.phase = 63;
                self.pm.started = f;
            }
            63 if t == 10 => {
                let y = character_pos(ed).map(|p| p.y).unwrap_or(0.0);
                self.pm.ground = y;
                self.pm.top = y;
                self.queue.push(key(Key::Space, true, Modifiers::NONE));
            }
            63 if t == 16 => self.queue.push(key(Key::Space, false, Modifiers::NONE)),
            63 if t < 60 => {
                if let Some(p) = character_pos(ed) {
                    self.pm.top = self.pm.top.max(p.y);
                }
            }
            // Jump done: wheel 3 notches out.
            63 => {
                let rise = self.pm.top - self.pm.ground;
                self.pm.ok &= (rise - 7.27).abs() < 0.5;
                self.pm.notes.push(format!(
                    "Space jumped {rise:.2} studs (7.27 at JumpPower 50)"
                ));
                self.queue.push(Event::PointerMoved(vp.center()));
                self.queue.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -3.0),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                });
                self.r4.phase = 64;
                self.pm.started = f;
            }
            // Zoomed: then right-drag 200 px to the right.
            64 if t >= 90 => {
                let (dist, yaw) = client_camera(ed).unwrap_or((0.0, 0.0));
                self.pm.ok &= (dist - 16.5).abs() < 0.1;
                self.pm.notes.push(format!(
                    "3 wheel notches out: {dist:.3} studs (16.5)"
                ));
                self.pm.yaw0 = yaw;
                self.queue.push(Event::PointerMoved(vp.center()));
                self.queue.push(Event::PointerButton {
                    pos: vp.center(),
                    button: PointerButton::Secondary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                });
                self.r4.phase = 65;
                self.pm.started = f;
            }
            65 if (4..14).contains(&t) => self.queue.push(Event::MouseMoved(Vec2::new(20.0, 0.0))),
            65 if t == 16 => {
                self.queue.push(Event::PointerButton {
                    pos: vp.center(),
                    button: PointerButton::Secondary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                });
            }
            65 if t >= 30 => {
                let (_, yaw) = client_camera(ed).unwrap_or((0.0, 0.0));
                let turned = (yaw - self.pm.yaw0 + 540.0).rem_euclid(360.0) - 180.0;
                // MOUSE_TURN in default_player_module.luau, times the setting.
                let scale = renge_core::renge_settings::play_mouse_sensitivity();
                let expected = (-200.0f32 * 0.006).to_degrees() * scale;
                self.pm.ok &= (turned - expected).abs() < 2.0;
                self.pm.notes.push(format!(
                    "right-drag 200 px turned the camera {turned:.1}° (expected {expected:.1}°, mouse setting {scale})"
                ));
                self.r4.phase = 67;
                self.pm.started = f;
            }
            // Zoom all the way in.
            67 if t == 20 => {
                self.queue.push(Event::PointerMoved(vp.center()));
                self.queue.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, 40.0),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                });
            }
            67 if t >= 110 => {
                let (dist, _) = client_camera(ed).unwrap_or((99.0, 0.0));
                let (mb, rel) = ed.game
                    .play
                    .as_ref()
                    .map(|s| (s.mouse_behavior, s.camera_relative))
                    .unwrap_or((0, false));
                let head_hidden = client_doc(ed)
                    .and_then(|d| {
                        d.workspace()
                            .and_then(|ws| child(d, ws, &ed.game.player_name()))
                            .and_then(|c| child(d, c, "Head"))
                            .map(|h| {
                                renge_render::scene::f32_of(d.dom.get_by_ref(h).and_then(|i| {
                                    i.properties
                                        .get(&rbx_dom_weak::ustr("LocalTransparencyModifier"))
                                        .cloned()
                                }))
                            })
                    })
                    .flatten()
                    .unwrap_or(0.0)
                    > 0.5;
                let fp = dist < 1.0 && mb == 1 && rel && head_hidden;
                self.pm.ok &= fp;
                self.pm.notes.push(format!(
                    "wheel all the way in: first person {fp} (distance {dist:.2}, LockCenter {}, CameraRelative {rel}, head hidden {head_hidden})",
                    mb == 1
                ));
                let errors: Vec<String> = ed.game.log[self.pm.mark.min(ed.game.log.len())..]
                    .iter()
                    .filter(|l| matches!(l.level, crate::app::Level::Error))
                    .map(|l| l.text.chars().take(160).collect())
                    .take(3)
                    .collect();
                self.pm.ok &= errors.is_empty();
                if !errors.is_empty() {
                    self.pm.notes.push(format!("errors: {errors:?}"));
                }
                self.steps.push(Step {
                    step: "player-controls",
                    passed: self.pm.ok,
                    detail: self.pm.notes.join("; "),
                });
                // Same session: the game-lock step. Out of
                // first person first (there the camera module locks by itself).
                self.queue.push(Event::PointerMoved(vp.center()));
                self.queue.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -40.0),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                });
                self.pm = PlayerTest {
                    started: f,
                    ok: true,
                    mark: ed.game.log.len(),
                    ..Default::default()
                };
                self.r4.phase = 68;
            }
            // A client script holds LockCenter every frame, as Place A does in a
            // round; the pointer then leaves the game view while the mouse
            // keeps moving.
            68 if t == 60 => {
                let err = ed.game.run_luau(
                    Side::Client,
                    r#"
                    local UIS = game:GetService("UserInputService")
                    _G.__lockMode = Enum.MouseBehavior.LockCenter
                    game:GetService("RunService"):BindToRenderStep("SelfTestLock", Enum.RenderPriority.Last.Value, function()
                        UIS.MouseBehavior = _G.__lockMode
                    end)
                    "#,
                );
                if let Some(e) = err {
                    self.pm.ok = false;
                    self.pm.notes.push(format!("lock script: {e}"));
                }
                // (off the middle, so a release that jumps there shows)
                self.queue.push(Event::PointerMoved(vp.center() + Vec2::new(60.0, 40.0)));
            }
            68 if t == 75 => {
                self.pm.yaw0 = client_camera(ed).map(|c| c.1).unwrap_or(0.0);
                // Off the view (past its bottom-right corner).
                self.queue
                    .push(Event::PointerMoved(vp.max + Vec2::new(40.0, 40.0)));
            }
            68 if (76..=95).contains(&t) => {
                self.queue.push(Event::MouseMoved(Vec2::new(12.0, 0.0)));
            }
            68 if t == 100 => {
                let held = ed.game.game_grab.is_some();
                let mb = ed.game.play.as_ref().map(|s| s.mouse_behavior).unwrap_or(0);
                let yaw = client_camera(ed).map(|c| c.1).unwrap_or(self.pm.yaw0);
                let turned = (yaw - self.pm.yaw0 + 540.0).rem_euclid(360.0) - 180.0;
                // The game's mouse is the middle of the view (where the lock
                // icon is drawn), wherever the held system cursor is.
                let centred = ed.game.lock_center_held() && ed.game.gui.pointer_override == Some(vp.center());
                let hidden = ed.game.game_cursor_hidden;
                let ok = held && mb == 1 && turned.abs() > 2.0 && centred && hidden;
                self.pm.ok &= ok;
                self.pm.notes.push(format!(
                    "LockCenter from a client script, pointer off the view: grab held {held} (MouseBehavior {mb}), camera turned {turned:.1}°, game mouse at the view's middle {centred}, system cursor hidden {hidden}"
                ));
                ed.game.cursor_log.clear();
                let err = ed.game.run_luau(
                    Side::Client,
                    "_G.__lockMode = Enum.MouseBehavior.Default",
                );
                if let Some(e) = err {
                    self.pm.ok = false;
                    self.pm.notes.push(format!("default script: {e}"));
                }
                self.r4.phase = 69;
                self.pm.started = f;
            }
            69 if t >= 20 => {
                let released = ed.game.game_grab.is_none();
                let mb = ed.game.play.as_ref().map(|s| s.mouse_behavior).unwrap_or(9);
                let log = ed.game.cursor_log.clone();
                // Let go where it is held: never put in the middle of the view
                // (a Confined grab goes back to where the lock began).
                let c = vp.center();
                let centre = format!("game-grab:restore {:.0},{:.0}", c.x, c.y);
                let ok = released
                    && mb == 0
                    && log.iter().any(|l| l == "game-grab:none")
                    && !log.iter().any(|l| *l == centre);
                self.pm.ok &= ok;
                self.pm.notes.push(format!(
                    "Default from the script: grab released {released} (MouseBehavior {mb}), cursor commands {log:?}"
                ));
                ed.stop_play();
                self.steps.push(Step {
                    step: "game-lock-center",
                    passed: self.pm.ok,
                    detail: self.pm.notes.join("; "),
                });
                self.r4.phase = 254;
            }
            _ => {}
        }
        false
    }
}
