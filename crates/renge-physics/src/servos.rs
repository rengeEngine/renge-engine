//! The movers on rapier: BodyVelocity, AlignPosition, VectorForce and the rest.
//! Those that aim for something are three motors at a point of the part, given a
//! speed and a most force before every tick, so that they push within the same
//! solve as the contacts and joints they push against. Those that only push are
//! forces on the body.
use super::*;
use crate::solver::joints::dual_rows::{gyro_step, mover_kd, BodyAngVel, Gyro, MOVER_DT};
use crate::solver::joints::eval_rocket;

/// Farther than this from its goal (studs, radians) a servo keeps its body awake.
const OFF_PLACE: f32 = 0.01;
const OFF_ANGLE: f32 = 0.0017;

/// Motors along the columns of `rot`: speeds of A as B sees it, or as the world does.
struct Axes {
    rot: Mat3,
    v: Vec3,
    max: Vec3,
    /// How many of the columns have one.
    n: usize,
}

struct Aim {
    at: Vec3,
    linear: Option<Axes>,
    angular: Option<Axes>,
    /// Not there yet.
    busy: bool,
}

/// The classes with motors; `Some(true)` when B is pushed back.
pub(super) fn servo(c: &Class) -> Option<bool> {
    match c {
        Class::AlignPosition { reaction, .. } | Class::AlignOrientation { reaction, .. } | Class::AngularVelocity { reaction, .. } => Some(*reaction),
        Class::LinearVelocity { relative_to, reaction, .. } => Some(*relative_to == 1 && *reaction),
        Class::BodyVelocity { .. } | Class::BodyAngularVelocity { .. } | Class::BodyPosition { .. } | Class::BodyGyro { .. } => Some(false),
        _ => None,
    }
}

/// The joint a servo's motors are on: from what it pushes against to A.
pub(super) fn servo_joint() -> rp::GenericJoint {
    Builder::new(Mask::empty()).build().into()
}

/// Critically damped at a responsiveness: stiffness and damping per unit of mass.
fn spring(resp: f32) -> (f32, f32) {
    (0.25 * resp * resp, resp)
}

/// Three axes with `x` first.
fn around(x: Vec3) -> Mat3 {
    let x = x.normalize_or(Vec3::X);
    let (y, z) = x.any_orthonormal_pair();
    Mat3::from_cols(x, y, z)
}

fn clamp3(v: Vec3, m: f32) -> Vec3 {
    let m = m.abs();
    v.clamp(Vec3::splat(-m), Vec3::splat(m))
}

fn body<'a>(world: &'a rp::PhysicsWorld, e: &End) -> Option<&'a rp::RigidBody> {
    e.body.and_then(|h| world.bodies.get(h))
}

/// The inertia about each axis of a frame.
fn inertia(b: &rp::RigidBody, frame: &Mat3) -> Vec3 {
    let m = &b.mass_properties().local_mprops;
    let (i, q, r) = (gv(m.principal_inertia()), m.principal_inertia_local_frame, b.position().rotation);
    let quat = |q: rp::Rotation| Mat3::from_quat(Quat::from_xyzw(q.x, q.y, q.z, q.w));
    let axes = quat(r) * quat(q);
    let about = |n: Vec3| {
        let n = axes.transpose() * n;
        (n * n).dot(i)
    };
    Vec3::new(about(frame.x_axis), about(frame.y_axis), about(frame.z_axis))
}

/// Turning A toward a goal: `theta` along `u` is what is missing. The other axes of
/// `rot` hold still; `n` 2 leaves the third one free.
fn turn(rot: Mat3, theta: f32, n: usize, rel: Vec3, h: f32, (resp, speed, torque, rigid): (f32, f32, f32, bool)) -> (Axes, bool) {
    let now = rel.dot(rot.x_axis);
    let (k, d) = spring(resp);
    let (w, max) = if rigid {
        (mech::CONSTRAINT_RIGID_FRACTION * theta / h, f32::INFINITY)
    } else {
        ((now + (k * theta - d * now) * h).clamp(-speed.abs(), speed.abs()), torque)
    };
    (Axes { rot, v: Vec3::X * w, max: Vec3::splat(max), n }, theta.abs() > OFF_ANGLE)
}

