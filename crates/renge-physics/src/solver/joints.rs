//! Joints and constraints as `ik.rs` solves them: the constraint Instances
//! (`instance.rs`) as connectors, each with its rows (builders in `dual_rows.rs`).
//! `drives.rs` and
//! `servos.rs` make rapier's joints from the same descriptions.

pub mod dual_rows;
pub mod instance;

use glam::{Mat3, Vec3};


pub use instance::{Desc, End};

/// Most rows a connector class here declares (BallInSocket, Align2Axes, Orientation,
/// AchievePosition, BodyAngularVelocity: 3; Levitation's 6 is ControllerManager-only).
pub const MAX_ROWS: usize = 3;

// ---------------------------------------------------------------------------------
// Records the builders read

/// The part of the batch's body record (DUAL §0.4, 0x78 bytes) slot 10 reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rec {
    /// rec[0..5]: ṽ, the solve's start iterate (velocity prediction, DUAL §5.1).
    pub v: Vec3,
    pub w: Vec3,
    /// rec: world centre of mass.
    pub com: Vec3,
    /// rec / : v, ω at the step start.
    pub v_ref: Vec3,
    pub w_ref: Vec3,
}

/// The pose a connector reads (D1.1 step 2): body frame in the world; identity for
/// the world / an anchored end (whose attachment frames are stored in world space).
#[derive(Debug, Clone, Copy)]
pub struct Pose {
    pub r: Mat3,
    pub p: Vec3,
}

impl Pose {
    pub const IDENTITY: Pose = Pose { r: Mat3::IDENTITY, p: Vec3::ZERO };

    #[inline]
    pub fn rot(&self, a: Vec3) -> Vec3 {
        self.r * a
    }
    #[inline]
    pub fn point(&self, a: Vec3) -> Vec3 {
        self.r * a + self.p
    }
}

/// Solver-config fields the joint rows and the write-back read (JOINT D4, values from
/// ITER §5: constructor, re-derived per batch by Studio with L = dt·240).
#[derive(Debug, Clone)]
pub struct JointCfg {
    /// cfg restitution threshold (studs/s).
    pub restitution_threshold: f32,
    /// cfg slop (studs).
    pub slop: f32,
    /// cfg / hinge friction coefficients (v / p lane).
    pub fric_v: f32,
    pub fric_p: f32,
    /// cfg = 3L (deg) max angular correction; cfg fraction.
    pub max_ang: f32,
    pub ang_frac: f32,
    /// cfg = 3L (deg) / cfg = 0.7: Orientation's linear regime / fraction.
    pub orient_max: f32,
    pub orient_frac: f32,
    /// cfg = 0.3L (studs) max linear correction; cfg fraction.
    pub max_lin: f32,
    pub lin_frac: f32,
    /// cfg = 15L (deg) cone max correction; cfg = 1 (deg) slop.
    pub cone_max: f32,
    pub cone_slop: f32,
    /// cfg (u8) = 1: BallInSocket lever arms at the midpoint.
    pub midpoint_lever: bool,
    /// cfg = 0.7 InsideOfSphere position-error fraction.
    pub sphere_frac: f32,
    /// cfg = 0.0087266 (0.5°) servo unwrap threshold.
    pub servo_unwrap: f32,
    /// cfg warm start on.
    pub warm_start: bool,
    /// cfg = solver: adaptive timestepping (STEP: on) → substep integrator.
    pub adaptive: bool,
    /// cfg / : compliance (DUAL §3.2 / §4.1).
    pub compliance_v: f32,
    pub compliance_p: f32,
}

impl JointCfg {
    pub fn for_level(level: u8) -> Self {
        let l = level.max(1) as f32;
        JointCfg {
            restitution_threshold: 1.0,
            slop: 0.05,
            fric_v: 0.02,
            fric_p: 0.01,
            max_ang: 3.0 * l,
            ang_frac: 1.0,
            orient_max: 3.0 * l,
            orient_frac: 0.7,
            max_lin: 0.3 * l,
            lin_frac: 1.0,
            cone_max: 15.0 * l,
            cone_slop: 1.0,
            midpoint_lever: true,
            sphere_frac: 0.7,
            servo_unwrap: 0.0087266,
            warm_start: true,
            adaptive: true,
            compliance_v: 1e-5,
            compliance_p: 1e-3,
        }
    }
}

