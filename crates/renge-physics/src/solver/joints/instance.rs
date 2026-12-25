//! The Instance side (JOINT I): which connectors each Constraint class owns and
//! inserts for each setting, and which property lands in which connector field.
//!
//! physics_joints.rs (studio path) reads the Instance's properties and attachments
//! into a `Desc` every frame; `Inst::apply` writes the fields. JOINT I.0: a parameter
//! change is a plain field write effective at the next row build, the connectors are
//! allocated once in the Instance ctor and keep their K records through every remove /
//! re-add; only BallSocket's friction connector is freed and re-allocated (fresh K).
//! Body roles: A = Attachment0's part, B = Attachment1's part (0 = the world).
//!
//! Attachment writers are only spelled out for the Hinge (I.1, Studio). For the
//! other classes the points are the attachments' positions and the axes their X
//! (primary) / Y (secondary) axes; perpendicular pairs are the attachment's Y / Z.
//! Rows built on perpendicular pairs are basis-invariant except for box bounds
//! (JOINT-NOTES "attachment writers").

use glam::{Mat3, Quat, Vec3};
use rapier3d::prelude as rp;

use super::dual_rows::{self as d, rad};
use super::{spring_level, Conn, Kind};

/// clampF(x) = clamp(x, ±3.4028235e38) (I.0).
fn clamp_f(x: f32) -> f32 {
    x.max(-f32::MAX).min(f32::MAX)
}

/// Responsiveness R → (K, D) = (0.25·R², R) .
fn kd(r: f32) -> (f32, f32) {
    (0.25 * r * r, r)
}

/// One end of a constraint: its body (None = the world / an anchored part, whose
/// frame is then in world space), the attachment frame in that body, and the part's
/// assembly mass (Studio, the spring arbiter's).
#[derive(Debug, Clone, Copy)]
pub struct End {
    pub body: Option<rp::RigidBodyHandle>,
    pub pos: Vec3,
    /// Columns: the attachment's X (primary), Y (secondary), Z axes.
    pub rot: Mat3,
    pub mass: f32,
}

impl End {
    pub const WORLD: End = End { body: None, pos: Vec3::ZERO, rot: Mat3::IDENTITY, mass: 0.0 };
    fn x(&self) -> Vec3 {
        self.rot.x_axis
    }
    fn y(&self) -> Vec3 {
        self.rot.y_axis
    }
    fn z(&self) -> Vec3 {
        self.rot.z_axis
    }
}

/// Classic properties of each class, as the Instance holds them (degrees as degrees).
#[derive(Debug, Clone, PartialEq)]
pub enum Class {
    Hinge { actuator: u32, ang_resp: f32, ang_speed: f32, ang_vel: f32, lower: f32, upper: f32, motor_max_acc: f32, motor_max_torque: f32, restitution: f32, servo_max_torque: f32, target: f32, limits: bool },
    BallSocket { max_friction: f32, restitution: f32, twist_lower: f32, twist_upper: f32, upper: f32, limits: bool, twist_limits: bool },
    /// Prismatic (0), Cylindrical (1), SlidingBall (2).
    Sliding { variant: u8, actuator: u32, lin_resp: f32, lower: f32, upper: f32, motor_max_acc: f32, motor_max_force: f32, restitution: f32, servo_max_force: f32, speed: f32, target: f32, velocity: f32, limits: bool, ang: Option<CylAngular> },
    Universal { max_angle: f32, restitution: f32, limits: bool },
    Plane,
    Rod { length: f32, limit0: f32, limit1: f32, limits: bool },
    Rope { length: f32, restitution: f32, winch: bool, winch_force: f32, winch_resp: f32, winch_speed: f32, winch_target: f32 },
    Spring { damping: f32, free_length: f32, max_force: f32, max_length: f32, min_length: f32, stiffness: f32, limits: bool },
    Torsion { damping: f32, max_angle: f32, max_torque: f32, restitution: f32, stiffness: f32, limits: bool },
    /// `position` = Position (world) when OneAttachment; `basis` = the ForceRelativeTo
    /// frame's rotation for PerAxis (0 Attachment0, 1 Attachment1, 2 World).
    AlignPosition { one_attachment: bool, position: Vec3, magnitude_mode: bool, relative_to: u8, max_force: f32, max_axes_force: Vec3, max_velocity: f32, responsiveness: f32, at_com: bool, reaction: bool, rigid: bool },
    /// `target` = the world frame (PrimaryAxis / SecondaryAxis) for OneAttachment;
    /// `look_at` = LookAtPosition (world) for OneAttachment PrimaryAxisLookAt.
    AlignOrientation { one_attachment: bool, target: Mat3, look_at: Vec3, align_type: u32, primary_only: bool, max_ang_vel: f32, max_torque: f32, responsiveness: f32, reaction: bool, rigid: bool },
    AngularVelocity { ang_vel: Vec3, max_torque: f32, relative_to: u8, reaction: bool },
    /// JOINT I.13 [J2]: mode 0 Line / 1 Plane / 2 Vector (VelocityConstraintMode),
    /// relative_to (0 Attachment0, 1 Attachment1, 2 World), force_limit_mode (0 Magnitude,
    /// 1 PerAxis).
    LinearVelocity { mode: u32, relative_to: u32, force_limit_mode: u32, limits: bool, max_force: f32, max_axes_force: Vec3, vector_velocity: Vec3, line_direction: Vec3, line_velocity: f32, reaction: bool, plane_velocity: [f32; 2], max_planar_axes_force: [f32; 2], primary_tangent: Vec3, secondary_tangent: Vec3 },
    VectorForce { force: Vec3, relative_to: u8, at_com: bool },
    Torque { torque: Vec3, relative_to: u8 },
    LineForce { magnitude: f32, max_force: f32, inverse_square: bool, at_com: bool, reaction: bool },
    /// RocketPropulsion: slot 78 Studio + turn helper Studio.
    RocketPropulsion { target_offset: Vec3, target_radius: f32, cartoon_factor: f32, max_speed: f32, max_thrust: f32, max_torque: Vec3, turn_p: f32, turn_d: f32, firing: bool },
    /// BodyVelocity (I.15 [J2]): ConstraintLinearVelocity (D3.20) fed by Studio.
    BodyVelocity { velocity: Vec3, max_force: Vec3, p: f32 },
    /// BodyForce (I.15 [J2]): Studio → (F, 0) into the assembly accumulator.
    BodyForce { force: Vec3 },
    /// BodyThrust ([J3] I.15): slot 78 Studio → F = R_part·Force, τ = (R_part·Location +
    /// p_part − c) × F into the assembly accumulator.
    BodyThrust { force: Vec3, location: Vec3 },
    /// BodyAngularVelocity ([J3] I.15): slot 78 Studio → LegacyGyroAngularVelocity (D3.18):
    ///  = clampF(AngularVelocity), = clampF(MaxTorque), = clampF(−MaxTorque),
    ///  = 1 (P is not read).
    BodyAngularVelocity { ang_vel: Vec3, max_torque: Vec3, p: f32 },
    /// BodyPosition ([J3] I.15): slot 78 Studio → LinearSpring (D3.19).
    BodyPosition { position: Vec3, max_force: Vec3, p: f32, d: f32 },
    /// BodyGyro ([J3] I.15): slot 78 Studio → ConstraintBodyAngularVelocity (D3.17, legacy).
    BodyGyro { cframe: Mat3, max_torque: Vec3, p: f32, d: f32 },
    /// Non-kinematic AnimationConstraint (`IsKinematic == false`, D3.14a + D3.15 step 2).
    AnimationConstraint { transform_pos: Vec3, transform_rot: Mat3, linear_strength: f32, linear_damping: f32, max_force: f32, angular_strength: f32, angular_damping: f32, max_torque: f32 },
    /// Legacy 5-DOF hinge (`Rotate`, Studio), optionally actuated by a `VehicleSeat`.
    Rotate { driven: bool, target_ang_vel: f32, max_torque: f32 },
    /// Legacy velocity motor hinge (`RotateV`, Studio).
    RotateV { target_ang_vel: f32, max_torque: f32 },
    /// Legacy position servo hinge (`RotateP`, Studio).
    RotateP { target_angle: f32 },
}