impl Drive {
    fn aim(&mut self, world: &rp::PhysicsWorld, h: f32) -> Option<Aim> {
        let (a, b) = (at(world, &self.desc.a), at(world, &self.desc.b));
        let ba = body(world, &self.desc.a);
        let com = ba.map_or(a.p, |b| gv(b.center_of_mass()));
        let v_com = ba.map_or(Vec3::ZERO, |b| gv(b.linvel()));
        let lin = |at: Vec3, axes: Axes, busy: bool| Aim { at, linear: Some(axes), angular: None, busy };
        let ang = |axes: Axes, busy: bool| Aim { at: com, linear: None, angular: Some(axes), busy };
        let world_axes = |v: Vec3, max: Vec3| Axes { rot: Mat3::IDENTITY, v, max, n: 3 };
        Some(match self.desc.class {
            Class::BodyVelocity { velocity, max_force, .. } => lin(com, world_axes(velocity, max_force), velocity.length() > STILL),
            Class::BodyAngularVelocity { ang_vel, max_torque, .. } => ang(world_axes(ang_vel, max_torque), ang_vel.length() > STILL),
            Class::BodyPosition { position, max_force, p, d } => {
                let (k, d) = mover_kd(p, d, MOVER_DT);
                let e = position - a.p;
                lin(com, world_axes(v_com + (e * k - v_com * d) * h, max_force), e.length() > OFF_PLACE)
            }
            Class::BodyGyro { cframe, max_torque, p, d } => {
                let i = inertia(ba?, &a.rot);
                let g = self.gyro.get_or_insert_with(|| BodyAngVel {
                    target: Vec3::ZERO,
                    hi: Vec3::ZERO,
                    lo: Vec3::ZERO,
                    basis: Mat3::IDENTITY,
                    frame: 0,
                    use_current: true,
                    legacy: true,
                    gyro: Some(Box::new(Gyro { target: cframe, max_torque, p, d, part_rot: Mat3::IDENTITY, filt: [[0.0; 4]; 3] })),
                });
                if let Some(g) = &mut g.gyro {
                    (g.target, g.max_torque, g.p, g.d) = (cframe, max_torque, p, d);
                }
                gyro_step(g, a.rot, a.w, i, MOVER_DT);
                let off = Quat::from_mat3(&(cframe * a.rot.transpose())).normalize();
                ang(Axes { rot: a.rot, v: g.target, max: g.hi, n: 3 }, 2.0 * off.xyz().length() > OFF_ANGLE)
            }
            Class::AlignPosition { one_attachment, position, magnitude_mode, relative_to, max_force, max_axes_force, max_velocity, responsiveness, at_com, reaction, rigid } => {
                let p = if at_com { com } else { a.p };
                let goal = if one_attachment { position } else { b.p };
                let vb = if one_attachment { Vec3::ZERO } else { b.v };
                let va = if at_com { v_com } else { a.v };
                let (d, now) = (goal - p, va - vb);
                let (k, damp) = spring(responsiveness);
                let (rot, u, max) = if rigid {
                    (Mat3::IDENTITY, d * (mech::CONSTRAINT_RIGID_FRACTION / h), Vec3::INFINITY)
                } else if magnitude_mode {
                    // (Straight at the goal; what it had sideways goes.)
                    let rot = around(d);
                    let closing = now.dot(rot.x_axis).max(0.0);
                    let u = closing + (d.length() * k - closing * damp) * h;
                    (rot, rot.x_axis * u.clamp(-max_velocity.abs(), max_velocity.abs()), Vec3::splat(max_force))
                } else {
                    let rot = match relative_to {
                        0 => a.rot,
                        1 => b.rot,
                        _ => Mat3::IDENTITY,
                    };
                    (rot, clamp3(now + (d * k - now * damp) * h, max_velocity), max_axes_force)
                };
                let u = if reaction { u } else { u + vb };
                lin(p, Axes { rot, v: rot.transpose() * u, max, n: 3 }, d.length() > OFF_PLACE)
            }
            Class::AlignOrientation { one_attachment, target, look_at, align_type, primary_only, max_ang_vel, max_torque, responsiveness, reaction, rigid } => {
                let goal = if one_attachment { target } else { b.rot };
                let wb = if one_attachment { Vec3::ZERO } else { b.w };
                let (rel, law) = (a.w - wb, (responsiveness, max_ang_vel, max_torque, rigid));
                let x = a.rot.x_axis;
                // Its primary axis onto `to`, free to spin about it.
                let onto = |to: Vec3| {
                    let n = x.cross(to);
                    let u = if n.length() > 1.0e-6 { n.normalize() } else { x.any_orthonormal_vector() };
                    turn(Mat3::from_cols(u, x.cross(u), x), x.angle_between(to), 2, rel, h, law)
                };
                let (mut axes, busy) = match (align_type, primary_only) {
                    (0, false) | (1, false) | (5, _) => {
                        let q = Quat::from_mat3(&(goal * a.rot.transpose())).normalize();
                        let q = if q.w < 0.0 { -q } else { q };
                        let theta = 2.0 * atan2(q.xyz().length(), q.w);
                        turn(around(q.xyz().normalize_or(Vec3::X)), theta, 3, rel, h, law)
                    }
                    (0, true) | (2, _) => onto(goal.x_axis),
                    // Square to the other primary axis.
                    (1, true) | (3, _) => {
                        let u = x.cross(goal.x_axis).normalize_or(x.any_orthonormal_vector());
                        turn(Mat3::from_cols(u, x.cross(u), x), x.angle_between(goal.x_axis) - PI * 0.5, 1, rel, h, law)
                    }
                    (4, _) => onto((if one_attachment { look_at } else { b.p } - a.p).normalize_or(x)),
                    _ => return None,
                };
                if !reaction {
                    axes.v += axes.rot.transpose() * wb;
                }
                ang(axes, busy)
            }
            Class::AngularVelocity { ang_vel, max_torque, relative_to, reaction } => {
                let rot = match relative_to {
                    0 => a.rot,
                    1 => b.rot,
                    _ => Mat3::IDENTITY,
                };
                let base = if reaction { Vec3::ZERO } else { rot.transpose() * b.w };
                ang(Axes { rot, v: ang_vel + base, max: Vec3::splat(max_torque), n: 3 }, ang_vel.length() > STILL)
            }
            Class::LinearVelocity { mode, relative_to, force_limit_mode, limits, max_force, max_axes_force, vector_velocity, line_direction, line_velocity, reaction, plane_velocity, max_planar_axes_force, primary_tangent, secondary_tangent } => {
                let frame = match relative_to {
                    0 => a.rot,
                    1 => b.rot,
                    _ => Mat3::IDENTITY,
                };
                let each = force_limit_mode != 0;
                let (rot, v, max, n) = match mode {
                    0 => {
                        let x = if relative_to >= 2 { line_direction } else { frame.x_axis };
                        (around(x), Vec3::X * line_velocity, Vec3::splat(max_force), 1)
                    }
                    1 => {
                        let rot = if relative_to >= 2 {
                            let x = primary_tangent.normalize_or(Vec3::X);
                            let y = (secondary_tangent - x * secondary_tangent.dot(x)).normalize_or(x.any_orthonormal_vector());
                            Mat3::from_cols(x, y, x.cross(y))
                        } else {
                            frame
                        };
                        let max = if each { Vec3::new(max_planar_axes_force[0], max_planar_axes_force[1], 0.0) } else { Vec3::splat(max_force) };
                        (rot, Vec3::new(plane_velocity[0], plane_velocity[1], 0.0), max, 2)
                    }
                    _ => (frame, vector_velocity, if each { max_axes_force } else { Vec3::splat(max_force) }, 3),
                };
                // (A line's speed is always along B; the others' only when B is what they are relative to.)
                let base = if relative_to == 1 && reaction || mode != 0 && relative_to != 1 { Vec3::ZERO } else { rot.transpose() * b.v };
                let max = if limits { max } else { Vec3::INFINITY };
                lin(a.p, Axes { rot, v: v + base, max, n }, v.length() > STILL)
            }
            _ => return None,
        })
    }