/// The builders' context: both bodies' records and poses, the cfg, dt = L·h.
pub struct Ctx<'a> {
    pub ra: &'a Rec,
    pub rb: &'a Rec,
    pub pa: &'a Pose,
    pub pb: &'a Pose,
    pub cfg: &'a JointCfg,
    pub h: f32,
    /// The geometric-stiffness output p9 (JOINT D1.4 [J2]): {own[A], own[B], the pair
    /// group's accumulator of B, of A}; `None` = no p9 (each builder skips its GS block).
    pub gs: Option<&'a std::cell::Cell<[Mat3; 4]>>,
    /// The connector's kept λ0 per row (K[r] f64 ), read by the GS blocks.
    pub lam0: [f64; MAX_ROWS],
}

impl Ctx<'_> {
    /// p9[k] += m or −= m .
    pub fn gs_add(&self, k: usize, m: Mat3, add: bool) {
        if let Some(c) = self.gs {
            let mut g = c.get();
            g[k] = if add { g[k] + m } else { g[k] - m };
            c.set(g);
        }
    }
}

// ---------------------------------------------------------------------------------
// The scratch row (DUAL §2.3 / JOINT D1.2, 0xb0 bytes)

/// The scratch row is CORE's `rows::DualRow` (DUAL §2.3 / JOINT D1.2, 0xb0 bytes):
/// λ (, f64 pair), rhs = (b, e) , lo / hi per lane ( / ), ω ,
/// `jv` (: A.lin, A.ang, B.lin, B.ang) and `jp` (the second copy, ..).
pub use super::rows::DualRow;

/// What the slot-10 builders do to a row.
pub trait RowExt {
    #[cfg(test)]
    fn prepare(&mut self);
    fn set_j(&mut self, al: Vec3, aa: Vec3, bl: Vec3, ba: Vec3);
    fn inactive(&mut self);
    fn jdotv(&self, cx: &Ctx) -> f32;
}

impl RowExt for DualRow {
    /// D1.1 step 1: bounds ±∞, ω = (1, 1); λ, b, e and J start at 0 (as `DualBatch::begin`).
    #[cfg(test)]
    fn prepare(&mut self) {
        *self = DualRow { lo: [f32::NEG_INFINITY; 2], hi: [f32::INFINITY; 2], omega: [1.0; 2], ..DualRow::default() };
    }

    /// Both Jacobian copies (every joint class writes them identically, D1.2).
    #[inline]
    fn set_j(&mut self, al: Vec3, aa: Vec3, bl: Vec3, ba: Vec3) {
        self.jv = [al, aa, bl, ba];
        self.jp = self.jv;
    }

    /// "inactive row" (JOINT D3 notation): J = (−1,0,0 | 0) / (1,0,0 | 0), b = e = 0,
    /// every bound 0, warm start 0.
    fn inactive(&mut self) {
        self.set_j(Vec3::new(-1.0, -0.0, -0.0), Vec3::ZERO, Vec3::X, Vec3::ZERO);
        self.rhs = [0.0, 0.0];
        self.lo = [0.0, 0.0];
        self.hi = [0.0, 0.0];
        self.lambda = [0.0, 0.0];
    }

    /// J·v with the current velocities (rec[0..5]).
    #[inline]
    fn jdotv(&self, cx: &Ctx) -> f32 {
        self.jv[0].dot(cx.ra.v) + self.jv[1].dot(cx.ra.w) + self.jv[2].dot(cx.rb.v) + self.jv[3].dot(cx.rb.w)
    }

}

// ---------------------------------------------------------------------------------
// Connectors

