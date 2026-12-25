//! What a world step has to know besides rapier's own state: the bodies another
//! peer simulates, the ones a pause holds still, and how fast fixed surfaces move.
use super::*;

/// In a terrain chunk's `user_data`: its triangles have materials of their own.
pub(super) const TERRAIN_FLAG: u128 = 1 << 127;

/// A held body meets the others as a wall would (rapier's highest dominance).
const HELD_DOMINANCE: i8 = i8::MAX;

#[derive(Default)]
pub(super) struct Stepping {
    /// Bodies a connected guest simulates, with that player. They stay dynamic
    /// (scripts and ownership read them as such) but no step here moves them.
    pub remote: HashMap<rp::RigidBodyHandle, Ref>,
    /// Bodies the streaming pause holds still (`set_stream_pause`).
    pub paused: HashSet<rp::RigidBodyHandle>,
    /// The exact mass record of each one-part body.
    pub mass: HashMap<rp::RigidBodyHandle, crate::solver::mass::PartMass>,
    /// Surface motion of colliders that don't move themselves (conveyors, and the
    /// platforms a prediction carries): linear, angular, centre of the turn.
    pub surfaces: HashMap<rp::ColliderHandle, (Vec3, Vec3, Vec3)>,
    /// Where the fixed colliders that were moved for this frame were put. Those with a
    /// velocity go on at it from step to step (`glide`), so that what they carry is
    /// not dropped and caught again each frame.
    pub moved: HashMap<rp::ColliderHandle, rp::Pose>,
    /// Each terrain chunk's material by triangle.
    pub terrain_mats: HashMap<rp::ColliderHandle, std::sync::Arc<Vec<u8>>>,
    /// Collider pairs (lower index first) that a constraint keeps from colliding.
    pub no_collide: rustc_hash::FxHashSet<(u32, u32)>,
    /// The next step starts from nothing: after a rollback, what the contacts and
    /// joints pushed with belongs to a moment that hasn't come yet.
    pub cold: bool,
}

/// A held body before the step, to be put back after it.
struct Held {
    body: rp::RigidBodyHandle,
    pose: rp::Pose,
    v: rp::Vector,
    w: rp::Vector,
    dominance: i8,
}

/// Rapier averages the two materials; weights other than 1, terrain and
/// characters need the hook.
pub(super) fn needs_mixing(user_data: u128) -> bool {
    user_data != 0 && user_data != hum_body::weights_data(1.0, 1.0)
}

/// The hook a collider with these materials needs.
pub(super) fn mixing_hooks(user_data: u128) -> rp::ActiveHooks {
    if needs_mixing(user_data) {
        rp::ActiveHooks::MODIFY_SOLVER_CONTACTS
    } else {
        rp::ActiveHooks::empty()
    }
}

impl Stepping {
    pub fn forget(&mut self, body: rp::RigidBodyHandle) {
        self.remote.remove(&body);
        self.paused.remove(&body);
        self.mass.remove(&body);
    }

    pub fn collides(&self, a: rp::ColliderHandle, b: rp::ColliderHandle) -> bool {
        let (a, b) = (a.into_raw_parts().0, b.into_raw_parts().0);
        self.no_collide.is_empty() || !self.no_collide.contains(&(a.min(b), a.max(b)))
    }

    /// The velocity of a surface at a point (zero for one that stands still).
    pub fn surface_velocity(&self, c: rp::ColliderHandle, at: Vec3) -> Vec3 {
        self.surfaces.get(&c).map_or(Vec3::ZERO, |&(v, w, com)| v + w.cross(at - com))
    }