    pub(super) fn serve(&mut self, world: &mut rp::PhysicsWorld, h: f32, up: bool) {
        let Some(&handle) = self.joints.first() else { return };
        let Some(aim) = self.aim(world, h) else { return };
        let strong = [&aim.linear, &aim.angular].into_iter().flatten().any(|x| x.max.abs().max_element() > 0.0);
        let busy = aim.busy && strong;
        if !up && !busy {
            return;
        }
        let Some((b1, b2)) = world.impulse_joints.get(handle).map(|j| (j.body1(), j.body2())) else { return };
        let (Some(p1), Some(p2)) = (world.bodies.get(b1).map(|b| *b.position()), world.bodies.get(b2).map(|b| *b.position())) else { return };
        let Some(joint) = world.impulse_joints.get_mut(handle, busy) else { return };
        let j = &mut joint.data;
        j.motor_axes = Mask::empty();
        let sets = [(&aim.linear, [Axis::LinX, Axis::LinY, Axis::LinZ]), (&aim.angular, [Axis::AngX, Axis::AngY, Axis::AngZ])];
        for (axes, names) in sets {
            let Some(x) = axes else { continue };
            if !x.v.is_finite() || !x.rot.is_finite() {
                continue;
            }
            // (Both frames where the push is, so it is equal and opposite there.)
            let f = pose(&Xform { pos: aim.at, rot: x.rot });
            j.set_local_frame1(p1.inverse() * f);
            j.set_local_frame2(p2.inverse() * f);
            for (i, &axis) in names.iter().enumerate().take(x.n) {
                j.set_motor_model(axis, MotorModel::AccelerationBased);
                j.set_motor_velocity(axis, x.v[i], HOLD);
                j.set_motor_max_force(axis, fin(x.max[i]));
            }
        }
    }

