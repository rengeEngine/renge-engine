//! Constraints on rapier: hinges, sockets, slides, rods, ropes, winches, springs
//! and the legacy `Rotate*` hinges. Each is one rapier joint made from the
//! constraint's description (`Desc`, read once a frame by physics_joints.rs), and
//! what changes from tick to tick (a motor's speed, a winch's length) is set here
//! from the bodies' own state. Nothing in a tick reads the document, so a guest
//! that simulates a mechanism gets what the host would have got.
use super::*;
use crate::solver::joints::instance::{Class, CylAngular, Desc, End};
use rp::{GenericJointBuilder as Builder, JointAxesMask as Mask, JointAxis as Axis, MotorModel};
use std::f32::consts::PI;

#[path = "servos.rs"]
mod servos;

/// A motor holds its speed this firmly (rapier's damping, per unit of mass).
const HOLD: f32 = 1.0e6;
/// A motor slower than this lets its bodies fall asleep.
const STILL: f32 = 1.0e-3;

/// What one constraint has in the world.
struct Drive {
    desc: Desc,
    joints: Vec<rp::ImpulseJointHandle>,
    motors: Vec<Motor>,
    stops: Vec<Stop>,
    /// A winch's length now, and the tick before.
    reel: Option<(f32, f32)>,
    /// `RotateP`: the angle it is at on its way to the target.
    turned: f32,
    /// `BodyGyro`: how steady its error has been.
    gyro: Option<crate::solver::joints::dual_rows::BodyAngVel>,
    seen: bool,
}

/// An actuator on one axis of one of the drive's joints.
#[derive(Clone, Copy)]
struct Motor {
    joint: usize,
    axis: Axis,
    law: MotorLaw,
    max_force: f32,
    /// The velocity last given to rapier.
    set: Option<f32>,
}

/// The ends of an axis that something bounces off.
#[derive(Clone, Copy)]
struct Stop {
    joint: usize,
    axis: Axis,
    range: [f32; 2],
    /// The share of its speed it comes back with.
    keeps: f32,
}

#[derive(Clone, Copy)]
enum MotorLaw {
    /// Toward a speed, gaining at most `acc` a second.
    Speed { target: f32, acc: f32 },
    /// Toward an angle or a position, at most `speed` fast.
    Place { target: f32, resp: f32, speed: f32 },
}

#[derive(Default)]
pub(super) struct Drives {
    order: Vec<Ref>,
    by_ref: HashMap<Ref, Drive>,
    /// What the last tick's plain forces pushed each body with: its Humanoid leans on it.
    pub felt: Vec<(rp::RigidBodyHandle, Vec3, Vec3)>,
    /// The rockets that got where they were going since this was last emptied.
    pub reached: Vec<Ref>,
}

/// An end in the world this tick.
struct At {
    p: Vec3,
    rot: Mat3,
    v: Vec3,
    w: Vec3,
}

fn at(world: &rp::PhysicsWorld, e: &End) -> At {
    match e.body.and_then(|h| world.bodies.get(h)) {
        Some(b) => {
            let r = b.position().rotation;
            let rot = Mat3::from_quat(Quat::from_xyzw(r.x, r.y, r.z, r.w));
            let p = gv(b.position().translation) + rot * e.pos;
            At { p, rot: rot * e.rot, v: gv(b.velocity_at_point(rv(p))), w: gv(b.angvel()) }
        }
        None => At { p: e.pos, rot: e.rot, v: Vec3::ZERO, w: Vec3::ZERO },
    }
}

// The standard library's trigonometry differs from system to system in the last
// bit; this is Rapier's own, the same on all of them.
pub(super) fn atan2(y: f32, x: f32) -> f32 {
    rapier3d::na::RealField::atan2(y, x)
}

fn rot_x(angle: f32) -> Mat3 {
    let (s, c) = rapier3d::na::ComplexField::sin_cos(angle);
    Mat3::from_cols(Vec3::X, Vec3::new(0.0, c, s), Vec3::new(0.0, -s, c))
}

fn rot_z(angle: f32) -> Mat3 {
    let (s, c) = rapier3d::na::ComplexField::sin_cos(angle);
    Mat3::from_cols(Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0), Vec3::Z)
}

/// How far B is turned from A about A's X axis.
fn angle(a: &At, b: &At) -> f32 {
    let (x, ya, yb) = (a.rot.x_axis, a.rot.y_axis, b.rot.y_axis);
    atan2(x.dot(ya.cross(yb)), ya.dot(yb))
}

fn wrap(a: f32) -> f32 {
    a - (a / (2.0 * PI)).round() * 2.0 * PI
}

fn frame(e: &End) -> rp::Pose {
    pose(&Xform { pos: e.pos, rot: e.rot })
}