/// The connector classes (JOINT §4.0) with their own parameters.
#[derive(Clone)]
pub enum Kind {
    BallInSocket { p_a: Vec3, p_b: Vec3, use_com_a: bool },
    Align2Axes(dual_rows::Align2Axes),
    Motor(dual_rows::Motor),
    Servo(dual_rows::Servo),
    Cone(dual_rows::Cone),
    Spring(dual_rows::Spring),
    Torsion(dual_rows::Torsion),
    Sphere(dual_rows::Sphere),
    Rod(dual_rows::Rod),
    BallOnAxis(dual_rows::BallOnAxis),
    Perp2Axes(dual_rows::Perp2Axes),
    Twist(dual_rows::Twist),
    PosCones(dual_rows::PosCones),
    Achieve(dual_rows::Achieve),
    Orient(dual_rows::Orient),
    BodyAngVel(dual_rows::BodyAngVel),
    Plane { p_a: Vec3, p_b: Vec3, normal_a: Vec3 },
    LinServo(dual_rows::LinServo),
    SingleLinVel(dual_rows::SingleLinVel),
    /// D3.22 DoubleAxisLinearVelocity (LinearVelocity Plane mode, [J3]).
    DoubleLinVel(dual_rows::DoubleLinVel),
    TripleLinVel(dual_rows::TripleLinVel),
    Winch(dual_rows::Winch),
    /// D3.20 ConstraintLinearVelocity (BodyVelocity): max force, target.
    BodyLinVel { max_force: Vec3, target: Vec3 },
    /// D3.18 LegacyGyroAngularVelocity (BodyAngularVelocity, [J3]): target, hi,
    ///  lo, use current ω.
    LegacyGyro { target: Vec3, hi: Vec3, lo: Vec3, use_current: bool },
    /// D3.19 LinearSpring (BodyPosition, [J3]).
    LinearSpring(dual_rows::LinearSpring),
    /// AlignAxisToChord (AlignOrientation AlignType.PrimaryAxisLookAt, Studio).
    AlignAxisToChord(dual_rows::AlignAxisToChord),
}

impl Kind {
    /// (nRows conn, mask conn) per class (JOINT §4.0 table). The servo modes of
    /// Orientation / Align2Axes / Perp2Axes / AlignAxisToChord have no block rows: their mode setters
    /// Studio / Studio / Studio / Studio write conn = 0 in servo mode,
    /// 7 / 3 / 1 / 3 rigid ([J2], JOINT I.11).
    pub fn shape(&self) -> (u8, u8) {
        match self {
            Kind::BallInSocket { .. } => (3, 7),
            Kind::Align2Axes(c) => (3, if c.servo { 0 } else { 3 }),
            Kind::Motor(_) | Kind::Servo(_) | Kind::Cone(_) | Kind::Spring(_) | Kind::Torsion(_) | Kind::Sphere(_) => (1, 0),
            Kind::Rod(_) => (1, 1),
            Kind::BallOnAxis(_) => (2, 3),
            Kind::Perp2Axes(c) => (1, if c.servo { 0 } else { 1 }),
            Kind::Twist(_) => (1, 0),
            Kind::PosCones(_) => (2, 0),
            Kind::Achieve(_) => (3, 0),
            Kind::Orient(c) => (3, if c.servo { 0 } else { 7 }),
            Kind::BodyAngVel(_) => (3, 0),
            Kind::Plane { .. } => (1, 0),
            Kind::LinServo(_) => (1, 0),
            Kind::SingleLinVel(_) => (1, 0),
            Kind::DoubleLinVel(_) => (2, 0),
            Kind::TripleLinVel(_) => (3, 0),
            Kind::Winch(_) => (1, 0),
            Kind::BodyLinVel { .. } => (3, 0),
            Kind::LegacyGyro { .. } | Kind::LinearSpring(_) => (3, 0),
            Kind::AlignAxisToChord(c) => (2, if c.servo { 0 } else { 3 }),
        }
    }

    /// Velocity/position compliance floor for this batch's dt (conn / ):
    /// AnimationConstraint soft spring sets floor[0] = 1 / (2·damping·h·ω0 + (h·ω0)²).
    pub fn floor(&self, base: [f32; 2], h: f32) -> [f32; 2] {
        let spring = |strength: f32, damping: f32| -> [f32; 2] {
            let w0 = strength * dual_rows::TAU * dual_rows::ANIM_REF_HZ;
            let hw0 = h * w0;
            let denom = 2.0 * damping * hw0 + hw0 * hw0;
            [if denom > 0.0 { 1.0 / denom } else { base[0] }, base[1]]
        };
        match self {
            Kind::Achieve(c) if c.anim_spring => spring(c.k, c.d),
            Kind::Orient(o) if o.anim_spring => spring(o.k, o.d),
            _ => base,
        }
    }

}

pub struct Conn {
    pub kind: Kind,
    /// conn nRows, conn mask, conn = popcount(mask & ((1<<n)−1)).
    pub n_rows: u8,
    pub mask: u8,
    pub n_ldl: u8,
    /// conn / compliance floors (v / p): 0 from the base constructor
    /// (`param_1[0xb] = 0`, the qword at ; JOINT §1.1 [J2]), so max(cfg, floor) = cfg's.
    pub floor: [f32; 2],
    /// conn bit 1: B is not in the solve (ReactionForce/TorqueEnabled false, I.0).
    pub no_reaction: bool,
    /// conn: the connector's max level (4; SingleAxisSpring: its arbiter's, §5).
    pub max_level: u8,
    /// Sort key of the batch (conn): allocation order.
    pub key: u64,
}