    /// The forces of a mover that only pushes: on A, as (force, torque about its centre).
    /// `None` for a rocket that is where it was going.
    pub(super) fn thrust(&self, world: &rp::PhysicsWorld) -> Option<(Vec3, Vec3)> {
        let (a, b) = (at(world, &self.desc.a), at(world, &self.desc.b));
        let Some(ba) = body(world, &self.desc.a) else { return Some((Vec3::ZERO, Vec3::ZERO)) };
        let com = gv(ba.center_of_mass());
        let by = |f: u8, v: Vec3| match f {
            0 => a.rot * v,
            1 => b.rot * v,
            _ => v,
        };
        let from = |p: Vec3, f: Vec3| (f, (p - com).cross(f));
        Some(match self.desc.class {
            Class::BodyForce { force } => (force, Vec3::ZERO),
            Class::BodyThrust { force, location } => from(a.p + a.rot * location, a.rot * force),
            Class::VectorForce { force, relative_to, at_com } => from(if at_com { com } else { a.p }, by(relative_to, force)),
            Class::Torque { torque, relative_to } => (Vec3::ZERO, by(relative_to, torque)),
            Class::RocketPropulsion { target_offset, target_radius, cartoon_factor, max_speed, max_thrust, max_torque, turn_p, turn_d, firing: true } => {
                let held = gv(ba.user_force()) + gv(world.gravity) * (ba.mass() * ba.gravity_scale());
                let goal = b.p + b.rot * target_offset;
                eval_rocket(a.p, a.rot, a.v, a.w, inertia(ba, &a.rot), held, gv(ba.user_torque()), goal, target_radius, cartoon_factor, max_speed, max_thrust, max_torque, turn_p, turn_d)?
            }
            _ => (Vec3::ZERO, Vec3::ZERO),
        })
    }
}