/// Classic's math.huge limits; rapier wants finite numbers.
fn fin(v: f32) -> f32 {
    if v.is_finite() { v.abs() } else { f32::MAX }
}

fn ordered(a: f32, b: f32) -> [f32; 2] {
    [a.min(b), a.max(b)]
}

/// Holds the X axes of the two frames within `half` of each other.
fn cone(j: Builder, half: f32) -> Builder {
    if half >= PI {
        return j;
    }
    // (Any lower bound below zero: only the upper one can be reached.)
    j.coupled_axes(Mask::ANG_Y | Mask::ANG_Z).limits(Axis::AngY, [-1.0, half.max(0.0)])
}

fn turn_limits(j: Builder, lower: f32, upper: f32) -> Builder {
    let l = ordered(lower.to_radians(), upper.to_radians());
    if l[1] - l[0] >= 2.0 * PI { j } else { j.limits(Axis::AngX, l) }
}

impl Motor {
    fn new(joint: usize, axis: Axis, max_force: f32, law: MotorLaw) -> Self {
        Motor { joint, axis, law, max_force, set: None }
    }

    /// ActuatorType: None 0, Motor 1, Servo 2.
    #[allow(clippy::too_many_arguments)]
    fn actuator(kind: u32, joint: usize, axis: Axis, vel: f32, acc: f32, motor_max: f32, target: f32, resp: f32, speed: f32, servo_max: f32) -> Option<Self> {
        match kind {
            1 => Some(Motor::new(joint, axis, motor_max, MotorLaw::Speed { target: vel, acc: fin(acc) })),
            2 => Some(Motor::new(joint, axis, servo_max, MotorLaw::Place { target, resp, speed: speed.abs() })),
            _ => None,
        }
    }
}