impl Conn {
    pub fn new(kind: Kind, key: u64) -> Self {
        let (n, mask) = kind.shape();
        let n_ldl = (mask & ((1u8 << n) - 1)).count_ones() as u8;
        Conn { kind, n_rows: n, mask, n_ldl, floor: [0.0; 2], no_reaction: false, max_level: 4, key }
    }

    /// conn / again after a mode change (Studio / Studio / Studio).
    pub fn refresh_mask(&mut self) {
        let (n, mask) = self.kind.shape();
        self.mask = mask;
        self.n_ldl = (mask & ((1u8 << n) - 1)).count_ones() as u8;
    }

    /// Whether row r goes to the LDL set (bit r of its mask).
    #[cfg(test)]
    pub fn is_ldl_row(&self, r: usize) -> bool {
        self.mask & (1 << r) != 0
    }

    /// D1.1 step 1 for this connector's rows (the batch's `begin` does the same).
    #[cfg(test)]
    pub fn prepare_rows(&self, rows: &mut [DualRow]) {
        for r in &mut rows[..self.n_rows as usize] {
            r.prepare();
        }
    }

    /// D1.1 step 3: the class's slot 10 on rows pre-set by step 1.
    pub fn build(&mut self, rows: &mut [DualRow], cx: &Ctx) {
        let n = self.n_rows as usize;
        build_kind(&mut self.kind, &mut rows[..n], cx);
    }
}

/// Slot 10 of the connector's class on its rows (JOINT D3).
pub fn build_kind(kind: &mut Kind, rows: &mut [DualRow], cx: &Ctx) {
    use dual_rows as d;
    match kind {
        Kind::BallInSocket { p_a, p_b, use_com_a } => d::ball_in_socket(rows, cx, *p_a, *p_b, *use_com_a),
        Kind::Align2Axes(c) => d::align2axes(rows, cx, c),
        Kind::Motor(c) => d::motor(rows, cx, c),
        Kind::Servo(c) => d::servo(rows, cx, c),
        Kind::Cone(c) => d::cone(rows, cx, c),
        Kind::Spring(c) => d::spring(rows, cx, c),
        Kind::Torsion(c) => d::torsion(rows, cx, c),
        Kind::Sphere(c) => d::inside_sphere(rows, cx, c),
        Kind::Rod(c) => d::fixed_distance(rows, cx, c),
        Kind::BallOnAxis(c) => d::ball_on_axis(rows, cx, c),
        Kind::Perp2Axes(c) => d::perp2axes(rows, cx, c),
        Kind::Twist(c) => d::twist(rows, cx, c),
        Kind::PosCones(c) => d::positional_cones(rows, cx, c),
        Kind::Achieve(c) => d::achieve_position(rows, cx, c),
        Kind::Orient(c) => d::orientation(rows, cx, c),
        Kind::BodyAngVel(c) => d::body_angular_velocity(rows, cx, c),
        Kind::Plane { p_a, p_b, normal_a } => d::plane(rows, cx, *p_a, *p_b, *normal_a),
        Kind::LinServo(c) => d::linear_servo(rows, cx, c),
        Kind::SingleLinVel(c) => d::single_axis_linear_velocity(rows, cx, c),
        Kind::DoubleLinVel(c) => d::multi_axis_linear_velocity(rows, cx, c.p_a, c.p_b, &c.axes, c.frame, &c.max_force, &c.target, c.bits & 1 != 0, false),
        Kind::TripleLinVel(c) => d::triple_axis_linear_velocity(rows, cx, c),
        Kind::Winch(c) => d::winch(rows, cx, c),
        Kind::BodyLinVel { max_force, target } => d::constraint_linear_velocity(rows, cx, *max_force, *target),
        Kind::LegacyGyro { target, hi, lo, use_current } => d::legacy_gyro(rows, cx, *target, *hi, *lo, *use_current),
        Kind::LinearSpring(c) => d::body_position(rows, cx, c),
        Kind::AlignAxisToChord(c) => d::align_axis_to_chord(rows, cx, c),
    }
}

// ---------------------------------------------------------------------------------
// The spring arbiter (JOINT §5): Studio with the live constants