/// Persistent per-instance stepping state for legacy `RotateP` .
#[derive(Debug, Clone, Copy)]
pub struct RotatePState {
    pub current_angle: f32,
    pub target_angle: f32,
    pub axis_z: Vec3,
    pub axis_y: Vec3,
}

/// CylindricalConstraint's rotation part (its second apply table, sub-object
/// Inst; JOINT I.3 [J2]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylAngular {
    pub actuator: u32,
    pub resp: f32,
    pub restitution: f32,
    pub speed: f32,
    pub velocity: f32,
    pub lower: f32,
    pub upper: f32,
    pub motor_max_acc: f32,
    pub motor_max_torque: f32,
    pub servo_max_torque: f32,
    pub target: f32,
    pub inclination: f32,
    pub limits: bool,
}

/// What physics_joints.rs reads each frame.
#[derive(Debug, Clone)]
pub struct Desc {
    pub class: Class,
    pub a: End,
    pub b: End,
    /// KJ+8 == 0xf (I.16): Enabled, both attachments resolved, not one assembly.
    pub in_world: bool,
}

pub struct Inst {
    pub a: End,
    pub b: End,
    /// The connectors the ctor allocates, in field order.
    pub conns: Vec<Conn>,
    /// Which of `conns` are inserted (bit i).
    pub active: u32,
    pub in_world: bool,
    /// SpringConstraint: the (K, D, reduced mass) its arbiter level was picked with (§5:
    /// picked at insertion and on every re-add; Stiffness / Damping re-add, I.8).
    spring_pick: Option<(f32, f32, f32)>,
    /// Legacy RotateP per-step angle state (steps ±0.01 rad/step toward BaseAngle + input).
    pub rotate_p: Option<RotatePState>,
}

/// conn is 0 at construction and assigned at the connector's first registration
/// with the solver (connector dispatch Studio: `conn = ++`, ORDER §1):
/// `apply` gives a key to each connector the first time it is active in the world.
fn key(_next: &mut u64) -> u64 {
    0
}

fn bis(next: &mut u64) -> Conn {
    Conn::new(Kind::BallInSocket { p_a: Vec3::ZERO, p_b: Vec3::ZERO, use_com_a: false }, key(next))
}
fn a2a(next: &mut u64) -> Conn {
    Conn::new(Kind::Align2Axes(d::Align2Axes::new(Vec3::X, Vec3::X, Vec3::Y, Vec3::Z)), key(next))
}
fn motor(next: &mut u64) -> Conn {
    Conn::new(Kind::Motor(d::Motor { axis_a: Vec3::X, max_torque: 0.0, target: 0.0, max_acc: f32::INFINITY, acc_cap: 500000.0 }), key(next))
}
fn servo(next: &mut u64) -> Conn {
    Conn::new(
        Kind::Servo(d::Servo { axis_a: Vec3::X, ref_b: Vec3::Y, ref_target_a: Vec3::Y, ref_zero_a: Vec3::Y, max_torque: 0.0, max_speed: 0.0, limits: false, upper: 0.0, lower: 0.0, target: 0.0, k: 0.0, d: 0.0 }),
        key(next),
    )
}
fn cone(next: &mut u64) -> Conn {
    Conn::new(Kind::Cone(d::Cone { axis_a: Vec3::X, axis_b: Vec3::X, alpha: std::f32::consts::PI, restitution: 0.0 }), key(next))
}
fn sphere(next: &mut u64) -> Conn {
    Conn::new(Kind::Sphere(d::Sphere { p_a: Vec3::ZERO, p_b: Vec3::ZERO, l0: 0.0, l1: 0.0, restitution: 0.0 }), key(next))
}
fn perp(next: &mut u64) -> Conn {
    Conn::new(Kind::Perp2Axes(d::Perp2Axes { axis_a: Vec3::X, axis_b: Vec3::X, servo: false, max_torque: 0.0, max_speed: 0.0, k: 0.0, d: 0.0 }), key(next))
}
fn orient(next: &mut u64) -> Conn {
    Conn::new(
        Kind::Orient(d::Orient { a1: Vec3::X, a2: Vec3::Y, b1: Vec3::X, b2: Vec3::Y, servo: false, anim_spring: false, max_torque: 0.0, max_speed: 0.0, k: 0.0, d: 0.0, u: Vec3::X, t1: Vec3::Y, t2: Vec3::Z }),
        key(next),
    )
}
fn achieve(next: &mut u64) -> Conn {
    Conn::new(
        Kind::Achieve(d::Achieve {
            p_a: Vec3::ZERO,
            p_b: Vec3::ZERO,
            dir: Vec3::X,
            t1: Vec3::Y,
            t2: Vec3::Z,
            at_com: false,
            anim_spring: false,
            max_force: [0.0; 3],
            max_speed: 0.0,
            k: 0.0,
            d: 0.0,
            line: true,
            basis: Mat3::IDENTITY,
            frame: 2,
        }),
        key(next),
    )
}
fn align_chord(next: &mut u64) -> Conn {
    Conn::new(
        Kind::AlignAxisToChord(d::AlignAxisToChord { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis_a: Vec3::X, servo: false, max_torque: 0.0, max_speed: 0.0, k: 0.0, d: 0.0 }),
        key(next),
    )
}
fn body_ang_vel(next: &mut u64) -> Conn {
    Conn::new(
        Kind::BodyAngVel(d::BodyAngVel { target: Vec3::ZERO, hi: Vec3::ZERO, lo: Vec3::ZERO, basis: Mat3::IDENTITY, frame: 2, use_current: false, legacy: false, gyro: None }),
        key(next),
    )
}