/// The rapier joints and motors of a description; none for the classes that only push.
fn build(d: &Desc, ends: (&At, &At)) -> (Vec<rp::GenericJoint>, Vec<Motor>) {
    let framed = |mask: Mask, a: &End, b: &End| Builder::new(mask).local_frame1(frame(a)).local_frame2(frame(b));
    let plain = |mask: Mask| framed(mask, &d.a, &d.b);
    let mut motors = Vec::new();
    let joints = match &d.class {
        Class::Hinge { actuator, ang_resp, ang_speed, ang_vel, lower, upper, motor_max_acc, motor_max_torque, servo_max_torque, target, limits, .. } => {
            let mut j = plain(Mask::LOCKED_REVOLUTE_AXES);
            if *limits {
                j = turn_limits(j, *lower, *upper);
            }
            motors.extend(Motor::actuator(*actuator, 0, Axis::AngX, *ang_vel, *motor_max_acc, *motor_max_torque, target.to_radians(), *ang_resp, *ang_speed, *servo_max_torque));
            vec![j]
        }
        Class::BallSocket { max_friction, twist_lower, twist_upper, upper, limits, twist_limits, .. } => {
            let mut j = plain(Mask::LOCKED_SPHERICAL_AXES);
            if *limits {
                j = cone(j, upper.to_radians().abs());
                if *twist_limits {
                    j = turn_limits(j, *twist_lower, *twist_upper);
                }
            }
            let mut out = vec![j];
            if *max_friction > 0.0 {
                // (A joint of its own: rapier has no motor on the cone's coupled axes.)
                let mut f = plain(Mask::empty());
                for axis in [Axis::AngX, Axis::AngY, Axis::AngZ] {
                    f = f.motor_model(axis, MotorModel::AccelerationBased).motor_velocity(axis, 0.0, HOLD).motor_max_force(axis, fin(*max_friction));
                }
                out.push(f);
            }
            out
        }
        Class::Sliding { variant, actuator, lin_resp, lower, upper, motor_max_acc, motor_max_force, servo_max_force, speed, target, velocity, limits, ang, .. } => {
            let slide = Mask::LIN_Y | Mask::LIN_Z;
            let mut j = plain(if *variant == 0 { Mask::LOCKED_PRISMATIC_AXES } else { slide });
            if *limits {
                j = j.limits(Axis::LinX, ordered(*lower, *upper));
            }
            motors.extend(Motor::actuator(*actuator, 0, Axis::LinX, *velocity, *motor_max_acc, *motor_max_force, *target, *lin_resp, *speed, *servo_max_force));
            let mut out = vec![j];
            if let (1, Some(g)) = (*variant, ang) {
                out.push(turn_part(d, g, &mut motors));
            }
            out
        }
        Class::Universal { max_angle, limits, .. } => {
            // The cross holds the two secondary axes at the quarter turn they are nearest to.
            let quarter = (angle(ends.0, ends.1) / (PI * 0.5)).round() * PI * 0.5;
            let b = End { rot: d.b.rot * rot_x(-quarter), ..d.b };
            let mut j = framed(Mask::LIN_AXES | Mask::ANG_X, &d.a, &b);
            if *limits {
                j = cone(j, max_angle.to_radians().abs());
            }
            vec![j]
        }
        Class::Plane => vec![plain(Mask::LIN_X)],
        Class::Rod { length, .. } => vec![distance(plain(Mask::empty())).motor_position(Axis::LinX, *length, 60.0 * HOLD, HOLD)],
        Class::Rope { length, winch, .. } => {
            let j = plain(Mask::empty()).coupled_axes(Mask::LIN_AXES);
            vec![if *winch { j } else { j.limits(Axis::LinX, [0.0, length.max(0.0)]) }]
        }
        Class::Spring { damping, free_length, max_force, max_length, stiffness, limits, .. } => {
            let mut j = plain(Mask::empty()).coupled_axes(Mask::LIN_AXES);
            if *stiffness > 0.0 || *damping > 0.0 {
                j = j
                    .motor_model(Axis::LinX, MotorModel::ForceBased)
                    .motor_position(Axis::LinX, *free_length, stiffness.max(0.0), damping.max(0.0))
                    .motor_max_force(Axis::LinX, fin(*max_force));
            }
            if *limits {
                j = j.limits(Axis::LinX, [0.0, max_length.max(0.0)]);
            }
            vec![j]
        }
        // (about the secondary axes; `push` turns them)
        Class::Torsion { max_angle, limits, .. } if *limits => {
            let turn = rot_z(PI * 0.5);
            let (a, b) = (End { rot: d.a.rot * turn, ..d.a }, End { rot: d.b.rot * turn, ..d.b });
            vec![cone(framed(Mask::empty(), &a, &b), max_angle.to_radians().abs())]
        }
        Class::AnimationConstraint { transform_pos, transform_rot, linear_strength, linear_damping, max_force, angular_strength, angular_damping, max_torque } => {
            let a = End { pos: d.a.pos + d.a.rot * *transform_pos, rot: d.a.rot * *transform_rot, ..d.a };
            let mut j = framed(Mask::empty(), &a, &d.b);
            for (axes, strength, damping, max) in [
                ([Axis::LinX, Axis::LinY, Axis::LinZ], linear_strength, linear_damping, max_force),
                ([Axis::AngX, Axis::AngY, Axis::AngZ], angular_strength, angular_damping, max_torque),
            ] {
                let w = strength * mech::ANIMATION_SPRING_HZ * 2.0 * PI;
                if w <= 0.0 {
                    continue;
                }
                for axis in axes {
                    j = j.motor_model(axis, MotorModel::AccelerationBased).motor_position(axis, 0.0, w * w, 2.0 * damping * w).motor_max_force(axis, fin(*max));
                }
            }
            vec![j]
        }
        Class::Rotate { .. } | Class::RotateV { .. } | Class::RotateP { .. } => {
            let (a, b) = legacy_ends(d);
            match d.class {
                Class::Rotate { driven: true, target_ang_vel, max_torque } | Class::RotateV { target_ang_vel, max_torque } => {
                    motors.push(Motor::new(0, Axis::AngX, max_torque, MotorLaw::Speed { target: target_ang_vel, acc: f32::MAX }));
                }
                Class::RotateP { .. } => motors.push(Motor::new(0, Axis::AngX, f32::MAX, MotorLaw::Speed { target: 0.0, acc: f32::MAX })),
                _ => {}
            }
            vec![framed(Mask::LOCKED_REVOLUTE_AXES, &a, &b)]
        }
        c if servos::servo(c).is_some() => return (vec![servos::servo_joint()], motors),
        _ => Vec::new(),
    };
    (joints.into_iter().map(|j| j.build().into()).collect(), motors)
}

/// What a description's limits bounce, on the axes that have two ends.
fn stops(d: &Desc) -> Vec<Stop> {
    let turn = |joint, lower: f32, upper: f32, e| (joint, Axis::AngX, ordered(lower.to_radians(), upper.to_radians()), e);
    let mut out = Vec::new();
    match &d.class {
        Class::Hinge { lower, upper, restitution, limits: true, .. } => out.push(turn(0, *lower, *upper, *restitution)),
        Class::BallSocket { twist_lower, twist_upper, restitution, limits: true, twist_limits: true, .. } => out.push(turn(0, *twist_lower, *twist_upper, *restitution)),
        Class::Sliding { variant, lower, upper, restitution, limits, ang, .. } => {
            if *limits {
                out.push((0, Axis::LinX, ordered(*lower, *upper), *restitution));
            }
            if let (1, Some(g)) = (*variant, ang.as_ref().filter(|g| g.limits)) {
                out.push(turn(1, g.lower, g.upper, g.restitution));
            }
        }
        _ => {}
    }
    out.retain(|&(_, axis, [lo, hi], e)| e > 0.0 && (axis == Axis::LinX || hi - lo < 2.0 * PI));
    out.into_iter().map(|(joint, axis, range, e)| Stop { joint, axis, range, keeps: e.min(1.0) }).collect()
}