/// c = 2π·TimestepArbiterOmegaThou/1000 (10000 → 62.83 rad/s), h = 1/240.
pub fn spring_level(k: f32, d: f32, m: f32) -> u8 {
    let c = 2.0 * 3.1415927f32 * 10.0;
    let h = 1.0f32 / 240.0;
    // 1. x = logf(d/(c·m)); y = logf(k/(c·m·c))
    let x = (d / (c * m)).ln();
    let y = (k / (c * m * c)).ln();
    // 2.
    let mut t = 2.919f32;
    if x > -3.195 && y > -0.4226 {
        t = (-3.97245 - 0.155662 * y - 0.114607 * x).exp();
    }
    // 3.
    let dtmax = t / c;
    let l = if dtmax < 4.0 * h {
        if dtmax >= 2.0 * h { 2 } else { 1 }
    } else {
        4
    };
    // 4. conn = min(L, 2)
    l.min(2)
}

// ---------------------------------------------------------------------------------
// RocketPropulsion

/// RocketPropulsion binary constants .
pub const ROCKET_MAX_SPEED_CAP: f32 = 10000.0;
pub const ROCKET_TURN_SCALE: f32 = 1.0 / 19.0;

/// Evaluates `RocketPropulsion` force + turn torque .
/// Returns `None` if already within `target_radius` (reached target), else `Some((F, out_torque))`
/// to add into the root body's `/` accumulator.
#[allow(clippy::too_many_arguments)]
pub fn eval_rocket(
    part_pos: Vec3,
    r_part: Mat3,
    v: Vec3,
    w_part: Vec3,
    diag_i: Vec3,
    f_acc: Vec3,
    tau_acc: Vec3,
    goal: Vec3,
    target_radius: f32,
    cartoon_factor: f32,
    max_speed: f32,
    max_thrust: f32,
    max_torque: Vec3,
    turn_p: f32,
    turn_d: f32,
) -> Option<(Vec3, Vec3)> {
    let d = goal - part_pos;
    let dist = d.length();
    if dist <= target_radius {
        return None;
    }
    let d_hat = if dist > 1e-6 { d / dist } else { Vec3::ZERO };
    // 2. Cancel gravity + prior accumulated forces on the root body.
    let f0 = -f_acc;
    // 3. Thrust sphere solve: |F0 + k·d_hat| = MaxThrust.
    let s = f0.dot(d_hat);
    let mt = max_thrust.abs();
    let disc = mt * mt - f0.length_squared() + s * s;
    let k = if disc > 0.0 { disc.sqrt() - s } else { 0.0 };
    let mut f = f0 + d_hat * k;
    // 4. Quadratic drag.
    let v_cap = max_speed.clamp(1.0, ROCKET_MAX_SPEED_CAP);
    f -= v * (v.length() * mt / (v_cap * v_cap));
    // 5. Per-axis clamp ±MaxThrust.
    f = Vec3::new(f.x.clamp(-mt, mt), f.y.clamp(-mt, mt), f.z.clamp(-mt, mt));
    // 6. Aim direction blend.
    let f_len2 = f.length_squared();
    let f_hat = if f_len2 <= 1e-6 { Vec3::ZERO } else { f / f_len2.sqrt() };
    let aim = (d_hat * cartoon_factor + f_hat * (1.0 - cartoon_factor)).normalize_or_zero();
    // 7. Turn torque (Studio, -Z nose).
    let rt = r_part.transpose();
    let a_loc = rt * aim;
    let tau_acc_loc = rt * tau_acc;
    let w_loc = rt * w_part;
    let kp = turn_p * ROCKET_TURN_SCALE;
    let kd = turn_d * ROCKET_TURN_SCALE;
    let mut tx = diag_i.x * kp * a_loc.y;
    let mut ty = -diag_i.y * kp * a_loc.x;
    if (tx - tau_acc_loc.x).abs() >= max_torque.x * diag_i.x {
        tx += tau_acc_loc.x;
    }
    if (ty - tau_acc_loc.y).abs() >= max_torque.y * diag_i.y {
        ty += tau_acc_loc.y;
    }
    tx -= kd * diag_i.x * w_loc.x;
    ty -= kd * diag_i.y * w_loc.y;
    let out_torque = r_part * Vec3::new(tx, ty, tau_acc_loc.z) - tau_acc;
    Some((f, out_torque))
}


#[cfg(test)]
mod tests;