impl Inst {
    /// The Instance ctor: its connectors (JOINT §4.0 / I), all with fresh K records.
    pub fn new(desc: &Desc, next: &mut u64) -> Self {
        let conns = match &desc.class {
            // I.1: Align2Axes, BallInSocket, motor, servo, Cone
            Class::Hinge { .. } => vec![a2a(next), bis(next), motor(next), servo(next), cone(next)],
            // I.2: BallInSocket, Cone, Twist, friction (on demand)
            Class::BallSocket { .. } => vec![
                bis(next),
                cone(next),
                Conn::new(Kind::Twist(d::Twist { axis_a: Vec3::X, axis_b: Vec3::X, ref_a: Vec3::Y, ref_b: Vec3::Y, l0: 0.0, l1: 0.0, restitution: 0.0 }), key(next)),
                body_ang_vel(next),
            ],
            // I.3: BallOnAxis, Orientation (Prismatic), motor, servo, InsideOfSphere
            Class::Sliding { variant, .. } => {
                let mut v = vec![
                Conn::new(Kind::BallOnAxis(d::BallOnAxis { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis: Vec3::X, s1: Vec3::Y, s2: Vec3::Z }), key(next)),
                orient(next),
                Conn::new(
                    Kind::SingleLinVel(d::SingleLinVel { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis_a: Vec3::X, axis_b: Vec3::X, max_force: 0.0, max_acc: 0.0, target: 0.0, frame: 0, world_point: false, force_limited: true }),
                    key(next),
                ),
                Conn::new(Kind::LinServo(d::LinServo { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis_a: Vec3::X, target: 0.0, max_speed: 0.0, max_force: 0.0, k: 0.0, d: 0.0 }), key(next)),
                sphere(next),
                ];
                // Cylindrical : + Align2Axes, AngularVelocity (kind 7), ServoMotor
                // (kind 8), Cone (kind 0x16) — the sub-object's / / /
                if *variant == 1 {
                    v.extend([a2a(next), motor(next), servo(next), cone(next)]);
                }
                v
            }
            // I.4: BallInSocket + Perp2Axes + Cone
            Class::Universal { .. } => vec![bis(next), perp(next), cone(next)],
            Class::Plane => vec![Conn::new(Kind::Plane { p_a: Vec3::ZERO, p_b: Vec3::ZERO, normal_a: Vec3::X }, key(next))],
            Class::Rod { .. } => vec![
                Conn::new(Kind::Rod(d::Rod { p_a: Vec3::ZERO, p_b: Vec3::ZERO, length: 0.0, dir: Vec3::X }), key(next)),
                Conn::new(Kind::PosCones(d::PosCones { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis_a: Vec3::X, axis_b: Vec3::X, half_a: 0.0, half_b: 0.0 }), key(next)),
            ],
            // I.7: InsideOfSphere (the Winch at : Open 5, no connector here)
            // I.7: InsideOfSphere, Winch
            Class::Rope { .. } => vec![
                sphere(next),
                Conn::new(Kind::Winch(d::Winch { p_a: Vec3::ZERO, p_b: Vec3::ZERO, cur_len: 0.0, act_len: f32::NAN, target: 0.0, max_speed: 0.0, max_force: 0.0, k: 0.0, d: 0.0, length: f32::NAN }), key(next)),
            ],
            Class::Spring { .. } => vec![
                Conn::new(Kind::Spring(d::Spring { p_a: Vec3::ZERO, p_b: Vec3::ZERO, max_force: 0.0, free_len: 0.0, k: 0.0, d: 0.0, max_len: f32::INFINITY, min_len: 0.0 }), key(next)),
                sphere(next),
            ],
            Class::Torsion { .. } => vec![
                Conn::new(Kind::Torsion(d::Torsion { axis_a: Vec3::X, axis_b: Vec3::X, max_torque: 0.0, k: 0.0, d: 0.0, max_angle: f32::INFINITY }), key(next)),
                cone(next),
            ],
            // I.10: AchievePosition, BallInSocket
            Class::AlignPosition { .. } => vec![achieve(next), bis(next)],
            // I.11: Orientation, Align2Axes, Perp2Axes, AlignAxisToChord
            Class::AlignOrientation { .. } => vec![orient(next), a2a(next), perp(next), align_chord(next)],
            Class::AngularVelocity { .. } => vec![body_ang_vel(next)],
            // I.15: BodyVelocity's ConstraintLinearVelocity (Studio: kind 9, 3 rows, mask 0, flag33 0xff)
            Class::BodyVelocity { .. } => vec![Conn::new(Kind::BodyLinVel { max_force: Vec3::ZERO, target: Vec3::ZERO }, key(next))],
            // I.15: BodyAngularVelocity's creator (kind 0x13, 3 rows, mask 0)
            Class::BodyAngularVelocity { .. } => vec![Conn::new(Kind::LegacyGyro { target: Vec3::ZERO, hi: Vec3::ZERO, lo: Vec3::ZERO, use_current: true }, key(next))],
            // I.15: BodyGyro's creator (kind 0xf, 3 rows; frame 2,
            //  = 0, legacy = 1, basis identity)
            Class::BodyGyro { .. } => {
                let mut c = body_ang_vel(next);
                if let Kind::BodyAngVel(b) = &mut c.kind {
                    b.legacy = true;
                    b.use_current = false;
                    b.frame = 2;
                    b.gyro = Some(Box::new(d::Gyro { target: Mat3::IDENTITY, max_torque: Vec3::ZERO, p: 0.0, d: 0.0, part_rot: Mat3::IDENTITY, filt: [[0.0; 4]; 3] }));
                }
                vec![c]
            }
            // I.15: BodyPosition's creator (LinearSpring, 3 rows)
            Class::BodyPosition { .. } => vec![Conn::new(Kind::LinearSpring(d::LinearSpring { part: Vec3::ZERO, target: Vec3::ZERO, max_force: Vec3::ZERO, k: 0.0, d: 0.0 }), key(next))],
            // I.13 (constructor): the Line , Plane , Vector wrappers'
            // Single / Double / Triple-axis connectors
            Class::LinearVelocity { .. } => vec![
                Conn::new(
                    Kind::SingleLinVel(d::SingleLinVel { p_a: Vec3::ZERO, p_b: Vec3::ZERO, axis_a: Vec3::X, axis_b: Vec3::X, max_force: 0.0, max_acc: f32::INFINITY, target: 0.0, frame: 2, world_point: false, force_limited: true }),
                    key(next),
                ),
                Conn::new(Kind::DoubleLinVel(d::DoubleLinVel::new()), key(next)),
                Conn::new(Kind::TripleLinVel(d::TripleLinVel { basis: Mat3::IDENTITY, p_a: Vec3::ZERO, p_b: Vec3::ZERO, max_force: Vec3::ZERO, target: Vec3::ZERO, frame: 2, bits: 0 }), key(next)),
            ],
            Class::AnimationConstraint { .. } => vec![achieve(next), orient(next)],
            Class::Rotate { .. } => vec![bis(next), a2a(next), motor(next)],
            Class::RotateV { .. } => vec![bis(next), a2a(next), motor(next)],
            Class::RotateP { .. } => vec![bis(next), a2a(next), perp(next)],
            _ => Vec::new(),
        };
        let rotate_p = matches!(desc.class, Class::RotateP { .. }).then_some(RotatePState {
            current_angle: 0.0,
            target_angle: 0.0,
            axis_z: Vec3::Z,
            axis_y: Vec3::Y,
        });
        let mut inst = Inst { a: desc.a, b: desc.b, conns, active: 0, in_world: false, spring_pick: None, rotate_p };
        // Every ctor writes its connectors' fixed modes (e.g. Prismatic's Orientation is
        // the rigid lock, I.3); `apply` does the rest.
        inst.apply(desc, next);
        inst
    }