/// Where B is along or about a joint's X axis, and how fast it moves there.
fn along(world: &rp::PhysicsWorld, d: &Desc, joint: usize, axis: Axis) -> (f32, f32) {
    let (ea, eb) = motor_ends(d, joint);
    let (a, b) = (at(world, &ea), at(world, &eb));
    let x = a.rot.x_axis;
    if axis == Axis::AngX {
        (angle(&a, &b), (b.w - a.w).dot(x))
    } else {
        // (A's own turning carries the axis along.)
        let d = b.p - a.p;
        (d.dot(x), (b.v - a.v - a.w.cross(d)).dot(x))
    }
}

fn distance(j: Builder) -> Builder {
    j.coupled_axes(Mask::LIN_AXES).motor_model(Axis::LinX, MotorModel::AccelerationBased).motor_max_force(Axis::LinX, f32::MAX)
}

/// A cylinder's turning half: about its own axis, which may lean from the slide's.
fn turn_part(d: &Desc, g: &CylAngular, motors: &mut Vec<Motor>) -> Builder {
    let a = End { rot: d.a.rot * rot_z(g.inclination.to_radians()), ..d.a };
    let mut j = Builder::new(Mask::ANG_Y | Mask::ANG_Z).local_frame1(frame(&a)).local_frame2(frame(&d.b));
    if g.limits {
        j = turn_limits(j, g.lower, g.upper);
    }
    motors.extend(Motor::actuator(g.actuator, 1, Axis::AngX, g.velocity, g.motor_max_acc, g.motor_max_torque, g.target.to_radians(), g.resp, g.speed, g.servo_max_torque));
    j
}

/// `Rotate*` turn about minus their Z axes: the same ends with that as X.
fn legacy_ends(d: &Desc) -> (End, End) {
    let turn = |r: Mat3| Mat3::from_cols(-r.z_axis, r.y_axis, r.x_axis);
    (End { rot: turn(d.a.rot), ..d.a }, End { rot: turn(d.b.rot), ..d.b })
}

/// The ends a motor measures between.
fn motor_ends(d: &Desc, joint: usize) -> (End, End) {
    match &d.class {
        Class::Rotate { .. } | Class::RotateV { .. } | Class::RotateP { .. } => legacy_ends(d),
        Class::Sliding { ang: Some(g), .. } if joint == 1 => {
            (End { rot: d.a.rot * rot_z(g.inclination.to_radians()), ..d.a }, d.b)
        }
        _ => (d.a, d.b),
    }
}

fn same_end(a: &End, b: &End) -> bool {
    a.body == b.body && a.pos.abs_diff_eq(b.pos, 1.0e-4) && a.rot.abs_diff_eq(b.rot, 1.0e-4)
}

fn awake(world: &rp::PhysicsWorld, e: &End) -> bool {
    e.body.and_then(|h| world.bodies.get(h)).is_some_and(|b| b.is_dynamic() && !b.is_sleeping())
}

/// How much a unit impulse along `n` at the ends changes the speed between them.
fn give(world: &rp::PhysicsWorld, ends: [(&End, Vec3); 2], n: Vec3) -> f32 {
    ends.iter()
        .filter_map(|(e, p)| Some((world.bodies.get(e.body?).filter(|b| b.is_dynamic())?, p)))
        .map(|(b, p)| {
            let m = b.mass_properties();
            let t = (rv(*p) - b.center_of_mass()).cross(rv(n));
            rv(n).dot(m.effective_inv_mass * rv(n)) + t.dot(m.effective_world_inv_inertia * t)
        })
        .sum()
}