    /// (`OwnerHooks::modify_solver_contacts`) What rapier doesn't know of a pair: that
    /// its surface moves, and materials it can't mix by itself.
    pub fn contact(&self, c: &mut rp::ContactModificationContext) {
        let (Some(a), Some(b)) = (c.colliders.get(c.collider1), c.colliders.get(c.collider2)) else { return };
        let (h1, h2) = (c.collider1, c.collider2);
        let Some(m) = c.rigid_mut() else { return };
        let (friction, restitution) = self.material(h1, a, m.manifold.subshape1, h2, b, m.manifold.subshape2);
        *m.friction = friction;
        *m.restitution = restitution;
        if self.surfaces.contains_key(&h1) || self.surfaces.contains_key(&h2) {
            let n = gv(m.manifold.data.normal);
            for sc in m.solver_contacts.iter_mut() {
                // (rapier drives v1 − v2 to −tangent_velocity)
                let (v1, v2) = (self.surface_velocity(h1, gv(sc.anchor1)), self.surface_velocity(h2, gv(sc.anchor2)));
                sc.tangent_velocity = rv(v1 - v2);
                // One that really sinks away leaves this much room by the step's end.
                for (h, away) in [(h1, -v1.dot(n)), (h2, v2.dot(n))] {
                    if away > 0.0 && self.moved.contains_key(&h) {
                        sc.dist += away / step_rate().0;
                    }
                }
            }
        }
    }

    /// Friction and elasticity of a pair, weighted as the parts say.
    fn material(&self, h1: rp::ColliderHandle, a: &rp::Collider, sub1: u32, h2: rp::ColliderHandle, b: &rp::Collider, sub2: u32) -> (f32, f32) {
        let of = |h: rp::ColliderHandle, c: &rp::Collider, sub: u32| {
            let ground = self.terrain_mats.get(&h).and_then(|m| m.get(sub as usize));
            if let Some(&mat) = ground {
                return mech::terrain_material_phys(mat);
            }
            let (wf, we) = if c.user_data & TERRAIN_FLAG != 0 { (1.0, 1.0) } else { hum_body::weights_of(c) };
            (c.friction(), c.restitution(), wf, we)
        };
        let (f1, e1, wf1, we1) = of(h1, a, sub1);
        let (f2, e2, wf2, we2) = of(h2, b, sub2);
        let mix = |x: f32, wx: f32, y: f32, wy: f32| if wx + wy > 1e-6 { (x * wx + y * wy) / (wx + wy) } else { 0.0 };
        (mix(f1, wf1, f2, wf2), mix(e1, we1, e2, we2))
    }

    /// Before the frame's step `n`: the moved surfaces where they are by then.
    pub fn glide(&self, world: &mut rp::PhysicsWorld, n: usize) {
        let t = n as f32 / step_rate().0;
        for (h, base) in &self.moved {
            let Some(&(v, w, com)) = self.surfaces.get(h) else { continue };
            if v == Vec3::ZERO && w == Vec3::ZERO {
                continue;
            }
            let Some(c) = world.colliders.get_mut(*h) else { continue };
            let turn = rp::Rotation::from_scaled_axis(rv(w * t));
            let at = rv(com + v * t) + turn * (base.translation - rv(com));
            c.set_position(rp::Pose::from_parts(at, turn * base.rotation));
        }
    }

    /// After the frame's steps: they are where they were put.
    pub fn settle(&mut self, world: &mut rp::PhysicsWorld) {
        self.glide(world, 0);
        self.moved.clear();
    }

