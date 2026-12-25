//! One row of the solve (`DualRow`): a scalar constraint between two bodies, with a
//! velocity and a position lane; and the rows of a contact point.

use glam::Vec3;

use super::dual::{BodyRec, LevelCfg};

/// The scratch row record of the legacy path (0xb0 bytes, DUAL §2.3 / DUALROWS §1.2),
/// what connector dispatch fills; `dual::DualBatch::begin` pre-fills it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DualRow {
    /// kept impulse × dt (v, p), the warm start (DUAL §5.2).
    pub lambda: [f64; 2],
    /// rhs (v, p): velocity bias b and position-pass target e.
    pub rhs: [f32; 2],
    /// lo (v, p), hi (v, p). Contacts: row 0's lo = the block's
    /// compliance (c_v, c_p); rows 1, 2: friction coefficients.
    pub lo: [f32; 2],
    pub hi: [f32; 2],
    /// SOR factor ω (v, p) from the kept record.
    pub omega: [f32; 2],
    /// velocity-lane Jacobian: A.lin, A.ang, B.lin, B.ang.
    pub jv: [Vec3; 4],
    /// position-lane Jacobian, same layout.
    pub jp: [Vec3; 4],
}

/// Studio: the sticking basis of a contact normal (DUALROWS §2 step 9).
#[inline]
pub fn tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let t = if n.x.abs() < n.y.abs() || n.x.abs() < n.z.abs() { Vec3::new(0.0, n.z, -n.y) } else { Vec3::new(-n.y, n.x, 0.0) };
    let t1 = t * (1.0 / t.length());
    (t1, n.cross(t1))
}

/// u(r, v, ω) = v + ω × r: a body's velocity at a point.
#[inline]
fn pt(v: Vec3, w: Vec3, r: Vec3) -> Vec3 {
    v + w.cross(r)
}

#[inline]
fn set_j(row: &mut DualRow, d: Vec3, ra: Vec3, rb: Vec3) {
    // J_A = (−d, −(r_a × d)), J_B = (d, r_b × d); both copies equal (DUALROWS §1.2).
    let j = [-d, -(ra.cross(d)), d, rb.cross(d)];
    row.jv = j;
    row.jp = j;
}

/// Slot 10 of a contact connector, Studio (DUALROWS §2), into the three
/// scratch rows `rows` (row 0 normal, rows 1, 2 friction). `p` = the point on A,
/// `n` from A into B, `sep` < 0 penetrating, μ / e the connector's.
#[allow(clippy::too_many_arguments)]
pub fn contact_rows_dual(rows: &mut [DualRow], p: Vec3, n: Vec3, sep: f32, mu: f32, e: f32, ra: &BodyRec, rb: &BodyRec, cfg: &LevelCfg) {
    // Step 1: |n|² ≤ 0.8 = inactive connector: placeholders, every b/e/lo/hi 0. Only
    // active connectors reach here (contact.rs).
    // Step 2: conn == 0 for FeaturePoly / Bullet → P = p + n·sep·0.5.
    let pp = p + n * (sep * 0.5);
    // Step 3: lever arms from the centres of mass (rec [0xf..0x11]).
    let r_a = pp - ra.x;
    let r_b = pp - rb.x;
    // Step 4: row 0.
    set_j(&mut rows[0], n, r_a, r_b);
    // Step 5: relative velocity of A over B, now (ṽ) and at the step start.
    let u_cur = pt(ra.vf, ra.wf, r_a) - pt(rb.vf, rb.wf, r_b);
    let vn = n.dot(u_cur);
    let u0 = pt(ra.v0, ra.w0, r_a) - pt(rb.v0, rb.w0, r_b);
    let vn0 = n.dot(u0);
    // Step 6: restitution on every closing contact ≥ cfg (1 stud/s).
    let rest = if cfg.rest_threshold <= vn0 { vn0 } else { 0.0 };
    rows[0].rhs[0] = rest * e + vn;
    rows[0].lo[0] = cfg.c_v;
    // Step 7.
    let t_cur = u_cur - n * vn;
    let t0 = u0 - n * vn0;
    let s2 = t0.dot(t0);
    let slop;
    if s2 >= cfg.slip_switch * cfg.slip_switch {
        // Step 8, sliding: one row along the step-start slip, row 2 dead.
        let d = t0 * (1.0 / s2.sqrt());
        let w = d.cross(n);
        set_j(&mut rows[1], d, r_a, r_b);
        rows[1].rhs = [d.dot(t_cur), 0.0];
        rows[1].lo = [0.0, 0.0];
        rows[1].hi = [mu * cfg.mu_kinetic, 0.0];
        set_j(&mut rows[2], w, r_a, r_b);
        rows[2].rhs = [0.0, 0.0];
        rows[2].lo = [0.0, 0.0];
        rows[2].hi = [0.0, 0.0];
        let q = (s2.sqrt() - cfg.slip_switch).min(cfg.slip_top) / (cfg.slip_top - cfg.slip_switch);
        slop = (1.0 - q) * cfg.slop_max + q * cfg.slop_min;
    } else {
        // Step 9, sticking: two rows on the fixed basis, box ±μ·cfg.
        let (t1, t2) = tangent_basis(n);
        let m = mu * cfg.mu_static;
        for (k, t) in [(1usize, t1), (2, t2)] {
            set_j(&mut rows[k], t, r_a, r_b);
            rows[k].rhs = [t.dot(t_cur), 0.0];
            rows[k].lo = [-m, -m];
            rows[k].hi = [m, m];
        }
        // Studio: x = (|cfg| + 0.1)·cfg; slop = clamp(min(x/|ω0_A|²,
        // x/|ω0_B|²), cfg, cfg) (|ω0| = 0 → +∞ → 0.05).
        let x = (cfg.gravity.abs() + 0.1) * cfg.slop_spin;
        let s = (x / ra.w0.length_squared()).min(x / rb.w0.length_squared());
        slop = s.max(cfg.slop_min).min(cfg.slop_max);
    }
    // Step 10: position-pass target and compliance; hi stays +∞.
    rows[0].rhs[1] = (slop + sep) * -cfg.depen;
    rows[0].lo[1] = cfg.c_p;
}