/// Changes how fast B turns from A about `n` by `by`. `pinned`: without moving the
/// two points apart, which takes a push there as well.
fn turn_apart(world: &mut rp::PhysicsWorld, ends: [(&End, Vec3); 2], n: Vec3, by: f32, pinned: bool) {
    // What a unit turning push does to each, and to the speed between the points.
    let (mut k, mut slip, mut turned) = (Mat3::ZERO, Vec3::ZERO, 0.0);
    let mut bodies = Vec::with_capacity(2);
    for ((e, p), sign) in ends.into_iter().zip([-1.0f32, 1.0]) {
        let Some((h, b)) = e.body.and_then(|h| Some((h, world.bodies.get(h).filter(|b| b.is_dynamic())?))) else { continue };
        let m = b.mass_properties();
        let inertia = |v: Vec3| gv(m.effective_world_inv_inertia * rv(v));
        let arm = p - gv(b.center_of_mass());
        let w = inertia(n);
        slip += w.cross(arm);
        turned += w.dot(n);
        let col = |v: Vec3| gv(m.effective_inv_mass * rv(v)) + inertia(arm.cross(v)).cross(arm);
        k += Mat3::from_cols(col(Vec3::X), col(Vec3::Y), col(Vec3::Z));
        bodies.push((h, p, sign, arm));
    }
    // The push at the points that undoes the slip, and how it turns them.
    let hold = if pinned && k.determinant().abs() > 1.0e-12 { -(k.inverse() * slip) } else { Vec3::ZERO };
    if hold != Vec3::ZERO {
        for &(h, _, _, arm) in &bodies {
            turned += gv(world.bodies[h].mass_properties().effective_world_inv_inertia * rv(arm.cross(hold))).dot(n);
        }
    }
    if turned <= 1.0e-9 {
        return;
    }
    let j = by / turned;
    for (h, p, sign, ..) in bodies {
        let b = &mut world.bodies[h];
        b.apply_torque_impulse(rv(n * (sign * j)), true);
        b.apply_impulse_at_point(rv(hold * (sign * j)), rv(p), true);
    }
}

/// Changes how fast B moves from A along `n` by `by`: a push at `p` where they may
/// turn from each other, else at the middle of the lighter one, which it doesn't turn.
fn push_apart(world: &mut rp::PhysicsWorld, ends: [&End; 2], p: Vec3, n: Vec3, by: f32, turns: bool) {
    let mass = |e: &End| e.body.and_then(|h| world.bodies.get(h)).filter(|b| b.is_dynamic()).map(|b| (b.mass_properties().effective_inv_mass.dot(rv(n * n)), gv(b.center_of_mass())));
    let (ma, mb) = (mass(ends[0]), mass(ends[1]));
    let (p, g) = if turns {
        (p, give(world, [(ends[0], p), (ends[1], p)], n))
    } else {
        let lighter = [ma, mb].into_iter().flatten().max_by(|x, y| x.0.total_cmp(&y.0));
        (lighter.map_or(p, |m| m.1), ma.map_or(0.0, |m| m.0) + mb.map_or(0.0, |m| m.0))
    };
    if g <= 1.0e-9 {
        return;
    }
    for (e, sign) in ends.into_iter().zip([-1.0, 1.0]) {
        if let Some(b) = e.body.and_then(|h| world.bodies.get_mut(h)).filter(|b| b.is_dynamic()) {
            b.apply_impulse_at_point(rv(n * (sign * by / g)), rv(p), true);
        }
    }
}

impl Drives {
    pub fn begin(&mut self) {
        self.order.clear();
        for d in self.by_ref.values_mut() {
            d.seen = false;
        }
    }

    /// One constraint as it is now.
    pub fn put(&mut self, world: &mut rp::PhysicsWorld, r: Ref, desc: &Desc, ground: rp::RigidBodyHandle) {
        let there = |e: &End| e.body.is_none_or(|b| world.bodies.contains(b));
        // (A body made anew this frame has its new handle in the next description.)
        if !desc.in_world || !there(&desc.a) || !there(&desc.b) {
            return;
        }
        self.order.push(r);
        let old = self.by_ref.get_mut(&r);
        if let Some(d) = old {
            d.seen = true;
            let whole = d.joints.iter().all(|&h| world.impulse_joints.contains(h));
            if whole && d.desc.class == desc.class && same_end(&d.desc.a, &desc.a) && same_end(&d.desc.b, &desc.b) {
                return;
            }
        }
        let (joints, mut motors) = build(desc, (&at(world, &desc.a), &at(world, &desc.b)));
        let prev = self.by_ref.remove(&r);
        let reel = match &desc.class {
            Class::Rope { winch: true, length, .. } => prev
                .as_ref()
                .filter(|p| matches!(&p.desc.class, Class::Rope { length: l, .. } if l == length))
                .and_then(|p| p.reel)
                .or(Some((*length, *length))),
            _ => None,
        };
        let turned = prev.as_ref().map_or(0.0, |p| p.turned);
        let gyro = prev.as_ref().and_then(|p| p.gyro.clone());
        let bodies = match servos::servo(&desc.class) {
            Some(back) => (desc.b.body.filter(|_| back).unwrap_or(ground), desc.a.body.unwrap_or(ground)),
            None => (desc.a.body.unwrap_or(ground), desc.b.body.unwrap_or(ground)),
        };
        // The joints are solved in the constraints' order, the same on every peer.
        let place = (rbx_dom_weak::ref_order_u64(r) as u128) << 8;
        let mut joints = joints;
        joints.iter_mut().zip(place..).for_each(|(j, place)| j.user_data = place);
        let kept = prev.filter(|p| {
            p.joints.len() == joints.len()
                && p.joints.iter().all(|&h| world.impulse_joints.get(h).is_some_and(|j| (j.body1(), j.body2()) == bodies))
                || {
                    p.joints.iter().for_each(|&h| drop(world.impulse_joints.remove(h, true)));
                    false
                }
        });
        let handles = match kept {
            // (Changed in place, so what it held with stays warm.)
            Some(p) => {
                for (&h, data) in p.joints.iter().zip(joints) {
                    if let Some(j) = world.impulse_joints.get_mut(h, true) {
                        j.data = data;
                    }
                }
                p.joints
            }
            None => joints.into_iter().map(|j| world.impulse_joints.insert(bodies.0, bodies.1, j, true)).collect(),
        };
        for b in [desc.a.body, desc.b.body].into_iter().flatten() {
            if let Some(b) = world.bodies.get_mut(b).filter(|b| b.is_dynamic()) {
                b.wake_up(true);
            }
        }
        motors.iter_mut().for_each(|m| m.set = None);
        self.by_ref.insert(r, Drive { desc: desc.clone(), joints: handles, motors, reel, turned, gyro, seen: true, stops: stops(desc) });
    }