    /// One rapier step. Held bodies take part in contacts with the velocity they
    /// have, can't be pushed, and are where they were when it is over. `cold`: see the field.
    pub fn step(&self, cold: bool, world: &mut rp::PhysicsWorld, hooks: &dyn rp::PhysicsHooks, events: &dyn rp::EventHandler) {
        let mut held: Vec<Held> = Vec::new();
        for &body in self.remote.keys().chain(self.paused.iter().filter(|b| !self.remote.contains_key(b))) {
            let Some(b) = world.bodies.get_mut(body).filter(|b| b.is_dynamic() && !b.is_sleeping()) else { continue };
            held.push(Held { body, pose: *b.position(), v: b.linvel(), w: b.angvel(), dominance: b.dominance_group() });
            b.set_dominance_group(HELD_DOMINANCE);
        }
        let warm = world.integration_parameters.warmstart_coefficient;
        if cold {
            world.integration_parameters.warmstart_coefficient = 0.0;
        }
        world.step_with_events(hooks, events);
        world.integration_parameters.warmstart_coefficient = warm;
        for h in held {
            let Some(b) = world.bodies.get_mut(h.body) else { continue };
            b.set_dominance_group(h.dominance);
            b.set_position(h.pose, false);
            b.set_linvel(h.v, false);
            b.set_angvel(h.w, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::{types::{CFrame, Vector3}, InstanceBuilder};

    fn cf(p: Vec3) -> CFrame {
        CFrame::new(Vector3::new(p.x, p.y, p.z), CFrame::identity().orientation)
    }

    fn part(at: Vec3, size: Vec3, anchored: bool) -> InstanceBuilder {
        InstanceBuilder::new("Part")
            .with_property("Anchored", anchored)
            .with_property("Size", Vector3::new(size.x, size.y, size.z))
            .with_property("CFrame", cf(at))
    }

    /// An anchored platform that a script moves takes what lies on it along: up as
    /// well as sideways, and it does not sink into the platform on the way.
    #[test]
    fn a_box_rides_a_scripted_lift() {
        let v = Vec3::new(4.0, 9.0, 0.0);
        let mut doc = Document::new_place();
        let ws = doc.workspace().unwrap();
        let mut at = Vec3::new(0.0, 50.0, 0.0);
        let lift = doc.dom.insert(ws, part(at, Vec3::new(16.0, 2.0, 16.0), true)
            .with_property("AssemblyLinearVelocity", Vector3::new(v.x, v.y, v.z)));
        let rider = doc.dom.insert(ws, part(at + Vec3::Y * 2.0, Vec3::splat(2.0), false)
            .with_property("AssemblyLinearVelocity", Vector3::new(v.x, v.y, v.z)));
        let mut p = Physics::new(&mut doc);
        p.set_fixed_step(true);
        for _ in 0..90 {
            at += v / 60.0;
            doc.set_prop_live(lift, ustr("CFrame"), Variant::CFrame(cf(at)));
            p.sync(&mut doc);
            p.step(&mut doc, 1.0 / 60.0);
        }
        let d = xform_of(&doc, rider).unwrap().pos - at;
        assert!((d - Vec3::Y * 2.0).length() < 0.2, "the box is at {d} from the lift");
    }

    /// Two bars on two hinges, swinging free, go on swinging.
    #[test]
    fn a_double_pendulum_goes_on_swinging() {
        let mut doc = Document::new_place();
        let ws = doc.workspace().unwrap();
        let size = Vec3::new(4.0, 1.0, 1.0);
        let at = |x: f32| Vec3::new(x, 60.0, 0.0);
        let free = |x: f32| part(at(x), size, false).with_property("CanCollide", false);
        let post = doc.dom.insert(ws, part(at(0.0), Vec3::ONE, true).with_property("CanCollide", false));
        let a = doc.dom.insert(ws, free(2.0));
        let b = doc.dom.insert(ws, free(6.0));
        // (X along the hinges' axis, out of the plane they swing in)
        let turn = rbx_dom_weak::types::Matrix3::new(Vector3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 1.0, 0.0), Vector3::new(-1.0, 0.0, 0.0));
        for (p, q, x, y) in [(post, a, 0.0, -2.0), (a, b, 2.0, -2.0)] {
            let mut att = |r, x: f32| doc.dom.insert(r, InstanceBuilder::new("Attachment")
                .with_property("CFrame", CFrame::new(Vector3::new(x, 0.0, 0.0), turn)));
            let (a0, a1) = (att(p, x), att(q, y));
            doc.dom.insert(p, InstanceBuilder::new("HingeConstraint").with_property("Attachment0", a0).with_property("Attachment1", a1));
        }
        let mut p = Physics::new(&mut doc);
        let energy = |p: &Physics| -> f32 {
            [a, b].iter().map(|&r| {
                let b = &p.world.bodies[p.body_of(r).unwrap()];
                b.kinetic_energy() + b.mass() * p.gravity * (b.center_of_mass().y - 60.0)
            }).sum()
        };
        // (From the height it falls: the most it ever has to swing with.)
        let scale = 2.0 * p.world.bodies[p.body_of(a).unwrap()].mass() * p.gravity * 4.0;
        for _ in 0..4 {
            for _ in 0..60 {
                p.sync(&mut doc);
                p.step(&mut doc, 1.0 / 60.0);
            }
            let e = energy(&p) / scale;
            assert!(e < 0.02, "gained {e}");
        }
        // (A little goes with every step; half of it is a lot.)
        let e = energy(&p) / scale;
        assert!(e > -0.6, "{e} of its swing after 4 s");
    }

    /// A joint's limits stop what it holds; they don't throw it. (A twist limit far off
    /// the straight gives back a few hundredths: rapier turns it about one end's axis.)
    #[test]
    fn limits_of_a_ball_socket_give_no_energy() {
        for (name, cone, twist, friction) in [("cone", 40.0, None, 0.0), ("twist", 180.0, Some(20.0), 0.0), ("both", 40.0, Some(20.0), 0.0), ("friction", 40.0, Some(20.0), 4.0f32)] {
            for seed in 0..12u32 {
                let mut doc = Document::new_place();
                let ws = doc.workspace().unwrap();
                doc.set_prop_live(ws, ustr("Gravity"), Variant::Float32(0.0));
                let r = |k: u32| ((seed * 7 + k * 13) as f32 * 1.7).sin();
                let limb = |x: f32, k: u32| {
                    part(Vec3::new(x, 50.0, 0.0), Vec3::new(2.0, 0.5, 0.5), false)
                        .with_property("AssemblyAngularVelocity", Vector3::new(r(k) * 8.0, r(k + 1) * 8.0, r(k + 2) * 8.0))
                };
                let a = doc.dom.insert(ws, limb(-1.0, 1));
                let b = doc.dom.insert(ws, limb(1.0, 5));
                let at = |x: f32| InstanceBuilder::new("Attachment").with_property("CFrame", Xform { pos: Vec3::X * x, rot: Mat3::IDENTITY }.to_cframe());
                let (a0, a1) = (doc.dom.insert(a, at(1.0)), doc.dom.insert(b, at(-1.0)));
                let mut j = InstanceBuilder::new("BallSocketConstraint")
                    .with_property("Attachment0", a0)
                    .with_property("Attachment1", a1)
                    .with_property("LimitsEnabled", true)
                    .with_property("UpperAngle", cone)
                    .with_property("MaxFrictionTorque", friction);
                if let Some(t) = twist {
                    j = j.with_property("TwistLimitsEnabled", true).with_property("TwistLowerAngle", -t).with_property("TwistUpperAngle", t);
                }
                doc.dom.insert(a, j);
                let mut p = Physics::new(&mut doc);
                p.set_fixed_step(true);
                let energy = |p: &Physics| -> f32 { [a, b].iter().map(|&r| p.world.bodies[p.body_of(r).unwrap()].kinetic_energy()).sum() };
                let (mut low, mut first, mut worst) = (f32::MAX, 0.0, 0.0f32);
                for i in 0..180 {
                    p.sync(&mut doc);
                    p.step(&mut doc, 1.0 / 60.0);
                    let e = energy(&p);
                    if i == 0 { first = e; }
                    low = low.min(e);
                    worst = worst.max(e - low);
                }
                assert!(worst < 0.1 * first, "{name} {seed}: gained {worst} of {first}");
            }
        }
    }

    /// A ragdoll that starts out bent and falls over bars comes to rest: nothing in it,
    /// joints, limits or the character's weightless box, pushes it up again.
    #[test]
    fn a_ragdoll_over_bars_gains_no_energy() {
        for seed in 0..8u32 {
            let r = |k: u32| ((seed * 7 + k * 13) as f32 * 1.7).sin();
            let mut doc = Document::new_place();
            let ws = doc.workspace().unwrap();
            doc.set_prop_live(ws, ustr("Gravity"), Variant::Float32(196.2));
            doc.dom.insert(ws, part(Vec3::new(0.0, -1.0, 0.0), Vec3::new(80.0, 2.0, 80.0), true));
            for (y, z) in [(3.0, 0.0), (3.0, 2.5), (6.0, 1.2), (0.6, 1.2)] {
                doc.dom.insert(ws, part(Vec3::new(0.0, y, z), Vec3::new(20.0, 0.4, 0.4), true));
            }
            let y = 9.0;
            let at = [
                (Vec3::new(0.0, y, 0.0), Vec3::new(1.1, 1.04, 0.7)),
                (Vec3::new(0.0, y + 1.04, 0.0), Vec3::new(1.25, 1.04, 0.75)),
                (Vec3::new(0.0, y + 2.1, 0.0), Vec3::new(0.95, 1.09, 0.95)),
                (Vec3::new(-1.26, y + 0.97, 0.0), Vec3::new(1.03, 0.45, 0.45)),
                (Vec3::new(-2.53, y + 0.97, 0.0), Vec3::new(1.53, 0.4, 0.4)),
                (Vec3::new(1.26, y + 0.97, 0.0), Vec3::new(1.03, 0.45, 0.45)),
                (Vec3::new(2.53, y + 0.97, 0.0), Vec3::new(1.53, 0.4, 0.4)),
                (Vec3::new(-0.29, y - 1.57, 0.0), Vec3::new(0.55, 2.1, 0.55)),
                (Vec3::new(-0.29, y - 3.77, 0.0), Vec3::new(0.5, 2.3, 0.5)),
                (Vec3::new(0.29, y - 1.57, 0.0), Vec3::new(0.55, 2.1, 0.55)),
                (Vec3::new(0.29, y - 3.77, 0.0), Vec3::new(0.5, 2.3, 0.5)),
            ];
            let joints = [
                (0, 1, Vec3::new(0.0, y + 0.52, 0.0), Vec3::Y, 30.0, 25.0),
                (1, 2, Vec3::new(0.0, y + 1.56, 0.0), Vec3::Y, 40.0, 50.0),
                (1, 3, Vec3::new(-0.744, y + 0.97, 0.0), Vec3::X, 100.0, 45.0),
                (3, 4, Vec3::new(-1.77, y + 0.97, 0.0), Vec3::X, 75.0, 10.0),
                (1, 5, Vec3::new(0.744, y + 0.97, 0.0), Vec3::X, 100.0, 45.0),
                (5, 6, Vec3::new(1.77, y + 0.97, 0.0), Vec3::X, 75.0, 10.0),
                (0, 7, Vec3::new(-0.29, y - 0.52, 0.0), Vec3::Y, 60.0, 15.0),
                (7, 8, Vec3::new(-0.29, y - 2.62, 0.0), Vec3::Y, 70.0, 5.0),
                (0, 9, Vec3::new(0.29, y - 0.52, 0.0), Vec3::Y, 60.0, 15.0),
                (9, 10, Vec3::new(0.29, y - 2.62, 0.0), Vec3::Y, 70.0, 5.0f32),
            ];
            // Bent at every joint, further than some of them go.
            let mut pose = vec![Xform { pos: Vec3::ZERO, rot: Mat3::IDENTITY }; at.len()];
            let bend = 1.2;
            for (k, &(a, b, pivot, along, cone, twist)) in joints.iter().enumerate() {
                let k = k as u32 * 3 + 20;
                let side = along.cross(Vec3::new(r(k), r(k + 7), 0.3 + r(k + 1)).normalize()).normalize_or(Vec3::Z);
                let turn = Mat3::from_axis_angle(side, (cone as f32 * bend * r(k + 2)).to_radians()) * Mat3::from_axis_angle(along, (twist * bend * r(k + 5)).to_radians());
                let up: Xform = pose[a];
                pose[b] = Xform { pos: up.pos + up.rot * (pivot - turn * pivot), rot: up.rot * turn };
            }
            let v = Vector3::new(r(1) * 5.0, 0.0, r(2) * 10.0);
            let parts: Vec<Ref> = at.iter().zip(&pose).map(|(&(p, size), x)| doc.dom.insert(ws, part(p, size, false).with_property("CFrame", Xform { pos: x.pos + x.rot * p, rot: x.rot }.to_cframe()).with_property("AssemblyLinearVelocity", v))).collect();
            let up = Mat3::from_cols(Vec3::Y, -Vec3::X, Vec3::Z);
            // The character's own box, without weight, on the light pelvis.
            let x = &pose[0];
            let root = doc.dom.insert(ws, part(at[0].0, Vec3::new(2.0, 2.0, 1.0), false)
                .with_property("CFrame", Xform { pos: x.pos + x.rot * at[0].0, rot: x.rot }.to_cframe())
                .with_property("Massless", true)
                .with_property("AssemblyLinearVelocity", v));
            doc.dom.insert(root, InstanceBuilder::new("WeldConstraint").with_property("Part0", root).with_property("Part1", parts[0]));
            for &q in &parts {
                doc.dom.insert(root, InstanceBuilder::new("NoCollisionConstraint").with_property("Part0", root).with_property("Part1", q));
            }
            for (a, b, pivot, along, cone, twist) in joints {
                let rot = if along == Vec3::Y { up } else { Mat3::IDENTITY };
                let mut att = |i: usize| doc.dom.insert(parts[i], InstanceBuilder::new("Attachment")
                    .with_property("CFrame", Xform { pos: pivot - at[i].0, rot }.to_cframe()));
                let (a0, a1) = (att(a), att(b));
                doc.dom.insert(parts[a], InstanceBuilder::new("BallSocketConstraint")
                    .with_property("Attachment0", a0)
                    .with_property("Attachment1", a1)
                    .with_property("LimitsEnabled", true)
                    .with_property("UpperAngle", cone as f32)
                    .with_property("TwistLimitsEnabled", true)
                    .with_property("TwistLowerAngle", -twist)
                    .with_property("TwistUpperAngle", twist)
                    .with_property("MaxFrictionTorque", 4f32));
                doc.dom.insert(parts[a], InstanceBuilder::new("NoCollisionConstraint").with_property("Part0", parts[a]).with_property("Part1", parts[b]));
            }
            let mut p = Physics::new(&mut doc);
            p.set_fixed_step(true);
            let energy = |p: &Physics| -> f32 { parts.iter().map(|&r| {
                let b = &p.world.bodies[p.body_of(r).unwrap()];
                b.kinetic_energy() + b.mass() * p.gravity * b.center_of_mass().y
            }).sum() };
            let mass: f32 = parts.iter().map(|&r| p.world.bodies[p.body_of(r).unwrap()].mass()).sum();
            let (mut low, mut worst) = (f32::MAX, 0.0f32);
            for _ in 0..150 {
                p.sync(&mut doc);
                p.step(&mut doc, 1.0 / 60.0);
                let e = energy(&p);
                low = low.min(e);
                worst = worst.max(e - low);
            }
            // (as the height it could be lifted by, in studs)
            let gain = worst / (mass * p.gravity);
            assert!(gain < 0.3, "{seed}: gained {gain} studs");
        }
    }

    /// Two peers that have the same things, made in another order and with something
    /// else going on far away, get the same motion to the last bit.
    #[test]
    fn peers_simulate_in_the_same_order() {
        use rbx_dom_weak::{copy_ref, types::Enum, InstanceBuilder as B};
        let wall = |i: i32| Vec3::new((i % 5) as f32 * 2.0 + (i / 5 % 2) as f32, 1.0 + (i / 5) as f32 * 2.0, 0.0);
        // The parts, what they hold (by the part's index), and the refs one peer has for them.
        let build = || {
            let mut all: Vec<(Option<usize>, InstanceBuilder)> = (0..30)
                .map(|i| part(wall(i), Vec3::splat(2.0), false).with_property("Shape", Enum::from_u32(u32::from(i % 7 != 3))))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|p| (None, p))
                .collect();
            all.push((None, part(Vec3::new(0.0, -1.0, 0.0), Vec3::new(80.0, 2.0, 80.0), true)));
            // Something that knocks the wall over, on a motor.
            all.push((None, part(Vec3::new(4.0, 14.0, 12.0), Vec3::splat(1.0), true)));
            all.push((None, part(Vec3::new(4.0, 9.0, 12.0), Vec3::new(4.0, 10.0, 1.0), false)));
            all.push((Some(31), B::new("Attachment")));
            all.push((Some(32), B::new("Attachment").with_property("CFrame", Xform { pos: Vec3::new(0.0, 5.0, 0.0), rot: Mat3::IDENTITY }.to_cframe())));
            let hinge = B::new("HingeConstraint")
                .with_property("ActuatorType", Enum::from_u32(1))
                .with_property("AngularVelocity", 3f32)
                .with_property("MotorMaxTorque", 1e7f32);
            all.push((Some(32), hinge));
            all
        };
        let host: Vec<Ref> = build().iter().map(|(_, b)| b.referent()).collect();

        let run = |other_peer: bool| {
            let mut doc = Document::new_place();
            let ws = doc.workspace().unwrap();
            doc.set_prop_live(ws, ustr("Gravity"), Variant::Float32(196.2));
            let refs: Vec<Ref> = host.iter().map(|&r| if other_peer { copy_ref(r) } else { r }).collect();
            if other_peer {
                for i in 0..40 {
                    doc.dom.insert(ws, part(Vec3::new(300.0 + (i % 3) as f32, 2.0 + i as f32 * 2.0, 0.0), Vec3::splat(2.0), false));
                }
                doc.dom.insert(ws, part(Vec3::new(300.0, -1.0, 0.0), Vec3::new(80.0, 2.0, 80.0), true));
            }
            let mut mine: Vec<_> = build().into_iter().zip(&refs).collect();
            if other_peer {
                mine[..33].reverse();
            }
            for ((parent, b), &r) in mine {
                doc.dom.insert(parent.map_or(ws, |p| refs[p]), b.with_referent(r));
            }
            for (key, end) in [("Attachment0", 33), ("Attachment1", 34)] {
                doc.set_prop_live(refs[35], ustr(key), Variant::Ref(refs[end]));
            }
            let mut p = Physics::new(&mut doc);
            p.set_fixed_step(true);
            let mut seen = Vec::new();
            for _ in 0..300 {
                p.sync(&mut doc);
                p.step(&mut doc, 1.0 / 60.0);
                seen.push(refs[..33].iter().map(|&r| {
                    p.body_of(r).map(|h| {
                        let b = &p.world.bodies[h];
                        (gv(b.translation()).to_array().map(f32::to_bits), gv(b.angvel()).to_array().map(f32::to_bits))
                    })
                }).collect::<Vec<_>>());
            }
            seen
        };
        let (a, b) = (run(false), run(true));
        let apart = a.iter().zip(&b).position(|(a, b)| a != b);
        assert_eq!(apart, None, "the peers part ways in this frame");
        assert_ne!(a[0], a[299], "and things did move");
        // The same on every system, so a player on Windows and one on a Mac agree. A change
        // to the physics may change this number; it must then be the same everywhere again.
        let end = std::hash::BuildHasher::hash_one(&rustc_hash::FxBuildHasher, format!("{:?}", a[299]));
        assert_eq!(end, 2782937801105677594, "the end is another one on this system");
    }

    /// A box on a spinning deck that is itself a loose body goes round with it.
    #[test]
    fn a_box_stays_put_on_a_loose_turntable() {
        let mut doc = Document::new_place();
        let ws = doc.workspace().unwrap();
        doc.set_prop_live(ws, ustr("Gravity"), Variant::Float32(196.2));
        let deck = doc.dom.insert(ws, part(Vec3::new(0.0, 30.0, 0.0), Vec3::new(40.0, 2.0, 20.0), false)
            .with_property("AssemblyAngularVelocity", Vector3::new(0.0, 1.0, 0.0)));
        let lift = InstanceBuilder::new("BodyForce").with_property("Force", Vector3::new(0.0, 0.7 * 1600.0 * 196.2, 0.0));
        doc.dom.insert(deck, lift);
        let rider = doc.dom.insert(ws, part(Vec3::new(10.0, 32.0, 0.0), Vec3::splat(2.0), false));
        let mut p = Physics::new(&mut doc);
        p.set_fixed_step(true);
        let slip = |p: &Physics| {
            let (d, r) = (&p.world.bodies[p.body_of(deck).unwrap()], &p.world.bodies[p.body_of(rider).unwrap()]);
            gv(r.linvel()) - gv(d.velocity_at_point(r.center_of_mass()))
        };
        for _ in 0..60 {
            p.sync(&mut doc);
            p.step(&mut doc, 1.0 / 60.0);
        }
        assert!(slip(&p).length() < 0.3, "it slides at {:?}", slip(&p));
    }
}