    /// The property apply tables (I.1–I.14) and the add / remove rules.
    pub fn apply(&mut self, desc: &Desc, next: &mut u64) {
        self.a = desc.a;
        self.b = desc.b;
        self.in_world = desc.in_world;
        let (a, b) = (desc.a, desc.b);
        let was = self.active;
        let mut active = 0u32;
        match &desc.class {
            Class::Hinge { actuator, ang_resp, ang_speed, ang_vel, lower, upper, motor_max_acc, motor_max_torque, restitution, servo_max_torque, target, limits } => {
                // attachment frames : Align2Axes A axis = CF0 X, B axis = CF1 X
                if let Kind::Align2Axes(c) = &mut self.conns[0].kind {
                    c.axis_a = a.x();
                    c.axis_b = b.x();
                    // [J3] Studio: s1 / s2 = Studio(B axis)
                    (c.s1_b, c.s2_b) = d::perp_pair_b(c.axis_b);
                }
                // BallInSocket = CF0.p, = CF1.p
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[1].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Motor(m) = &mut self.conns[2].kind {
                    m.axis_a = a.x();
                    m.target = *ang_vel; // slot 5
                    m.max_acc = motor_max_acc.min(m.acc_cap); // slot 8
                    m.max_torque = clamp_f(*motor_max_torque); // slot 9
                }
                let tr = rad(*target);
                if let Kind::Servo(s) = &mut self.conns[3].kind {
                    s.axis_a = a.x();
                    // slot 12: = Rot(att0 Axis, rad T)·att0 SecondaryAxis, = SecondaryAxis
                    s.ref_target_a = Quat::from_axis_angle(a.x(), tr) * a.y();
                    s.ref_zero_a = a.y();
                    s.ref_b = b.y();
                    s.target = tr - ((tr + std::f32::consts::PI) / (2.0 * std::f32::consts::PI)).floor() * (2.0 * std::f32::consts::PI);
                    let (k, dd) = kd(*ang_resp); // slot 2
                    s.k = k;
                    s.d = dd;
                    s.max_speed = *ang_speed; // slot 4
                    s.limits = *limits; // slot 6
                    // Studio(servo, rad L, rad U): upper, lower
                    s.upper = rad(*upper);
                    s.lower = rad(*lower);
                    s.max_torque = clamp_f(*servo_max_torque); // slot 11
                }
                if let Kind::Cone(c) = &mut self.conns[4].kind {
                    // Cone = Rot(CF0 X, rad((U+L)/2))·CF0 Y, = CF1 Y, α = rad(|U−L|)·0.5
                    c.axis_a = Quat::from_axis_angle(a.x(), rad((upper + lower) * 0.5)) * a.y();
                    c.axis_b = b.y();
                    c.alpha = rad((upper - lower).abs()) * 0.5;
                    c.restitution = *restitution; // slot 10
                }
                active = 0b11;
                match actuator {
                    1 => active |= 1 << 2,
                    2 => active |= 1 << 3,
                    _ => {}
                }
                if *limits {
                    active |= 1 << 4;
                }
            }
            Class::BallSocket { max_friction, restitution, twist_lower, twist_upper, upper, limits, twist_limits } => {
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Cone(c) = &mut self.conns[1].kind {
                    c.axis_a = a.x();
                    c.axis_b = b.x();
                    c.alpha = rad(*upper); // slot 7: the half-angle is UpperAngle itself
                    c.restitution = *restitution; // slot 3
                }
                if let Kind::Twist(t) = &mut self.conns[2].kind {
                    t.axis_a = a.x();
                    t.axis_b = b.x();
                    t.ref_a = a.y();
                    t.ref_b = b.y();
                    t.l1 = rad(*twist_lower); // slot 5 →
                    t.l0 = rad(*twist_upper); // slot 6 →
                    t.restitution = *restitution;
                }
                active = 1;
                if *limits {
                    active |= 1 << 1;
                    if *twist_limits {
                        active |= 1 << 2;
                    }
                }
                // friction (slot 2 Studio): created when T > 0 with a fresh K, freed when T ≤ 0
                if *max_friction > 0.0 {
                    if was & (1 << 3) == 0 {
                        let fresh = body_ang_vel(next);
                        self.conns[3] = fresh;
                    }
                    if let Kind::BodyAngVel(f) = &mut self.conns[3].kind {
                        f.frame = 1;
                        f.legacy = false;
                        f.target = Vec3::ZERO;
                        f.basis = b.rot; // Attachment1's rotation (identity if none)
                        f.hi = Vec3::splat(clamp_f(*max_friction));
                        f.lo = Vec3::splat(clamp_f(-*max_friction));
                    }
                    active |= 1 << 3;
                }
            }
            Class::Sliding { variant, actuator, lin_resp, lower, upper, motor_max_acc, motor_max_force, restitution, servo_max_force, speed, target, velocity, limits, ang } => {
                if let Kind::BallOnAxis(c) = &mut self.conns[0].kind {
                    c.p_a = a.pos;
                    c.p_b = b.pos;
                    c.axis = a.x();
                    c.s1 = a.y();
                    c.s2 = a.z();
                }
                if let Kind::Orient(o) = &mut self.conns[1].kind {
                    // Prismatic's rotation lock: rigid mode = 0 (I.3)
                    o.servo = false;
                    o.a1 = a.x();
                    o.a2 = a.y();
                    o.b1 = b.x();
                    o.b2 = b.y();
                }
                if let Kind::SingleLinVel(m) = &mut self.conns[2].kind {
                    m.p_a = a.pos;
                    m.p_b = b.pos;
                    m.axis_a = a.x();
                    m.axis_b = b.x();
                    m.max_acc = clamp_f(*motor_max_acc); // slot 5 (the base ctor clampF's it too)
                    m.max_force = clamp_f(*motor_max_force); // slot 6
                    m.target = *velocity; // slot 12 (not negated, unlike LinearVelocity's Line)
                    // [J2] SingleAxisLinearVelocity constructor: frame 0 (A), 0 (point
                    // in A), |= 1 (force-limited), = +∞; the base constructor then
                    // writes / / from the Instance
                    m.frame = 0;
                    m.world_point = false;
                    m.force_limited = true;
                }
                if let Kind::LinServo(s) = &mut self.conns[3].kind {
                    s.p_a = a.pos;
                    s.p_b = b.pos;
                    s.axis_a = a.x();
                    let (k, dd) = kd(*lin_resp); // slot 3
                    s.k = k;
                    s.d = dd;
                    s.max_force = clamp_f(*servo_max_force); // slot 8
                    s.max_speed = *speed; // slot 9
                    s.target = *target; // slot 10
                }
                if let Kind::Sphere(s) = &mut self.conns[4].kind {
                    // slot 4: centre = att0.p + ((L+U)/2)·att0 Axis, radius = |U−L|·0.5
                    s.p_a = a.pos + a.x() * ((lower + upper) * 0.5);
                    s.p_b = b.pos;
                    s.l0 = (upper - lower).abs() * 0.5;
                    s.l1 = 0.0;
                    s.restitution = *restitution; // slot 7
                }
                active = 1;
                if *variant == 0 {
                    active |= 1 << 1;
                }
                match actuator {
                    1 => active |= 1 << 2,
                    2 => active |= 1 << 3,
                    _ => {}
                }
                if *limits {
                    active |= 1 << 4;
                }
                if let (1, Some(g)) = (*variant, ang) {
                    // [J2] apply table. Rotation axis in A (Studio / Studio):
                    // ax = cos i·X0 + sin i·Y0, perp = cos i·Y0 − sin i·X0 (i = rad InclinationAngle,
                    // Inst); slot 7 Studio writes the A side from them.
                    // [J3] the B side is the attachment writer Studio (main,
                    // Attachment1 branch): Align2Axes B = CF1 X , Servo / Cone =
                    // CF1 Y — no inclination on Attachment1 (lab J6: the Wheel's X swings onto the
                    // inclined axis).
                    let inc = rad(g.inclination);
                    let (si, ci) = inc.sin_cos();
                    let ax = a.x() * ci + a.y() * si;
                    let perp = a.y() * ci - a.x() * si;
                    let bx = b.x();
                    let bperp = b.y();
                    if let Kind::Align2Axes(c) = &mut self.conns[5].kind {
                        c.axis_a = ax; // Studio
                        c.axis_b = bx;
                        (c.s1_b, c.s2_b) = d::perp_pair_b(bx); // Studio
                    }
                    if let Kind::Motor(m) = &mut self.conns[6].kind {
                        m.axis_a = ax;
                        m.target = g.velocity; // slot 6 Studio →
                        m.max_acc = g.motor_max_acc.min(m.acc_cap); // slot 9 Studio
                        m.max_torque = clamp_f(g.motor_max_torque); // slot 10 Studio
                    }
                    let tr = rad(g.target);
                    if let Kind::Servo(s) = &mut self.conns[7].kind {
                        s.axis_a = ax;
                        // slot 12 Studio: = Rot(ax, rad T)·perp, = att0 Y
                        s.ref_target_a = Quat::from_axis_angle(ax, tr) * perp;
                        s.ref_zero_a = a.y();
                        s.ref_b = bperp;
                        s.target = tr - ((tr + std::f32::consts::PI) / (2.0 * std::f32::consts::PI)).floor() * (2.0 * std::f32::consts::PI);
                        let (k, dd) = kd(g.resp); // slot 3 Studio → /
                        s.k = k;
                        s.d = dd;
                        s.max_speed = g.speed; // slot 5 Studio →
                        s.limits = g.limits; // slot 2 Studio →
                        s.upper = rad(g.upper); // slot 8 Studio
                        s.lower = rad(g.lower);
                        s.max_torque = clamp_f(g.servo_max_torque); // slot 11 Studio →
                    }
                    if let Kind::Cone(c) = &mut self.conns[8].kind {
                        // slot 8: = Rot(ax, rad((U+L)/2))·perp, α = rad|U−L|·0.5
                        c.axis_a = Quat::from_axis_angle(ax, rad((g.upper + g.lower) * 0.5)) * perp;
                        c.axis_b = bperp;
                        c.alpha = rad((g.upper - g.lower).abs()) * 0.5;
                        c.restitution = g.restitution; // slot 4 Studio →
                    }
                    active |= 1 << 5;
                    match g.actuator {
                        1 => active |= 1 << 6,
                        2 => active |= 1 << 7,
                        _ => {}
                    }
                    if g.limits {
                        active |= 1 << 8;
                    }
                }
            }
            Class::Universal { max_angle, restitution, limits } => {
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Perp2Axes(p) = &mut self.conns[1].kind {
                    // [J3] attachment writer Studio (slot 90): Perp2Axes / = CF0 Y /
                    // CF1 Y (Studio / Studio copy the vector); Cone / = CF0 X / CF1 X
                    p.axis_a = a.y();
                    p.axis_b = b.y();
                    p.servo = false;
                }
                if let Kind::Cone(c) = &mut self.conns[2].kind {
                    c.axis_a = a.x(); // slot 1: Cone = Attachment0's axis
                    c.axis_b = b.x();
                    c.alpha = rad(*max_angle);
                    c.restitution = *restitution;
                }
                active = 0b11 | if *limits { 1 << 2 } else { 0 };
            }
            Class::Plane => {
                if let Kind::Plane { p_a, p_b, normal_a } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                    *normal_a = a.x();
                }
                active = 1;
            }
            Class::Rod { length, limit0, limit1, limits } => {
                if let Kind::Rod(r) = &mut self.conns[0].kind {
                    r.p_a = a.pos;
                    r.p_b = b.pos;
                    r.length = *length; // slot 0
                }
                if let Kind::PosCones(c) = &mut self.conns[1].kind {
                    c.p_a = a.pos;
                    c.p_b = b.pos;
                    c.axis_a = a.x();
                    c.axis_b = b.x();
                    c.half_a = rad(*limit0); // slots 1/2
                    c.half_b = rad(*limit1);
                }
                active = 1 | if *limits { 1 << 1 } else { 0 };
            }
            Class::Rope { length, restitution, winch, winch_force, winch_resp, winch_speed, winch_target } => {
                if let Kind::Sphere(s) = &mut self.conns[0].kind {
                    s.p_a = a.pos;
                    s.p_b = b.pos;
                    s.l0 = *length; // Lmax = Length (slot 0)
                    s.l1 = 0.0;
                    s.restitution = *restitution; // slot 1
                }
                if let Kind::Winch(w) = &mut self.conns[1].kind {
                    w.p_a = a.pos;
                    w.p_b = b.pos;
                    // slot 0: Length → (on a change only: the callback moves ℓ)
                    if w.length != *length {
                        w.length = *length;
                        w.act_len = *length;
                    }
                    w.max_force = clamp_f(*winch_force); // slot 3
                    w.k = 0.25 * winch_resp * winch_resp; // slot 4
                    w.d = *winch_resp;
                    w.max_speed = *winch_speed; // slot 5
                    w.target = *winch_target; // slot 6
                }
                // slot 2 : WinchEnabled → the Winch instead of InsideOfSphere
                active = if *winch { 1 << 1 } else { 1 };
            }
            Class::Spring { damping, free_length, max_force, max_length, min_length, stiffness, limits } => {
                if let Kind::Spring(s) = &mut self.conns[0].kind {
                    s.p_a = a.pos;
                    s.p_b = b.pos;
                    s.k = *stiffness; // slot 0
                    s.d = *damping;
                    s.free_len = *free_length; // slot 1
                    s.max_force = clamp_f(*max_force); // slot 3
                    // slot 2: off → = +∞, = 0; on → MinLength / MaxLength
                    if *limits {
                        s.max_len = *max_length;
                        s.min_len = *min_length;
                    } else {
                        s.max_len = f32::INFINITY;
                        s.min_len = 0.0;
                    }
                }
                if let Kind::Sphere(s) = &mut self.conns[1].kind {
                    s.p_a = a.pos;
                    s.p_b = b.pos;
                    s.l0 = *max_length;
                    s.l1 = *min_length;
                }
                active = 1 | if *limits { 1 << 1 } else { 0 };
                // §5: the spring arbiter picks conn at insertion and on every re-add
                // (Stiffness / Damping change, I.8), from K, D and the parts' reduced mass.
                // Anchored / world ends have inv_m = 0 so μ = m_dynamic instead of 0 / NaN.
                let inv_m = |e: &End| if e.body.is_some() && e.mass > 0.0 { 1.0 / e.mass } else { 0.0 };
                let inv_sum = inv_m(&a) + inv_m(&b);
                let m = if inv_sum > 0.0 { 1.0 / inv_sum } else { 0.0 };
                let pick = (*stiffness, *damping, m);
                if self.spring_pick != Some(pick) || was & 1 == 0 {
                    self.conns[0].max_level = if m > 0.0 { spring_level(*stiffness, *damping, m) } else { 2 };
                    self.spring_pick = Some(pick);
                }
            }
            Class::Torsion { damping, max_angle, max_torque, restitution, stiffness, limits } => {
                // [J3] attachment writer Studio (slot 90): TorsionSpring and Cone / =
                // CF0 Y / CF1 Y (the secondary axes), not X
                if let Kind::Torsion(t) = &mut self.conns[0].kind {
                    t.axis_a = a.y();
                    t.axis_b = b.y();
                    t.d = *damping; // slot 0
                    t.k = *stiffness;
                    t.max_torque = clamp_f(*max_torque); // slot 3
                    if *limits {
                        t.max_angle = rad(*max_angle); // slot 2, only while LimitsEnabled
                    }
                }
                if let Kind::Cone(c) = &mut self.conns[1].kind {
                    c.axis_a = a.y();
                    c.axis_b = b.y();
                    c.alpha = rad(*max_angle);
                    c.restitution = *restitution; // slot 5
                }
                active = 1 | if *limits { 1 << 1 } else { 0 };
            }
            Class::AlignPosition { one_attachment, position, magnitude_mode, relative_to, max_force, max_axes_force, max_velocity, responsiveness, at_com, reaction, rigid } => {
                let pb = if *one_attachment { *position } else { b.pos };
                if let Kind::Achieve(c) = &mut self.conns[0].kind {
                    c.p_a = a.pos;
                    c.p_b = pb; // slot 11: OneAttachment → Position (world)
                    c.at_com = *at_com; // slot 0
                    c.max_speed = *max_velocity; // slot 9
                    let (k, dd) = kd(*responsiveness); // slot 13
                    c.k = k;
                    c.d = dd;
                    c.line = *magnitude_mode; // slot 3: Magnitude → = 1
                    if *magnitude_mode {
                        c.max_force = [*max_force; 3];
                    } else {
                        c.max_force = max_axes_force.to_array();
                        c.frame = *relative_to;
                        c.basis = match relative_to {
                            0 => a.rot,
                            1 => b.rot,
                            _ => Mat3::IDENTITY,
                        };
                    }
                }
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[1].kind {
                    *p_a = a.pos;
                    *p_b = pb;
                }
                // slot 12: ReactionForceEnabled → conn bit 1 of both
                for c in &mut self.conns {
                    c.no_reaction = !*reaction;
                }
                // slot 15: RigidityEnabled swaps AchievePosition for BallInSocket
                active = if *rigid { 1 << 1 } else { 1 };
            }
            Class::AlignOrientation { one_attachment, target, look_at, align_type, primary_only, max_ang_vel, max_torque, responsiveness, reaction, rigid } => {
                // OneAttachment: B = world, B's axes = the target frame's (I.11 has no
                // OneAttachment row: inferred like AlignPosition's, JOINT-NOTES)
                let (b1, b2) = if *one_attachment { (target.x_axis, target.y_axis) } else { (b.x(), b.y()) };
                let (k, dd) = kd(*responsiveness); // slot 12
                let servo = !*rigid; // slot 14
                if let Kind::Orient(o) = &mut self.conns[0].kind {
                    o.a1 = a.x();
                    o.a2 = a.y();
                    o.b1 = b1;
                    o.b2 = b2;
                    o.servo = servo;
                    o.anim_spring = false;
                    o.max_speed = *max_ang_vel;
                    o.max_torque = clamp_f(*max_torque);
                    o.k = k;
                    o.d = dd;
                }
                if let Kind::Align2Axes(c) = &mut self.conns[1].kind {
                    c.axis_a = a.x();
                    c.axis_b = b1;
                    // [J3] Studio: s1 / s2 = Studio(B axis)
                    (c.s1_b, c.s2_b) = d::perp_pair_b(b1);
                    c.servo = servo;
                    c.max_speed = *max_ang_vel;
                    c.max_torque = clamp_f(*max_torque);
                    c.k = k;
                    c.d = dd;
                }
                if let Kind::Perp2Axes(p) = &mut self.conns[2].kind {
                    p.axis_a = a.x();
                    p.axis_b = b1;
                    p.servo = servo;
                    p.max_speed = *max_ang_vel;
                    p.max_torque = clamp_f(*max_torque);
                    p.k = k;
                    p.d = dd;
                }
                if let Kind::AlignAxisToChord(c) = &mut self.conns[3].kind {
                    c.p_a = a.pos;
                    c.p_b = if *one_attachment { *look_at } else { b.pos };
                    c.axis_a = a.x();
                    c.servo = servo;
                    c.max_speed = *max_ang_vel;
                    c.max_torque = clamp_f(*max_torque);
                    c.k = k;
                    c.d = dd;
                }
                for c in &mut self.conns {
                    c.no_reaction = !*reaction; // slot 11
                }
                // which one (slot 0, Studio): legacy pair for AlignType 0/1, current API 2..5
                active = match (align_type, primary_only) {
                    (0, false) | (1, false) | (5, _) => 1,
                    (0, true) | (2, _) => 1 << 1,
                    (1, true) | (3, _) => 1 << 2,
                    (4, _) => 1 << 3,
                    _ => 0,
                };
            }
            Class::AngularVelocity { ang_vel, max_torque, relative_to, reaction } => {
                if let Kind::BodyAngVel(f) = &mut self.conns[0].kind {
                    f.target = *ang_vel; // slot 0
                    f.hi = Vec3::splat(*max_torque); // slot 1
                    f.lo = Vec3::splat(-*max_torque);
                    f.frame = *relative_to; // slot 4
                    f.basis = match relative_to {
                        0 => a.rot,
                        1 => b.rot,
                        _ => Mat3::IDENTITY,
                    };
                    f.legacy = false;
                }
                self.conns[0].no_reaction = !*reaction; // slot 2
                active = 1;
            }
            Class::LinearVelocity { mode, relative_to, force_limit_mode, limits, max_force, max_axes_force, vector_velocity, line_direction, line_velocity, reaction, plane_velocity, max_planar_axes_force, primary_tangent, secondary_tangent } => {
                // [J2] apply table: slot 0 ForceLimitMode (Studio → Plane Studio,
                // Vector), slot 1 ForceLimitsEnabled (maps to bit 0 of each wrapper's
                // connector), slot 2 LineDirection (Studio: world axis , only RelativeTo World),
                // slot 3 LineVelocity (Studio: stored NEGATED in ), slot 4 MaxAxesForce,
                // slot 5 MaxForce (clampF), slot 9 RelativeTo (frame Studio: 0/1/2 = A/B/world;
                // conn bit 1 cleared only for RelativeTo Attachment1 with ReactionForceEnabled),
                // slot 11 VectorVelocity (Studio: = attachment rotation (RelativeTo's) · v).
                let clamp_f = |x: f32| x.max(-3.4028235e38).min(3.4028235e38);
                let frame = (*relative_to).min(2) as u8;
                let no_reaction = !(*relative_to == 1 && *reaction);
                let att_rot = match relative_to {
                    0 => a.rot,
                    1 => b.rot,
                    _ => Mat3::IDENTITY,
                };
                if let Kind::SingleLinVel(m) = &mut self.conns[0].kind {
                    m.force_limited = *limits;
                    m.max_force = clamp_f(*max_force);
                    m.target = -*line_velocity;
                    m.frame = frame;
                    // the LineDirection setter writes the world axis only for RelativeTo World;
                    // the attachment-relative axis (frames 0 / 1) is the attachment's X (stand-in, Open 15)
                    m.axis_a = if frame == 2 { line_direction.normalize_or_zero() } else { a.x() };
                    m.axis_b = b.x();
                    m.p_a = a.pos;
                    m.p_b = b.pos;
                }
                if let Kind::TripleLinVel(m) = &mut self.conns[2].kind {
                    // Studio / Studio / Studio: Magnitude → three × MaxForce, bit 1;
                    // PerAxis → MaxAxesForce, bit 1 clear (each clampF)
                    let mut bits = if *limits { 1 } else { 0 };
                    if *force_limit_mode == 0 {
                        m.max_force = Vec3::splat(clamp_f(*max_force));
                        bits |= 2;
                    } else {
                        m.max_force = Vec3::new(clamp_f(max_axes_force.x), clamp_f(max_axes_force.y), clamp_f(max_axes_force.z));
                    }
                    m.bits = bits;
                    m.frame = frame;
                    m.target = att_rot * *vector_velocity;
                    m.p_a = a.pos;
                    m.p_b = b.pos;
                }
                if let Kind::DoubleLinVel(m) = &mut self.conns[1].kind {
                    // [J3] the Plane wrapper , JOINT I.13 [J3]:
                    // ForceLimitMode / MaxForce / MaxPlanarAxesForce (Studio / ec620 / ec630):
                    // Magnitude → = = clampF(MaxForce), bit 1 set; PerAxis →
                    // clampF(MaxPlanarAxesForce.x / .y), bit 1 clear. ForceLimitsEnabled → bit 0
                    // . PlaneVelocity → / as is .
                    let mut bits = if *limits { 1 } else { 0 };
                    if *force_limit_mode == 0 {
                        m.max_force = [clamp_f(*max_force); 2];
                        bits |= 2;
                    } else {
                        m.max_force = [clamp_f(max_planar_axes_force[0]), clamp_f(max_planar_axes_force[1])];
                    }
                    m.bits = bits;
                    m.target = *plane_velocity;
                    // the world tangents (wrapper / ): Studio / Studio
                    m.set_world_tangents(*primary_tangent, *secondary_tangent);
                    // RelativeTo : conn = Studio(v); the attachment writer
                    // Studio : conn = CF0.p, wrapper /
                    //  = CF0 X / Y; conn = CF1.p, wrapper / = CF1 X / Y; then
                    // Studio writes the axes of the current frame, normalised, to /
                    m.frame = frame;
                    m.p_a = a.pos;
                    m.p_b = b.pos;
                    let (p, q) = match frame {
                        0 => (a.x(), a.y()),
                        1 => (b.x(), b.y()),
                        _ => (m.world_p, m.world_s),
                    };
                    m.axes = [p.normalize_or_zero(), q.normalize_or_zero()];
                }
                for c in &mut self.conns {
                    c.no_reaction = no_reaction;
                }
                if self.in_world {
                    match mode {
                        0 => active |= 1,
                        1 => active |= 1 << 1,
                        _ => active |= 1 << 2,
                    }
                }
            }
            // A plain push has no rows (servos.rs adds it to the body).
            Class::VectorForce { .. } | Class::Torque { .. } | Class::LineForce { .. } | Class::BodyForce { .. } | Class::BodyThrust { .. } | Class::RocketPropulsion { .. } => {}
            Class::BodyVelocity { velocity, max_force, .. } => {
                if let Kind::BodyLinVel { max_force: f, target } = &mut self.conns[0].kind {
                    *target = *velocity;
                    *f = Vec3::new(clamp_f(max_force.x), clamp_f(max_force.y), clamp_f(max_force.z));
                }
                if self.in_world && a.body.is_some() {
                    active = 1;
                }
            }
            Class::BodyAngularVelocity { ang_vel, max_torque, .. } => {
                if let Kind::LegacyGyro { target, hi, lo, use_current } = &mut self.conns[0].kind {
                    *target = Vec3::new(clamp_f(ang_vel.x), clamp_f(ang_vel.y), clamp_f(ang_vel.z));
                    *hi = Vec3::new(clamp_f(max_torque.x), clamp_f(max_torque.y), clamp_f(max_torque.z));
                    *lo = Vec3::new(clamp_f(-max_torque.x), clamp_f(-max_torque.y), clamp_f(-max_torque.z));
                    *use_current = true; //  = 1
                }
                if self.in_world && a.body.is_some() {
                    active = 1;
                }
            }
            Class::BodyPosition { position, max_force, p, d } => {
                if let Kind::LinearSpring(c) = &mut self.conns[0].kind {
                    // Studio: = clampF(MaxForce ×3); K / D ( / ) = P / D
                    // through Studio(&P, &D, world dt); the points per step (from the pose, in
                    // the row build): A = the centre of mass, B = Position + (c − p_part)
                    c.max_force = Vec3::new(clamp_f(max_force.x), clamp_f(max_force.y), clamp_f(max_force.z));
                    let (k, dd) = d::mover_kd(*p, *d, d::MOVER_DT);
                    c.k = k;
                    c.d = dd;
                    c.target = *position;
                    c.part = a.pos;
                }
                if self.in_world && a.body.is_some() {
                    active = 1;
                }
            }
            Class::BodyGyro { cframe, max_torque, p, d } => {
                if let Kind::BodyAngVel(b) = &mut self.conns[0].kind {
                    if let Some(g) = b.gyro.as_mut() {
                        g.target = *cframe;
                        g.max_torque = *max_torque;
                        g.p = *p;
                        g.d = *d;
                        g.part_rot = a.rot;
                    }
                }
                if self.in_world && a.body.is_some() {
                    active = 1;
                }
            }
            Class::AnimationConstraint { transform_pos, transform_rot, linear_strength, linear_damping, max_force, angular_strength, angular_damping, max_torque } => {
                // Target frame A0_eff = A0 * Transform (Part1 = Part0 * A0 * Transform * A1^-1).
                let a0_pos = a.pos + a.rot * *transform_pos;
                let a0_rot = a.rot * *transform_rot;
                if let Kind::Achieve(c) = &mut self.conns[0].kind {
                    c.p_a = a0_pos;
                    c.p_b = b.pos;
                    c.at_com = false;
                    c.anim_spring = true;
                    c.k = *linear_strength;
                    c.d = *linear_damping;
                    c.max_force = [clamp_f(*max_force); 3];
                }
                self.conns[0].floor = self.conns[0].kind.floor([0.0; 2], d::MOVER_DT);
                if let Kind::Orient(o) = &mut self.conns[1].kind {
                    o.a1 = a0_rot.x_axis;
                    o.a2 = a0_rot.y_axis;
                    o.b1 = b.x();
                    o.b2 = b.y();
                    o.servo = true;
                    o.anim_spring = true;
                    o.k = *angular_strength;
                    o.d = *angular_damping;
                    o.max_torque = clamp_f(*max_torque);
                }
                self.conns[1].floor = self.conns[1].kind.floor([0.0; 2], d::MOVER_DT);
                active = 0b11;
            }
            Class::Rotate { driven, target_ang_vel, max_torque } => {
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Align2Axes(c) = &mut self.conns[1].kind {
                    c.axis_a = -a.z();
                    c.axis_b = -b.z();
                    (c.s1_b, c.s2_b) = d::perp_pair_b(c.axis_b);
                    c.servo = false;
                }
                if *driven {
                    if let Kind::Motor(m) = &mut self.conns[2].kind {
                        m.axis_a = -a.z();
                        m.target = *target_ang_vel;
                        m.max_acc = m.acc_cap;
                        m.max_torque = clamp_f(*max_torque);
                    }
                    active = 0b111;
                } else {
                    active = 0b11;
                }
            }
            Class::RotateV { target_ang_vel, max_torque } => {
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Align2Axes(c) = &mut self.conns[1].kind {
                    c.axis_a = -a.z();
                    c.axis_b = -b.z();
                    (c.s1_b, c.s2_b) = d::perp_pair_b(c.axis_b);
                    c.servo = false;
                }
                if let Kind::Motor(m) = &mut self.conns[2].kind {
                    m.axis_a = -a.z();
                    m.target = *target_ang_vel;
                    m.max_acc = m.acc_cap;
                    m.max_torque = clamp_f(*max_torque);
                }
                active = 0b111;
            }
            Class::RotateP { target_angle } => {
                if let Kind::BallInSocket { p_a, p_b, .. } = &mut self.conns[0].kind {
                    *p_a = a.pos;
                    *p_b = b.pos;
                }
                if let Kind::Align2Axes(c) = &mut self.conns[1].kind {
                    c.axis_a = -a.z();
                    c.axis_b = -b.z();
                    (c.s1_b, c.s2_b) = d::perp_pair_b(c.axis_b);
                    c.servo = false;
                }
                let cur = if let Some(rp) = self.rotate_p.as_mut() {
                    rp.target_angle = *target_angle;
                    rp.axis_z = a.z();
                    rp.axis_y = a.y();
                    rp.current_angle
                } else {
                    0.0
                };
                if let Kind::Perp2Axes(p) = &mut self.conns[2].kind {
                    p.axis_a = Quat::from_axis_angle(a.z(), cur) * a.y();
                    p.axis_b = b.x();
                    p.servo = false;
                }
                active = 0b111;
            }
        }
        // the mode setters' conn (RigidityEnabled → servo flags, [J2])
        for c in &mut self.conns {
            c.refresh_mask();
        }
        // first registration (ORDER §1): keys in the order the connectors enter the world
        if self.in_world {
            for (i, c) in self.conns.iter_mut().enumerate() {
                if active & (1 << i) != 0 && c.key == 0 {
                    *next += 1;
                    c.key = *next;
                }
            }
        }
        self.active = active;
    }
}