    /// Takes away what was not `put` since `begin`.
    pub fn end(&mut self, world: &mut rp::PhysicsWorld) {
        self.order.sort_by_key(|r| rbx_dom_weak::ref_order(*r));
        self.by_ref.retain(|_, d| {
            if !d.seen {
                d.joints.iter().for_each(|&h| drop(world.impulse_joints.remove(h, true)));
            }
            d.seen
        });
    }

    /// Before each world step: motors and winches for this tick, and the forces of
    /// the constraints that only push. Those are left on the bodies in `pushed`.
    pub fn tick(&mut self, world: &mut rp::PhysicsWorld, h: f32, pushed: &mut HashSet<rp::RigidBodyHandle>) {
        self.felt.clear();
        for r in &self.order {
            let Some(d) = self.by_ref.get_mut(r) else { continue };
            let up = awake(world, &d.desc.a) || awake(world, &d.desc.b);
            if servos::servo(&d.desc.class).is_some() {
                d.serve(world, h, up);
                continue;
            }
            if matches!(
                d.desc.class,
                Class::VectorForce { .. } | Class::Torque { .. } | Class::RocketPropulsion { .. } | Class::BodyForce { .. } | Class::BodyThrust { .. }
            ) {
                let Some(body) = d.desc.a.body.filter(|_| awake(world, &d.desc.a)) else { continue };
                let Some((f, t)) = d.thrust(world) else {
                    self.reached.push(*r);
                    continue;
                };
                if f.is_finite() && t.is_finite() && (f != Vec3::ZERO || t != Vec3::ZERO) {
                    let b = &mut world.bodies[body];
                    b.add_force(rv(f), false);
                    b.add_torque(rv(t), false);
                    pushed.insert(body);
                    self.felt.push((body, f, t));
                }
                continue;
            }
            d.motors(world, h, up);
            if up {
                d.bounce(world, h);
            }
            if d.reel.is_some() {
                d.wind(world, h, up);
            } else if up {
                d.push(world, h, pushed);
            }
        }
    }
}

impl Drive {
    fn motors(&mut self, world: &mut rp::PhysicsWorld, h: f32, up: bool) {
        for m in &mut self.motors {
            let (place, now) = along(world, &self.desc, m.joint, m.axis);
            let law = match self.desc.class {
                Class::RotateP { target_angle } => {
                    let step = mech::ROTATE_P_STEP;
                    self.turned += (target_angle - self.turned).clamp(-step, step);
                    // (B's X may face either way along A's: the nearer one.)
                    let e = -self.turned - place;
                    let e = e - (e / PI).round() * PI;
                    MotorLaw::Speed { target: e / h * 0.2, acc: f32::MAX }
                }
                _ => m.law,
            };
            let v = match law {
                MotorLaw::Speed { target, acc } => {
                    let step = (acc * h).min(f32::MAX);
                    now + (target - now).clamp(-step, step)
                }
                // Critically damped at the responsiveness.
                MotorLaw::Place { target, resp, speed } => {
                    let e = if m.axis == Axis::AngX { wrap(target - place) } else { target - place };
                    (now + h * (0.25 * resp * resp * e - resp * now)).clamp(-speed, speed)
                }
            };
            let moves = v.abs() > STILL && m.max_force > 0.0;
            if !up && !moves || m.set == Some(v) && up {
                continue;
            }
            m.set = Some(v);
            if let Some(j) = world.impulse_joints.get_mut(self.joints[m.joint], moves) {
                let max = fin(m.max_force);
                j.data.set_motor_model(m.axis, MotorModel::AccelerationBased).set_motor_velocity(m.axis, v, HOLD).set_motor_max_force(m.axis, max);
            }
        }
    }

    /// Throws back what is about to run into its limit. (By a push of its own: the
    /// solver's few passes don't bring a motor and an off-centre pivot to agree.)
    fn bounce(&self, world: &mut rp::PhysicsWorld, h: f32) {
        for s in &self.stops {
            let (place, now) = along(world, &self.desc, s.joint, s.axis);
            let least = mech::JOINT_BOUNCE_LEAST[(s.axis == Axis::AngX) as usize];
            let next = place + now * h;
            let hits = now > least && next + mech::JOINT_BOUNCE_NEAR >= s.range[1] || now < -least && next - mech::JOINT_BOUNCE_NEAR <= s.range[0];
            if !hits {
                continue;
            }
            let (ea, eb) = motor_ends(&self.desc, s.joint);
            let (a, b) = (at(world, &ea), at(world, &eb));
            let by = -(1.0 + s.keeps) * now;
            if s.axis == Axis::AngX {
                turn_apart(world, [(&ea, a.p), (&eb, b.p)], a.rot.x_axis, by, true);
            } else {
                let turns = matches!(self.desc.class, Class::Sliding { variant: 2, .. });
                push_apart(world, [&ea, &eb], b.p, a.rot.x_axis, by, turns);
            }
        }
        // A cone has no such axis: a push about the way it leans.
        let (half, e, axis) = match self.desc.class {
            Class::BallSocket { upper, restitution, limits: true, .. } => (upper, restitution, 0),
            Class::Universal { max_angle, restitution, limits: true } => (max_angle, restitution, 0),
            Class::Torsion { max_angle, restitution, limits: true, .. } => (max_angle, restitution, 1),
            _ => return,
        };
        let (ea, eb) = (self.desc.a, self.desc.b);
        let (a, b) = (at(world, &ea), at(world, &eb));
        let (ua, ub) = (a.rot.col(axis), b.rot.col(axis));
        let half = half.to_radians().abs();
        let n = ua.cross(ub).normalize_or_zero();
        let now = (b.w - a.w).dot(n);
        if e <= 0.0 || half >= PI || n == Vec3::ZERO || now <= mech::JOINT_BOUNCE_LEAST[1] || ua.angle_between(ub) + now * h + mech::JOINT_BOUNCE_NEAR < half {
            return;
        }
        let pinned = !matches!(self.desc.class, Class::Torsion { .. });
        turn_apart(world, [(&ea, a.p), (&eb, b.p)], n, -(1.0 + e.min(1.0)) * now, pinned);
    }

    /// A powered rope: its length runs toward the target at the winch's speed, and
    /// it pulls with at most the winch's force while the ends are that far apart.
    fn wind(&mut self, world: &mut rp::PhysicsWorld, h: f32, up: bool) {
        let Class::Rope { winch_force, winch_resp, winch_speed, winch_target, .. } = self.desc.class else { return };
        let Some((len, before)) = self.reel else { return };
        let (a, b) = (at(world, &self.desc.a), at(world, &self.desc.b));
        let d = b.p - a.p;
        let apart = d.length();
        if apart < 1.0e-6 {
            return;
        }
        let (k, damp) = (0.25 * winch_resp * winch_resp, winch_resp);
        let speed = winch_speed.abs();
        let run = (((winch_target - len) * k - (len - before) / h * damp) * h).clamp(-speed, speed);
        let next = if apart < len { len + run * h } else { (len + run * h).min(apart) };
        self.reel = Some((next, len));
        let closing = -(b.v - a.v).dot(d / apart);
        let want = (closing + h * ((apart - winch_target) * k - closing * damp)).clamp(-speed, speed);
        // A rope can't push: slack, or already closing faster than it winds, it does nothing.
        let pulls = apart >= len && closing <= want + 0.05;
        let moves = pulls && want.abs() > STILL && winch_force > 0.0;
        if !up && !moves {
            return;
        }
        let (v, max) = if pulls { (-want, fin(winch_force)) } else { (0.0, 0.0) };
        if let Some(j) = self.joints.first().and_then(|&j| world.impulse_joints.get_mut(j, moves)) {
            j.data.set_motor_model(Axis::LinX, MotorModel::AccelerationBased).set_motor_velocity(Axis::LinX, v, HOLD).set_motor_max_force(Axis::LinX, max);
        }
    }

    /// What rapier's joints have no row for.
    fn push(&self, world: &mut rp::PhysicsWorld, h: f32, pushed: &mut HashSet<rp::RigidBodyHandle>) {
        let (ea, eb) = (self.desc.a, self.desc.b);
        let (a, b) = (at(world, &ea), at(world, &eb));
        let d = b.p - a.p;
        let apart = d.length();
        let along = if apart > 1.0e-6 { d / apart } else { Vec3::ZERO };
        let impulse = |world: &mut rp::PhysicsWorld, n: Vec3, j: f32| {
            for (e, p, s) in [(&ea, a.p, -1.0), (&eb, b.p, 1.0)] {
                if let Some(b) = e.body.and_then(|b| world.bodies.get_mut(b)) {
                    b.apply_impulse_at_point(rv(n * (s * j)), rv(p), true);
                }
            }
        };
        match self.desc.class {
            // The bounce when a rope goes taut.
            Class::Rope { length, restitution, .. } if restitution > 0.0 && along != Vec3::ZERO => {
                let away = (b.v - a.v).dot(along);
                if apart + away * h >= length && away > 1.0 {
                    let g = give(world, [(&ea, a.p), (&eb, b.p)], along);
                    if g > 0.0 {
                        impulse(world, along, -(1.0 + restitution.min(1.0)) * away / g);
                    }
                }
            }
            // The shortest a spring gets (rapier's distance limit has only the longest).
            Class::Spring { min_length, limits: true, .. } if apart < min_length && along != Vec3::ZERO => {
                let away = (b.v - a.v).dot(along);
                let want = (0.2 * (min_length - apart) / h).min(20.0);
                let g = give(world, [(&ea, a.p), (&eb, b.p)], along);
                if g > 0.0 && away < want {
                    impulse(world, along, (want - away) / g);
                }
            }
            Class::Rod { limit0, limit1, limits: true, .. } if along != Vec3::ZERO => {
                for (e, axis, w, dir, half) in [(&ea, a.rot.x_axis, a.w, along, limit0), (&eb, b.rot.x_axis, b.w, -along, limit1)] {
                    let half = half.to_radians().abs();
                    let off = axis.angle_between(dir);
                    let n = axis.cross(dir).normalize_or_zero();
                    if half >= PI || off <= half || n == Vec3::ZERO {
                        continue;
                    }
                    let Some(body) = e.body.and_then(|b| world.bodies.get_mut(b)).filter(|b| b.is_dynamic()) else { continue };
                    let g = rv(n).dot(body.mass_properties().effective_world_inv_inertia * rv(n));
                    let want = (0.2 * (off - half) / h).min(20.0);
                    if g > 0.0 && w.dot(n) < want {
                        body.apply_torque_impulse(rv(n * ((want - w.dot(n)) / g)), true);
                    }
                }
            }
            Class::Torsion { damping, max_torque, stiffness, .. } => {
                let (ya, yb) = (a.rot.y_axis, b.rot.y_axis);
                let n = ya.cross(yb).normalize_or_zero();
                if n == Vec3::ZERO {
                    return;
                }
                let g: f32 = [&ea, &eb]
                    .iter()
                    .filter_map(|e| world.bodies.get(e.body?).filter(|b| b.is_dynamic()))
                    .map(|b| rv(n).dot(b.mass_properties().effective_world_inv_inertia * rv(n)))
                    .sum();
                // (As the step's end will find it, so that a stiff one can't overshoot.)
                let c = damping + h * stiffness;
                let t = (stiffness * ya.angle_between(yb) + c * (b.w - a.w).dot(n)) / (1.0 + h * g * c);
                let t = n * t.clamp(-fin(max_torque), fin(max_torque));
                for (e, t) in [(&ea, t), (&eb, -t)] {
                    if let Some((h, b)) = e.body.and_then(|h| Some((h, world.bodies.get_mut(h)?))) {
                        b.add_torque(rv(t), false);
                        pushed.insert(h);
                    }
                }
            }
            Class::LineForce { magnitude, max_force, inverse_square, at_com, reaction } if apart > 1.0e-3 => {
                let m = if inverse_square { (magnitude / (apart * apart)).clamp(-max_force, max_force) } else { magnitude };
                for (e, p, f, on) in [(&ea, a.p, along * m, true), (&eb, b.p, -along * m, reaction)] {
                    let Some((h, b)) = e.body.filter(|_| on).and_then(|h| Some((h, world.bodies.get_mut(h)?))) else { continue };
                    if at_com {
                        b.add_force(rv(f), false);
                    } else {
                        b.add_force_at_point(rv(f), rv(p), false);
                    }
                    pushed.insert(h);
                }
            }
            _ => {}
        }
    }
}
