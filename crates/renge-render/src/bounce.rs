//! Light that bounces: walls, floors and glowing parts light what is around
//! them. Two grids of cells follow the camera; each cell holds the light that
//! arrives there from six sides. A compute shader (bounce.wgsl) traces rays
//! through a simple copy of the level, a few thousand cells a frame, and
//! stops once the light has settled. Surfaces read the grid with one to three
//! texture samples (shaders/scene `bounced`).
//!
//! No light gets through walls: a solid cell holds none and counts for
//! nothing when the cells around a point are mixed, and a wall always fills at
//! least one cell.
//!
//! A world cell always sits at the same place in the buffers and the texture
//! (its coordinates modulo the grid's size), so a grid that moves on keeps
//! what it knows.

use egui_wgpu::wgpu;
use glam::{Mat3, Vec3};
use renge_core::mech;
use renge_core::terrain::{Voxels, WATER};
use std::sync::Arc;

use crate::render::{Globals, LightRaw, MeshKind};

pub const GRIDS: usize = 2;
const N: [usize; 3] = mech::BOUNCE_CELLS;
const CELLS: usize = N[0] * N[1] * N[2];
const BRICKS: usize = CELLS / 64;
/// The light texture's slices: six sides of each grid, each with a copy of the
/// slice across the wrap at both ends.
pub(crate) const SLICES: usize = GRIDS * 6 * (N[1] + 2);
/// A Neon surface gives this much of its (linear) color squared (shaders/scene NEON_GLOW).
pub const NEON: f32 = 13.286025;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

// ------------------------------------------------------------- the level's copy

/// A part as the copy takes it.
#[derive(Clone)]
pub struct Solid {
    pub pos: Vec3,
    pub rot: Mat3,
    pub half: Vec3,
    pub shape: Shape,
    /// The share of light it gives back, or with `glows` the light it gives.
    pub color: Vec3,
    pub glows: bool,
}

#[derive(Clone)]
pub enum Shape {
    Kind(MeshKind),
    /// A mesh's triangles at unit size.
    Mesh(Arc<Vec<[Vec3; 3]>>),
}

/// What a worker needs to copy the level into one grid.
pub struct Gathered {
    pub grid: usize,
    pub first: [i32; 3],
    pub solids: Arc<Vec<Solid>>,
    pub terrain: Option<Arc<Voxels>>,
    pub terrain_color: Vec<Vec3>,
    /// The copy before this one.
    pub was: Option<Arc<Level>>,
}

/// The level's copy in one grid.
pub struct Level {
    pub grid: usize,
    /// World cell of the grid's first corner.
    pub first: [i32; 3],
    /// A bit per cell, 64 to a brick of 4x4x4.
    pub bricks: Vec<[u32; 2]>,
    /// Per solid cell: root of its colour (3 bytes), 255 above it: it glows.
    pub colors: Vec<u32>,
    /// The cells worth tracing, those never traced before first, else in no order.
    pub list: Vec<u32>,
    pub fresh: usize,
    /// The stretches of `colors` that differ from `was`.
    pub recolored: Vec<std::ops::Range<usize>>,
    /// The corner of the grid whose light is still good (that of `was`).
    pub was_first: Option<[i32; 3]>,
    /// What it was copied from.
    pub solids: Arc<Vec<Solid>>,
}

impl Solid {
    /// Whether it stands between two points; not if the first is inside it.
    fn between(&self, a: Vec3, b: Vec3) -> bool {
        let turn = self.rot.transpose();
        let half = self.half.max(Vec3::splat(1e-3));
        let (o, d) = (turn * (a - self.pos) / half, turn * (b - a) / half);
        if o.abs().max_element() < 1.0 && !matches!(self.shape, Shape::Mesh(_)) {
            return false;
        }
        let d = Vec3::from_array(d.to_array().map(|v| if v.abs() < 1e-6 { 1e-6 } else { v }));
        let (s, t) = ((-Vec3::ONE - o) / d, (Vec3::ONE - o) / d);
        if s.min(t).max_element().max(0.0) > s.max(t).min_element().min(1.0) {
            return false;
        }
        match &self.shape {
            Shape::Mesh(tris) => renge_core::assets::ray_triangles_normal(o * 0.5, d * 0.5, tris).is_some_and(|(t, _)| t <= 1.0),
            Shape::Kind(_) => true,
        }
    }
}

fn wrap(c: [i32; 3]) -> [usize; 3] {
    std::array::from_fn(|a| c[a].rem_euclid(N[a] as i32) as usize)
}

fn index(w: [usize; 3]) -> usize {
    (w[1] * N[2] + w[2]) * N[0] + w[0]
}

fn brick_bit(w: [usize; 3]) -> (usize, usize, u32) {
    let brick = ((w[1] >> 2) * (N[2] >> 2) + (w[2] >> 2)) * (N[0] >> 2) + (w[0] >> 2);
    let bit = ((w[1] & 3) * 4 + (w[2] & 3)) * 4 + (w[0] & 3);
    (brick, bit >> 5, 1 << (bit & 31))
}

impl Level {
    /// Whether world cell `c` is in the grid.
    fn holds(first: [i32; 3], c: [i32; 3]) -> bool {
        (0..3).all(|a| c[a] >= first[a] && c[a] < first[a] + N[a] as i32)
    }

    pub fn solid(&self, c: [i32; 3]) -> bool {
        let (brick, word, bit) = brick_bit(wrap(c));
        Self::holds(self.first, c) && self.bricks[brick][word] & bit != 0
    }

    /// Where a lamp at `p` is seen from: a lamp in a cell its fitting or the
    /// ceiling fills would light nothing, so from the nearest open cell.
    fn open_near(&self, p: Vec3) -> Vec3 {
        let size = mech::BOUNCE_CELL[self.grid];
        let q = p / size;
        let c = q.floor().as_ivec3().to_array();
        if !self.solid(c) {
            return p;
        }
        let mut best = (f32::INFINITY, p);
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let o = [c[0] + x, c[1] + y, c[2] + z];
                    let mid = Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32) + Vec3::splat(0.5);
                    let d = (mid - q).length_squared();
                    if d < best.0 && !self.solid(o) {
                        best = (d, mid * size);
                    }
                }
            }
        }
        best.1
    }
}

/// Where a grid starts for a camera at `cam`, given where it was: it moves in
/// steps, and only once the camera is well past one.
pub fn first_for(prev: Option<[i32; 3]>, grid: usize, cam: Vec3) -> [i32; 3] {
    let c = cam / mech::BOUNCE_CELL[grid];
    let snap = mech::BOUNCE_SNAP;
    std::array::from_fn(|a| {
        let want = c[a] - N[a] as f32 * 0.5;
        match prev {
            Some(p) if (want - p[a] as f32).abs() <= snap as f32 * 0.75 => p[a],
            _ => (want / snap as f32).round() as i32 * snap,
        }
    })
}

/// The grid's box in studs.
pub fn bounds(grid: usize, first: [i32; 3]) -> (Vec3, Vec3) {
    let size = mech::BOUNCE_CELL[grid];
    let lo = Vec3::new(first[0] as f32, first[1] as f32, first[2] as f32) * size;
    (lo, lo + Vec3::new(N[0] as f32, N[1] as f32, N[2] as f32) * size)
}

struct Fill {
    first: [i32; 3],
    bricks: Vec<[u32; 2]>,
    colors: Vec<u32>,
}

impl Fill {
    fn put(&mut self, c: [i32; 3], color: u32) {
        let w = wrap(c);
        let (brick, word, bit) = brick_bit(w);
        self.bricks[brick][word] |= bit;
        self.colors[index(w)] = color;
    }

    /// The cells between two points, cut to the grid (None: none).
    fn cells(&self, lo: Vec3, hi: Vec3, size: f32) -> Option<([i32; 3], [i32; 3])> {
        let (a, b) = (lo / size, hi / size);
        let from: [i32; 3] = std::array::from_fn(|i| (a[i].floor() as i32).max(self.first[i]));
        let to: [i32; 3] = std::array::from_fn(|i| (b[i].floor() as i32).min(self.first[i] + N[i] as i32 - 1));
        (0..3).all(|i| from[i] <= to[i]).then_some((from, to))
    }

    fn solid(&mut self, s: &Solid, size: f32) {
        let axes = [s.rot.x_axis, s.rot.y_axis, s.rot.z_axis];
        // Half a cell's extent along each of the part's axes, and how much of
        // it the part can fill at most: legs and cables fill too little to matter.
        let reach = axes.map(|a| (a.x.abs() + a.y.abs() + a.z.abs()) * size * 0.5);
        let most: [f32; 3] = std::array::from_fn(|i| (s.half[i] / reach[i]).min(1.0));
        if most.iter().filter(|m| **m >= 0.5).count() < 2 {
            return;
        }
        let ext = axes[0].abs() * s.half.x + axes[1].abs() * s.half.y + axes[2].abs() * s.half.z;
        let Some((from, to)) = self.cells(s.pos - ext, s.pos + ext, size) else { return };
        let root = s.color.max(Vec3::ZERO).min(Vec3::ONE).powf(0.5) * 255.0;
        let color = root.x.round() as u32 | (root.y.round() as u32) << 8 | (root.z.round() as u32) << 16
            | if s.glows { 255 << 24 } else { 0 };
        if let Shape::Mesh(tris) = &s.shape {
            // (a mesh is a shell: its rooms stay open)
            let step = (tris.len() / 4096).max(1);
            for t in tris.iter().step_by(step) {
                let [a, b, c] = t.map(|p| s.pos + s.rot * (p * s.half * 2.0));
                let Some((from, to)) = self.cells(a.min(b).min(c), a.max(b).max(c), size) else { continue };
                let (e0, e1, e2) = (b - a, c - b, a - c);
                let n = e0.cross(c - a);
                if n.length_squared() <= 1e-10 {
                    continue;
                }
                each(from, to, |cell| {
                    let mid = (cell_vec(cell) + Vec3::splat(0.5)) * size;
                    // (half the cell: a face along a cell's edge fills one side of it)
                    if crate::lightocc::tri_overlaps_aabb(a - mid, b - mid, c - mid, e0, e1, e2, n, Vec3::splat(size * 0.4)) {
                        self.put(cell, color);
                    }
                });
            }
            return;
        }
        let kind = match s.shape {
            Shape::Kind(k) => k,
            Shape::Mesh(_) => MeshKind::Block,
        };
        each(from, to, |cell| {
            let rel = (cell_vec(cell) + Vec3::splat(0.5)) * size - s.pos;
            let at = Vec3::from_array(axes.map(|a| a.dot(rel)));
            // At least half of what the part can fill of a cell, along every axis:
            // a wall between two cells fills one of them, or both if it is even.
            let filled = (0..3).all(|i| {
                let over = (at[i] + reach[i]).min(s.half[i]) - (at[i] - reach[i]).max(-s.half[i]);
                over / (2.0 * reach[i]) >= 0.5 * most[i] - 1e-3
            });
            let u = at / s.half.max(Vec3::splat(1e-3));
            let inside = match kind {
                MeshKind::Block => true,
                MeshKind::Ball => u.length_squared() <= 1.0,
                MeshKind::Cylinder => u.y * u.y + u.z * u.z <= 1.0,
                // (the slope rises towards +Z)
                MeshKind::Wedge => u.y <= u.z,
                MeshKind::CornerWedge => u.y <= u.z && u.y <= -u.x,
            };
            if filled && inside {
                self.put(cell, color);
            }
        });
    }

    fn terrain(&mut self, t: &Voxels, colors: &[Vec3], size: f32) {
        let per = (4.0 / size).round() as i32;
        let lo: [i32; 3] = std::array::from_fn(|a| self.first[a].div_euclid(per));
        let hi: [i32; 3] = std::array::from_fn(|a| (self.first[a] + N[a] as i32).div_euclid(per));
        let Some((ylo, yhi)) = t.y_range() else { return };
        let chunk = |v: i32| v.div_euclid(32);
        for cy in chunk(lo[1].max(ylo))..=chunk((hi[1] - 1).min(yhi)) {
            for cz in chunk(lo[2])..=chunk(hi[2] - 1) {
                for cx in chunk(lo[0])..=chunk(hi[0] - 1) {
                    let ck = [cx, cy, cz];
                    if !t.chunk_has_solid(ck) {
                        continue;
                    }
                    let from = |a: usize, c: i32| (c * 32).max(lo[a])..(c * 32 + 32).min(hi[a]);
                    for y in from(1, cy) {
                        let Some((mat, occ)) = t.chunk_layer_bytes(ck, (y & 31) as usize) else { continue };
                        for z in from(2, cz) {
                            for x in from(0, cx) {
                                let i = (z & 31) as usize * 32 + (x & 31) as usize;
                                if mat[i] == 0 || mat[i] == WATER || occ[i] < 128 {
                                    continue;
                                }
                                let c = colors.get(mat[i] as usize).copied().unwrap_or(Vec3::splat(0.2));
                                let root = c.powf(0.5) * 255.0;
                                let color = root.x as u32 | (root.y as u32) << 8 | (root.z as u32) << 16;
                                each([0; 3], [per - 1; 3], |o| {
                                    self.put([x * per + o[0], y * per + o[1], z * per + o[2]], color)
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

fn cell_vec(c: [i32; 3]) -> Vec3 {
    Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32)
}

fn each(from: [i32; 3], to: [i32; 3], mut f: impl FnMut([i32; 3])) {
    for y in from[1]..=to[1] {
        for z in from[2]..=to[2] {
            for x in from[0]..=to[0] {
                f([x, y, z]);
            }
        }
    }
}

/// Copies the level into a grid; None when nothing in it changed.
pub fn build(g: &Gathered) -> Option<Level> {
    let size = mech::BOUNCE_CELL[g.grid];
    let mut f = Fill { first: g.first, bricks: vec![[0; 2]; BRICKS], colors: vec![0; CELLS] };
    if let Some(t) = &g.terrain {
        f.terrain(t, &g.terrain_color, size);
    }
    for s in g.solids.iter() {
        f.solid(s, size);
    }
    let was = g.was.as_deref();
    if was.is_some_and(|w| w.first == g.first && w.bricks == f.bricks && w.colors == f.colors) {
        return None;
    }
    // The open cells with something solid beside them (corners count), and
    // some in open air. The rows of 32 cells' bits make the search quick.
    // (a cell that is solid now loses its light when it is next traced)
    let filled = was.filter(|w| w.first == g.first).map_or_else(Vec::new, |w| newly_solid(w, &f.bricks, g));
    let step = N[0] * 32;
    let recolored = (0..CELLS).step_by(step).map(|i| i..i + step)
        .filter(|r| was.is_none_or(|w| w.colors[r.clone()] != f.colors[r.clone()])).collect();
    let level = Level { grid: g.grid, first: g.first, bricks: f.bricks, colors: f.colors, recolored, list: Vec::new(), fresh: 0, was_first: was.map(|w| w.first), solids: g.solids.clone() };
    let row = |y: i32, z: i32| -> [bool; 130] {
        let mut out = [false; 130];
        for x in 0..N[0] as i32 {
            out[x as usize + 1] = level.solid([g.first[0] + x, g.first[1] + y, g.first[2] + z]);
        }
        out
    };
    let (mut fresh, mut known) = (Vec::new(), Vec::new());
    let mut rows: Vec<[bool; 130]> = Vec::with_capacity((N[1] + 2) * (N[2] + 2));
    for y in -1..=N[1] as i32 {
        for z in -1..=N[2] as i32 {
            rows.push(if y < 0 || z < 0 || y >= N[1] as i32 || z >= N[2] as i32 { [false; 130] } else { row(y, z) });
        }
    }
    let wide = N[2] + 2;
    for y in 0..N[1] {
        for z in 0..N[2] {
            let mut near = [false; 130];
            for dy in 0..3 {
                for dz in 0..3 {
                    for (n, r) in near.iter_mut().zip(&rows[(y + dy) * wide + z + dz]) {
                        *n |= r;
                    }
                }
            }
            let own = &rows[(y + 1) * wide + z + 1];
            for x in 0..N[0] {
                if own[x + 1] {
                    continue;
                }
                let c = [g.first[0] + x as i32, g.first[1] + y as i32, g.first[2] + z as i32];
                let l = mech::BOUNCE_LATTICE;
                if near[x] || near[x + 1] || near[x + 2] || c.iter().all(|v| v.rem_euclid(l) == l / 2) {
                    let w = wrap(c);
                    let item = w[0] as u32 | (w[1] as u32) << 8 | (w[2] as u32) << 16 | (g.grid as u32) << 24;
                    let new = was.is_none_or(|w| !Level::holds(w.first, c) || w.solid(c));
                    if new { fresh.push(item) } else { known.push(item) }
                }
            }
        }
    }
    // (in no order, so that a change shows everywhere at once and not as a sweep)
    let mix = |v: &u32| v.wrapping_mul(0x9E37_79B1).rotate_left(15).wrapping_mul(0x85EB_CA77);
    fresh.sort_unstable_by_key(mix);
    known.sort_unstable_by_key(mix);
    fresh.extend(filled);
    let count = fresh.len();
    fresh.extend(known);
    Some(Level { list: fresh, fresh: count, ..level })
}

/// Cells solid in `bricks` that weren't in `was`, which lies in the same place.
fn newly_solid(was: &Level, bricks: &[[u32; 2]], g: &Gathered) -> Vec<u32> {
    let mut out = Vec::new();
    for (i, (a, b)) in was.bricks.iter().zip(bricks).enumerate() {
        let corner = [i % (N[0] / 4), i / (N[0] * N[2] / 16), i / (N[0] / 4) % (N[2] / 4)].map(|v| v as u32 * 4);
        for word in 0..2 {
            let mut new = b[word] & !a[word];
            while new != 0 {
                let bit = new.trailing_zeros() + word as u32 * 32;
                new &= new - 1;
                let c = [corner[0] + (bit & 3), corner[1] + (bit >> 4), corner[2] + (bit >> 2 & 3)];
                out.push(c[0] | c[1] << 8 | c[2] << 16 | (g.grid as u32) << 24);
            }
        }
    }
    out
}

// ------------------------------------------------------------- what gives light

/// A lamp, or a piece of a glowing part, as the shader takes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Source {
    /// Position, reach.
    pos: [f32; 4],
    /// Colour, kind (0 point, 1 spot, 2 surface lamp, 3 glowing part).
    color: [f32; 4],
    /// A lamp's direction and cone; a glowing part's size seen along X, Y, Z.
    dir: [f32; 4],
    /// Where each grid sees it from; w 1: walls stop it.
    from: [[f32; 4]; GRIDS],
    /// A surface lamp's face.
    u: [f32; 4],
    v: [f32; 4],
}

/// What the lamps were lately. Cells are traced one after another, so a lamp
/// that flickers or turns would show each of them another moment, as tiles:
/// such a lamp bounces what it was on average over the last second. One that
/// changes once does so at once.
#[derive(Default)]
pub struct Lately {
    lamps: std::collections::HashMap<rbx_dom_weak::types::Ref, Past>,
    step: u64,
}

struct Past {
    /// (all the same while the lamp rests)
    was: [LightRaw; mech::BOUNCE_PAST],
    now: LightRaw,
    /// The step of the last change.
    changed: Option<u64>,
}

fn same(a: &LightRaw, b: &LightRaw) -> bool {
    // (not extra[3]: which shadow map it got this frame)
    let of = |l: &LightRaw| [l.pos_range, l.color, l.dir, l.surface_u, l.surface_v].concat();
    of(a).iter().zip(of(b)).all(|(x, y)| (x - y).abs() <= 1e-3 * x.abs().max(1.0))
}

fn dark(mut l: LightRaw) -> LightRaw {
    l.color[..3].fill(0.0);
    l
}

impl Lately {
    /// The lamps to bounce at `time` (seconds), given those that are on.
    pub fn lamps(&mut self, time: f64, on: &[(rbx_dom_weak::types::Ref, LightRaw)]) -> Vec<LightRaw> {
        let past = mech::BOUNCE_PAST as u64;
        let step = (time / f64::from(mech::BOUNCE_PAST_STEP)) as u64;
        let next = step != self.step;
        self.step = step;
        let on: std::collections::HashMap<_, _> = on.iter().copied().collect();
        for (r, l) in &on {
            self.lamps.entry(*r).or_insert(Past { was: [*l; mech::BOUNCE_PAST], now: *l, changed: None });
        }
        let mut out = Vec::new();
        self.lamps.retain(|r, p| {
            let now = on.get(r).copied().unwrap_or_else(|| dark(p.now));
            let resting = p.changed.is_none_or(|c| step.saturating_sub(c) > past);
            if !same(&now, &p.now) {
                if resting {
                    p.was = [now; mech::BOUNCE_PAST];
                }
                p.changed = Some(step);
            }
            p.now = now;
            if next {
                p.was[(step % past) as usize] = now;
            }
            // Moments that differ in brightness alone are one lamp.
            let mut lamps: Vec<LightRaw> = Vec::new();
            for w in p.was {
                let place = |l: &LightRaw| dark(*l);
                match lamps.iter_mut().find(|l| same(&place(l), &place(&w))) {
                    Some(l) => (0..3).for_each(|c| l.color[c] += w.color[c]),
                    None => lamps.push(w),
                }
            }
            for mut l in lamps {
                l.color[..3].iter_mut().for_each(|c| *c /= past as f32);
                if l.color[..3].iter().any(|c| *c > 0.0) {
                    out.push(l);
                }
            }
            on.contains_key(r) || !resting
        });
        out
    }
}

/// A glowing part.
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub pos: Vec3,
    pub rot: Mat3,
    pub half: Vec3,
    /// The light its surface gives.
    pub color: Vec3,
}

/// Pieces no longer than BOUNCE_GLOW_PIECE, each lit from its middle.
fn pieces(g: &Glow) -> Vec<Source> {
    let n = (g.half * 2.0 / mech::BOUNCE_GLOW_PIECE).ceil().max(Vec3::ONE).min(Vec3::splat(16.0));
    let half = g.half / n;
    let axes = [g.rot.x_axis, g.rot.y_axis, g.rot.z_axis];
    let face = [half.y * half.z, half.x * half.z, half.x * half.y].map(|a| a * 4.0);
    let seen: Vec3 = (0..3).map(|i| axes[i].abs() * face[i]).sum();
    let bright = g.color.max_element();
    let reach = (bright * seen.max_element() / (std::f32::consts::PI * mech::BOUNCE_GLOW_LEAST)).sqrt().min(120.0);
    let mut out = Vec::new();
    each([0; 3], [n.x as i32 - 1, n.y as i32 - 1, n.z as i32 - 1], |c| {
        let at = (cell_vec(c) + Vec3::splat(0.5)) * 2.0 * half - g.half;
        let p = g.pos + g.rot * at;
        out.push(Source {
            pos: p.extend(reach).to_array(),
            color: g.color.extend(3.0).to_array(),
            dir: seen.extend(0.0).to_array(),
            from: [p.extend(1.0).to_array(); GRIDS],
            u: [0.0; 4],
            v: [0.0; 4],
        });
    });
    out
}

// ------------------------------------------------------------- the graphics chip's side

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    /// xyz each grid's first world cell, w studs per cell.
    grid: [[f32; 4]; GRIDS],
    was: [[f32; 4]; GRIDS],
    /// The light from a clear sky toward +X, -X, +Y, -Y, +Z, -Z.
    sky: [[f32; 4]; 6],
    sun_dir: [f32; 4],
    sun_light: [f32; 4],
    /// x cells traced this frame.
    range: [u32; 4],
    /// Lamps, glowing pieces, first block to fill, blocks to fill.
    count: [u32; 4],
    /// Where a lamp went off just now: the middle and radius, 0 for none.
    out: [f32; 4],
}

/// The sphere around what the lamps reached that are in `was` and gone from
/// `now`. (None if the light only moved elsewhere, as with a lamp being carried.)
fn went_out(was: &[Source], now: &[Source]) -> Option<[f32; 4]> {
    let power = |l: &[Source], at: Option<[f32; 4]>| {
        l.iter().filter(|s| at.is_none_or(|p| p == s.pos)).map(|s| s.color[..3].iter().sum::<f32>()).sum::<f32>()
    };
    let (mut lo, mut hi, mut gone) = (Vec3::MAX, Vec3::MIN, 0.0);
    for (i, s) in was.iter().enumerate() {
        // (a turning lamp is there several times)
        if was[..i].iter().any(|b| b.pos == s.pos) {
            continue;
        }
        let (before, after) = (power(was, Some(s.pos)), power(now, Some(s.pos)));
        if after < before * 0.5 {
            let p = Vec3::from_slice(&s.pos[..3]);
            (lo, hi, gone) = (lo.min(p - s.pos[3]), hi.max(p + s.pos[3]), gone + before - after);
        }
    }
    (gone > 0.0 && power(was, None) - power(now, None) > gone * 0.6)
        .then(|| ((lo + hi) * 0.5).extend((hi - lo).max_element() * 0.5).to_array())
}

/// What a frame asks of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Low,
    Medium,
    High,
}

impl Ask {
    pub fn new(setting: &str) -> Option<Ask> {
        match setting {
            "low" => Some(Ask::Low),
            "medium" => Some(Ask::Medium),
            "high" => Some(Ask::High),
            _ => None,
        }
    }

    fn cells(self) -> u32 {
        mech::BOUNCE_BUDGET[self as usize]
    }
}

pub struct Bounce {
    ask: Ask,
    view: wgpu::TextureView,
    params: wgpu::Buffer,
    bricks: wgpu::Buffer,
    colors: wgpu::Buffer,
    list: wgpu::Buffer,
    sources: wgpu::Buffer,
    trace_bg: wgpu::BindGroup,
    store_bg: wgpu::BindGroup,
    clear: wgpu::ComputePipeline,
    shade: wgpu::ComputePipeline,
    trace: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    store_fill: wgpu::ComputePipeline,
    store: wgpu::ComputePipeline,
    levels: [Option<Arc<Level>>; GRIDS],
    /// Grids whose copy is new and not yet cleared for.
    new: [Option<Option<[i32; 3]>>; GRIDS],
    at: [u32; GRIDS],
    turn: [u32; GRIDS],
    /// Cells that have no light yet: before all others.
    fresh: [std::ops::Range<u32>; GRIDS],
    /// Seconds left of tracing at the full pace.
    hurry: f32,
    /// Where lamps went off, and for how many seconds yet that counts.
    out: ([f32; 4], f32),
    /// The near grid's cells in view or close by: traced more often.
    seen: Vec<u32>,
    seen_at: usize,
    seen_turn: u32,
    traced: [u32; GRIDS],
    fill_at: u32,
    filled: u32,
    lit: Vec<Source>,
    lamps: usize,
    sky: Vec<i32>,
    working: bool,
    last: Option<renge_core::time::Instant>,
}

fn shader() -> String {
    format!(
        "const NX: i32 = {};\nconst NY: i32 = {};\nconst NZ: i32 = {};\nconst RAYS: u32 = {}u;\nconst LATTICE: i32 = {};\nconst ROUNDS: u32 = {}u;\nconst BELOW: f32 = {:?};\nconst RETURN: f32 = {:?};\nconst MOST: f32 = {:?};\nconst OUT: f32 = {:?};\nconst LIGHT_FADE_START: f32 = {:?};\nconst LAMP_NEAR_GAIN: f32 = {:?};\nconst LAMP_NEAR: f32 = {:?};\nconst LAMP_NEAR_SHARE: f32 = {:?};\nconst NEON: f32 = {:?};\n{}",
        N[0], N[1], N[2], mech::BOUNCE_RAYS, mech::BOUNCE_LATTICE, mech::BOUNCE_ROUNDS - 1, mech::BOUNCE_BELOW, mech::BOUNCE_RETURN, mech::BOUNCE_MOST, mech::BOUNCE_OUT[1], mech::LIGHT_INNER, mech::LAMP_NEAR_GAIN, mech::LAMP_NEAR, mech::LAMP_NEAR_SHARE, NEON, include_str!("bounce.wgsl")
    )
}

/// The texture surfaces read while there is no bounced light.
pub fn none(device: &wgpu::Device) -> wgpu::TextureView {
    texture(device, [1; 3], wgpu::TextureUsages::TEXTURE_BINDING).create_view(&Default::default())
}

fn texture(device: &wgpu::Device, size: [u32; 3], usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bounced light"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: FORMAT,
        usage,
        view_formats: &[],
    })
}

impl Bounce {
    pub fn new(device: &wgpu::Device, ask: Ask) -> Self {
        let module = crate::engine_shader::engine_shader(device, wgpu::ShaderModuleDescriptor {
            label: Some("bounced light"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let buffer = |label: &str, size: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let params = buffer("bounce params", std::mem::size_of::<Params>(), wgpu::BufferUsages::UNIFORM);
        let bricks = buffer("bounce bricks", GRIDS * BRICKS * 8, storage);
        let colors = buffer("bounce colours", GRIDS * CELLS * 4, storage);
        let faces = buffer("bounce faces", GRIDS * CELLS * 6 * 4, storage);
        let list = buffer("bounce list", mech::BOUNCE_BUDGET[2] as usize * 2 * 4, storage);
        let rounds = buffer("bounce rounds", GRIDS * CELLS * 4, storage);
        let sources = buffer("bounce sources", (mech::BOUNCE_LAMPS + mech::BOUNCE_GLOWS) * std::mem::size_of::<Source>(), storage);
        let most = (mech::BOUNCE_BUDGET[2] * 2).max(mech::BOUNCE_FILL * 64) as usize;
        let results = buffer("bounce results", most * 6 * 8, storage);
        let tex = texture(device, [N[0] as u32, N[2] as u32, SLICES as u32], wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING | if cfg!(test) { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() });
        let view = tex.create_view(&Default::default());
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let buf = |binding: u32, ty: wgpu::BufferBindingType| entry(binding, wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None });
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let sampled = entry(7, wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        });
        let stored = entry(8, wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: FORMAT,
            view_dimension: wgpu::TextureViewDimension::D3,
        });
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let trace_layout = layout("bounce trace", &[
            buf(0, wgpu::BufferBindingType::Uniform), buf(1, read), buf(2, read), buf(3, write), buf(4, read), buf(5, write), buf(6, read), sampled, buf(9, write),
        ]);
        let store_layout = layout("bounce store", &[buf(0, wgpu::BufferBindingType::Uniform), buf(1, read), buf(3, write), buf(4, read), buf(5, write), stored]);
        let bind = |label: &str, layout: &wgpu::BindGroupLayout, all: &[u32]| {
            let of = |b: u32| match b {
                0 => params.as_entire_binding(),
                1 => bricks.as_entire_binding(),
                2 => colors.as_entire_binding(),
                3 => faces.as_entire_binding(),
                4 => list.as_entire_binding(),
                5 => results.as_entire_binding(),
                6 => sources.as_entire_binding(),
                9 => rounds.as_entire_binding(),
                _ => wgpu::BindingResource::TextureView(&view),
            };
            let entries: Vec<_> = all.iter().map(|&b| wgpu::BindGroupEntry { binding: b, resource: of(b) }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let trace_bg = bind("bounce trace", &trace_layout, &[0, 1, 2, 3, 4, 5, 6, 7, 9]);
        let store_bg = bind("bounce store", &store_layout, &[0, 1, 3, 4, 5, 8]);
        let pipe = |layout: &wgpu::BindGroupLayout, name: &str| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("bounce"), bind_group_layouts: &[Some(layout)], immediate_size: 0 });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: crate::pipeline_cache::current(),
            })
        };
        Bounce {
            ask,
            clear: pipe(&store_layout, "clear"),
            shade: pipe(&trace_layout, "shade"),
            trace: pipe(&trace_layout, "trace_cells"),
            fill: pipe(&trace_layout, "fill"),
            store_fill: pipe(&store_layout, "store_fill"),
            store: pipe(&store_layout, "store"),
            view, params, bricks, colors, list, sources, trace_bg, store_bg,
            levels: [None, None],
            new: [None, None],
            at: [0; GRIDS],
            turn: [0; GRIDS],
            fresh: [0..0, 0..0],
            hurry: 0.0,
            out: ([0.0; 4], 0.0),
            seen: Vec::new(),
            seen_at: 0,
            seen_turn: 0,
            traced: [0; GRIDS],
            fill_at: 0,
            filled: 0,
            lit: Vec::new(),
            lamps: 0,
            sky: Vec::new(),
            working: false,
            last: None,
        }
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub fn ask(&mut self, ask: Ask) {
        self.ask = ask;
    }

    pub fn level(&self, grid: usize) -> Option<&Arc<Level>> {
        self.levels[grid].as_ref()
    }

    /// Takes a new copy of the level.
    pub fn set_level(&mut self, queue: &wgpu::Queue, level: Arc<Level>) {
        let g = level.grid;
        let (level_len, fresh) = (level.list.len().max(1) as u32, level.fresh as u32);
        queue.write_buffer(&self.bricks, (g * BRICKS * 8) as u64, bytemuck::cast_slice(&level.bricks));
        for r in &level.recolored {
            queue.write_buffer(&self.colors, ((g * CELLS + r.start) * 4) as u64, bytemuck::cast_slice(&level.colors[r.clone()]));
        }
        // (where it didn't move there is nothing to clear)
        let was = level.was_first.filter(|_| self.levels[g].is_some());
        if was != Some(level.first) {
            self.new[g] = Some(was);
        }
        self.levels[g] = Some(level);
        // (what was next stays next: a level that keeps changing would
        // otherwise only ever trace the first cells)
        self.at[g] = self.at[g].min(level_len - 1);
        self.fresh[g] = 0..fresh;
        self.changed();
        self.hurry = mech::BOUNCE_HURRY_S;
    }

    /// Something that gives or stops light is different.
    fn changed(&mut self) {
        self.traced = [0; GRIDS];
        self.filled = 0;
    }

    /// Where each grid sees something at `p` from. (A ray that leaves the
    /// near grid goes on in the far one.)
    fn seen_from(&self, p: Vec3, walls: f32) -> [[f32; 4]; GRIDS] {
        let of = |g: usize| self.levels[g].as_ref().map_or(p, |l| l.open_near(p));
        let c = (p / mech::BOUNCE_CELL[0]).floor().as_ivec3().to_array();
        let near = self.levels[0].as_ref().is_some_and(|l| Level::holds(l.first, c));
        [of(if near { 0 } else { 1 }), of(1)].map(|v| v.extend(walls).to_array())
    }

    /// Whether the light is still settling (the picture changes though
    /// nothing in the scene does).
    pub fn busy(&self) -> bool {
        self.new.iter().any(|n| n.is_some()) || self.working
    }

    /// The lamps and glowing parts there are.
    pub fn set_sources(&mut self, queue: &wgpu::Queue, cam: Vec3, lamps: &[LightRaw], glows: &[Glow]) {
        if self.levels.iter().all(|l| l.is_none()) {
            return;
        }
        let far = |s: &Source| (Vec3::from_slice(&s.pos[..3]) - cam).length() - s.pos[3];
        let mut all: Vec<Source> = lamps.iter().map(|l| {
            let p = Vec3::from_slice(&l.pos_range[..3]);
            // (a surface lamp shines from in front of its face)
            let out = if l.color[3] > 1.5 { Vec3::from_slice(&l.dir[..3]) * 0.1 } else { Vec3::ZERO };
            Source {
                pos: l.pos_range,
                color: l.color,
                dir: l.dir,
                from: self.seen_from(p + out, l.extra[2]),
                u: l.surface_u,
                v: l.surface_v,
            }
        }).collect();
        all.sort_by(|a, b| far(a).total_cmp(&far(b)));
        all.truncate(mech::BOUNCE_LAMPS);
        let count = all.len();
        let mut glowing: Vec<Source> = glows.iter().flat_map(pieces).collect();
        glowing.sort_by(|a, b| far(a).total_cmp(&far(b)));
        glowing.truncate(mech::BOUNCE_GLOWS);
        for g in &mut glowing {
            g.from = self.seen_from(Vec3::from_slice(&g.pos[..3]), 1.0);
        }
        all.extend(glowing);
        // (which are nearest first changes as the camera moves: the light doesn't)
        for part in [0..count, count..all.len()] {
            all[part].sort_by_key(|s| s.pos.map(f32::to_bits));
        }
        if all != self.lit || count != self.lamps {
            // (one that turns or flickers changes in small steps, see `Lately`)
            let sum = |l: &[Source]| l.iter().map(|s| Vec3::from_slice(&s.color[..3]).element_sum()).sum::<f32>();
            let least = all.iter().chain(&self.lit).map(|s| Vec3::from_slice(&s.color[..3]).element_sum()).fold(0.0, f32::max) * 0.2;
            if (sum(&all) - sum(&self.lit)).abs() > least {
                self.hurry = mech::BOUNCE_HURRY_S;
            }
            if let Some(out) = went_out(&self.lit, &all) {
                self.out = (out, mech::BOUNCE_OUT[0]);
            }
            if !all.is_empty() {
                queue.write_buffer(&self.sources, 0, bytemuck::cast_slice(&all));
            }
            self.lit = all;
            self.lamps = count;
            self.changed();
        }
    }

    /// What the surfaces' shader needs: each grid's first cell and studs per cell.
    pub fn globals(&self) -> [[f32; 4]; GRIDS] {
        std::array::from_fn(|g| match &self.levels[g] {
            Some(l) if self.levels[0].is_some() => {
                [l.first[0] as f32, l.first[1] as f32, l.first[2] as f32, mech::BOUNCE_CELL[g]]
            }
            _ => [0.0; 4],
        })
    }

    /// A place in the open in the camera's room: the camera's own, unless that
    /// lies in a cell a wall fills. The shader can't tell which side of the
    /// wall it is on then, but the walls themselves are known here.
    pub fn eye(&self, cam: Vec3) -> Vec3 {
        let cell = |g: usize, p: Vec3| (p / mech::BOUNCE_CELL[g]).floor().as_ivec3().to_array();
        let solid = |g: usize, p: Vec3| self.levels[g].as_ref().is_some_and(|l| l.solid(cell(g, p)));
        let Some(l) = self.levels[0].as_ref().or(self.levels[1].as_ref()) else { return cam };
        if !solid(0, cam) && !solid(1, cam) {
            return cam;
        }
        let reach = mech::BOUNCE_CELL[1] * 5.0;
        let near: Vec<&Solid> = l.solids.iter().filter(|s| (s.pos - cam).length() < s.half.length() + reach).collect();
        // (the far grid's cells first: what is open there mostly is in the near one)
        for g in [1, 0] {
            if self.levels[g].is_none() || (g == 0 && !solid(0, cam)) {
                continue;
            }
            let c = cell(g, cam);
            let mut places = Vec::new();
            each([-2, -1, -2], [2, 1, 2], |o| {
                let p = (Vec3::from_array(std::array::from_fn(|a| (c[a] + o[a]) as f32)) + Vec3::splat(0.5)) * mech::BOUNCE_CELL[g];
                if !solid(0, p) && !solid(1, p) || g == 0 && !solid(0, p) {
                    places.push(p);
                }
            });
            places.sort_by(|a, b| (*a - cam).length_squared().total_cmp(&(*b - cam).length_squared()));
            if let Some(p) = places.into_iter().find(|p| !near.iter().any(|s| s.between(cam, *p))) {
                return p;
            }
        }
        cam
    }

    /// The next cells of those in view, `most` at once.
    fn take_seen(&mut self, gl: &Globals, most: usize, out: &mut Vec<u32>) {
        let Some(level) = &self.levels[0] else { return };
        while out.len() < most {
            if self.seen_at >= self.seen.len() {
                if !out.is_empty() {
                    return;
                }
                let size = mech::BOUNCE_CELL[0];
                let cam = Vec3::new(gl.cam_pos[0], gl.cam_pos[1], gl.cam_pos[2]);
                let m = glam::Mat4::from_cols_array_2d(&gl.view_proj).transpose();
                let side = [m.w_axis + m.x_axis, m.w_axis - m.x_axis, m.w_axis + m.y_axis, m.w_axis - m.y_axis]
                    .map(|p| p / p.truncate().length().max(1e-6));
                let start = wrap(level.first);
                self.seen.clear();
                self.seen.extend(level.list.iter().filter(|v| {
                    let w = [**v & 255, **v >> 8 & 255, **v >> 16 & 255];
                    let rel: [f32; 3] = std::array::from_fn(|a| ((w[a] as usize + N[a] - start[a]) % N[a]) as f32 + 0.5);
                    let p = (cell_vec(level.first) + Vec3::from_array(rel)) * size - cam;
                    p.length_squared() < mech::BOUNCE_CLOSE * mech::BOUNCE_CLOSE
                        || p.length_squared() < mech::BOUNCE_SEEN * mech::BOUNCE_SEEN && side.iter().all(|s| s.truncate().dot(p) + s.w > -size)
                }));
                self.seen_at = 0;
                self.seen_turn += 1;
                if self.seen.is_empty() {
                    return;
                }
            }
            let n = (most - out.len()).min(self.seen.len() - self.seen_at);
            let turn = (self.seen_turn % 8) << 25;
            out.extend(self.seen[self.seen_at..self.seen_at + n].iter().map(|v| v | turn));
            self.seen_at += n;
        }
    }

    /// Records this frame's share of the work, if there is any.
    pub fn encode(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, gl: &Globals) {
        if self.levels.iter().all(|l| l.is_none()) {
            return;
        }
        let v3 = |a: [f32; 4]| Vec3::new(a[0], a[1], a[2]);
        let cover = gl.outdoor[3];
        let sky: [Vec3; 6] = std::array::from_fn(|i| v3(gl.env[i]) + v3(gl.outdoor) * (2.0 - cover));
        let sun = v3(gl.sun_color) * gl.sun_dir[3] * cover * cover;
        let to_sun = v3(gl.sun_dir).normalize_or_zero();
        // (the sky's and the sun's light in steps too small to see: a day that
        // passes keeps the rays going, noise in the numbers doesn't)
        let key: Vec<i32> = sky.iter().chain([&sun]).flat_map(|v| v.to_array()).map(|v| (v.max(1e-4).ln() * 40.0).round() as i32)
            .chain(to_sun.to_array().map(|v| (v * 100.0).round() as i32)).collect();
        if key != self.sky {
            self.sky = key;
            self.changed();
        }
        let len: [u32; GRIDS] = std::array::from_fn(|g| self.levels[g].as_ref().map_or(0, |l| l.list.len() as u32));
        let busy: [bool; GRIDS] = std::array::from_fn(|g| len[g] > 0 && u64::from(self.traced[g]) < u64::from(len[g]) * u64::from(mech::BOUNCE_SETTLE));
        let fill = u64::from(self.filled) < (GRIDS * BRICKS * 4) as u64;
        self.working = busy.contains(&true) || fill;
        if !busy.contains(&true) && !fill && self.new.iter().all(|n| n.is_none()) {
            return;
        }
        // Half goes to what is in view, and a third of the rest to the far
        // grid while both have work.
        // As much a second however many frames there are.
        let now = renge_core::sim_clock::now();
        let passed = self.last.replace(now).map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32());
        let all = (self.ask.cells() as f32 * (passed * 60.0).clamp(0.2, 1.0)) as u32;
        // (twice as much where there is no light yet: after a jump to another place)
        let all = if !self.fresh[0].is_empty() || self.out.1 > 0.0 {
            all * 2
        } else if self.hurry > 0.0 {
            all
        } else {
            (all as f32 * mech::BOUNCE_CALM) as u32
        };
        self.hurry -= passed;
        self.out.1 -= passed;
        let mut cells: Vec<u32> = Vec::with_capacity(all as usize);
        if busy[0] {
            self.take_seen(gl, all as usize / 2, &mut cells);
        }
        let rest = all - cells.len() as u32;
        let share = match busy {
            [true, true] => [rest - rest / 3, rest / 3],
            [a, b] => [if a { rest } else { 0 }, if b { rest } else { 0 }],
        };
        for g in 0..GRIDS {
            let Some(l) = &self.levels[g] else { continue };
            let n = share[g].min(len[g]);
            for _ in 0..n {
                if let Some(i) = self.fresh[g].next() {
                    cells.push(l.list[i as usize] | (self.turn[g] % 8) << 25);
                    continue;
                }
                cells.push(l.list[self.at[g] as usize] | (self.turn[g] % 8) << 25);
                self.at[g] += 1;
                if self.at[g] == len[g] {
                    self.at[g] = 0;
                    self.turn[g] += 1;
                }
            }
            self.traced[g] = self.traced[g].saturating_add(n);
        }
        if !cells.is_empty() {
            queue.write_buffer(&self.list, 0, bytemuck::cast_slice(&cells));
        }
        let cells = cells.len() as u32;
        let fills = if fill { mech::BOUNCE_FILL } else { 0 };
        let grid = self.globals();
        let far = 1e9;
        let params = Params {
            grid: std::array::from_fn(|g| if grid[g][3] > 0.0 { grid[g] } else { [far, far, far, mech::BOUNCE_CELL[g]] }),
            // (w: 1 clear what is new, 2 clear all)
            was: std::array::from_fn(|g| match self.new[g] {
                None => [0.0; 4],
                Some(None) => [0.0, 0.0, 0.0, 2.0],
                Some(Some(f)) => [f[0] as f32, f[1] as f32, f[2] as f32, 1.0],
            }),
            sky: sky.map(|v| v.extend(0.0).to_array()),
            sun_dir: to_sun.extend(0.0).to_array(),
            sun_light: sun.extend(0.0).to_array(),
            range: [cells, 0, 0, 0],
            count: [self.lamps as u32, (self.lit.len() - self.lamps) as u32, self.fill_at, fills],
            out: if self.out.1 > 0.0 { self.out.0 } else { [0.0; 4] },
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bounced light"),
            timestamp_writes: crate::gpu_timing::pass("gpu: bounced light").as_ref().map(|t| t.compute()),
        });
        if self.new.iter().any(|n| n.is_some()) {
            pass.set_pipeline(&self.clear);
            pass.set_bind_group(0, &self.store_bg, &[]);
            pass.dispatch_workgroups(N[0] as u32 / 4, (GRIDS * N[1]) as u32 / 4, N[2] as u32 / 4);
            self.new = [None; GRIDS];
        }
        if cells > 0 {
            pass.set_bind_group(0, &self.trace_bg, &[]);
            pass.set_pipeline(&self.shade);
            pass.dispatch_workgroups(1, cells.div_ceil(8), 1);
            pass.set_pipeline(&self.trace);
            pass.dispatch_workgroups(cells, 1, 1);
            pass.set_pipeline(&self.store);
            pass.set_bind_group(0, &self.store_bg, &[]);
            pass.dispatch_workgroups(cells.div_ceil(32), 1, 1);
        }
        if fills > 0 {
            pass.set_bind_group(0, &self.trace_bg, &[]);
            pass.set_pipeline(&self.fill);
            pass.dispatch_workgroups(fills, 1, 1);
            pass.set_pipeline(&self.store_fill);
            pass.set_bind_group(0, &self.store_bg, &[]);
            pass.dispatch_workgroups(fills, 1, 1);
        }
        drop(pass);
        if fills > 0 {
            self.fill_at = (self.fill_at + fills) % (GRIDS * BRICKS) as u32;
            self.filled = self.filled.saturating_add(fills);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(pos: Vec3, size: Vec3, turn: f32) -> Solid {
        Solid { pos, rot: Mat3::from_rotation_y(turn), half: size * 0.5, shape: Shape::Kind(MeshKind::Block), color: Vec3::splat(0.5), glows: false }
    }

    fn level(solids: Vec<Solid>, was: Option<Arc<Level>>) -> Option<Level> {
        build(&Gathered { grid: 0, first: [-64, -24, -64], solids: Arc::new(solids), terrain: None, terrain_color: Vec::new(), was })
    }

    /// Whether open cells that touch by a side, an edge or a corner lead from
    /// one point to another, without going further than `reach` cells from it.
    fn joined(l: &Level, from: [i32; 3], to: [i32; 3], reach: i32) -> bool {
        let (mut seen, mut next) = (std::collections::HashSet::from([from]), vec![from]);
        while let Some(c) = next.pop() {
            if c == to {
                return true;
            }
            each([-1; 3], [1; 3], |o| {
                let n: [i32; 3] = std::array::from_fn(|a| c[a] + o[a]);
                if (0..3).all(|a| (n[a] - from[a]).abs() <= reach) && !l.solid(n) && seen.insert(n) {
                    next.push(n);
                }
            });
        }
        false
    }

    #[test]
    fn a_thin_wall_has_no_gaps_wherever_it_stands() {
        for turn in [0.0f32, 0.3, 0.52, 0.785, 1.2] {
            for shift in [0.0, 0.31, 0.73, 1.0, 1.6] {
                for thick in [0.5, 1.0] {
                    let l = level(vec![wall(Vec3::new(shift, 0.0, 0.0), Vec3::new(thick, 90.0, 120.0), turn)], None).unwrap();
                    let side = Mat3::from_rotation_y(turn) * Vec3::X * 8.0 + Vec3::X * shift;
                    let cell = |p: Vec3| (p / mech::BOUNCE_CELL[0]).floor().as_ivec3().to_array();
                    assert!(!l.solid(cell(side)) && !l.solid(cell(-side)), "both sides stay open");
                    assert!(!joined(&l, cell(side), cell(-side), 12), "a gap: turn {turn}, shift {shift}, {thick} studs thick");
                }
            }
        }
    }

    #[test]
    fn legs_and_cables_stop_no_light() {
        let l = level(vec![wall(Vec3::new(1.0, 1.0, 1.0), Vec3::new(0.4, 8.0, 0.4), 0.0)], None).unwrap();
        assert!(l.bricks.iter().all(|b| *b == [0, 0]));
    }

    #[test]
    fn a_door_that_opens_is_traced_first_and_nothing_else_is_new() {
        let door = wall(Vec3::new(1.0, 5.0, 1.0), Vec3::new(2.0, 10.0, 6.0), 0.0);
        let frame = wall(Vec3::new(1.0, 5.0, 40.0), Vec3::new(2.0, 10.0, 60.0), 0.0);
        let floor = wall(Vec3::new(0.0, -1.0, 0.0), Vec3::new(200.0, 2.0, 200.0), 0.0);
        let shut = Arc::new(level(vec![door.clone(), frame.clone(), floor.clone()], None).unwrap());
        assert!(level(vec![door.clone(), frame.clone(), floor.clone()], Some(shut.clone())).is_none(), "nothing changed");
        let open = level(vec![frame.clone(), floor.clone()], Some(shut.clone())).unwrap();
        assert!(open.fresh > 0 && open.fresh < 60, "only where the door was: {}", open.fresh);
        assert!((1..=10).contains(&open.recolored.len()), "only the rows it stood in: {}", open.recolored.len());
        // Shut again: its cells are looked at once more, to lose their light.
        let again = level(vec![door, frame, floor], Some(Arc::new(open))).unwrap();
        assert!(again.fresh >= 15, "{}", again.fresh);
    }

    #[test]
    fn the_grid_follows_in_steps_and_keeps_what_it_knows() {
        let a = first_for(None, 0, Vec3::ZERO);
        assert_eq!(a, [-64, -24, -64]);
        assert_eq!(first_for(Some(a), 0, Vec3::new(9.0, 0.0, 0.0)), a, "not for a few steps");
        let b = first_for(Some(a), 0, Vec3::new(17.0, 0.0, 0.0));
        assert_eq!(b, [-56, -24, -64]);
        let floor = wall(Vec3::new(0.0, -3.0, 0.0), Vec3::new(900.0, 2.0, 900.0), 0.0);
        let at = |first, was| build(&Gathered { grid: 0, first, solids: Arc::new(vec![floor.clone()]), terrain: None, terrain_color: Vec::new(), was }).unwrap();
        let l = at(b, Some(Arc::new(at(a, None))));
        assert_eq!(l.was_first, Some(a));
        assert!(l.fresh * 10 < l.list.len(), "only the new edge: {} of {}", l.fresh, l.list.len());
    }

    #[test]
    fn a_restless_lamp_bounces_its_average_and_a_switched_one_at_once() {
        let r = rbx_dom_weak::types::Ref::new();
        let lamp = |v: f32, x: f32| LightRaw { pos_range: [0.0, 0.0, 0.0, 30.0], color: [v, v, v, 1.0], dir: [x, 0.0, (1.0 - x * x).sqrt(), 0.5], ..bytemuck::Zeroable::zeroed() };
        let sum = |l: &[LightRaw]| l.iter().map(|l| l.color[0]).sum::<f32>();
        let mut past = Lately::default();
        assert_eq!(past.lamps(0.0, &[(r, lamp(1.0, 0.0))]).len(), 1);
        assert_eq!(sum(&past.lamps(5.0, &[(r, lamp(3.0, 0.0))])), 3.0, "brighter at once");
        assert!(past.lamps(10.0, &[]).is_empty(), "off at once");
        // Flickering: one lamp, neither bright nor dark.
        let mut seen = Vec::new();
        for i in 0..400 {
            let l = past.lamps(20.0 + i as f64 * 0.02, &[(r, lamp(if i % 7 < 3 { 2.0 } else { 0.5 }, 0.0))]);
            assert!(l.len() == 1);
            if i > 100 { seen.push(sum(&l)) }
        }
        let (lo, hi) = seen.iter().fold((9.0f32, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(lo > 0.4 && hi < 2.01, "{lo} to {hi}");
        assert!(seen.windows(2).all(|w| (w[0] - w[1]).abs() < 0.2), "in small steps");
        // Turning: several lamps that together are as bright as the one.
        let l = (0..200).map(|i| past.lamps(40.0 + i as f64 * 0.02, &[(r, lamp(1.0, (i as f32 * 0.1).sin()))])).last().unwrap();
        assert!(l.len() == mech::BOUNCE_PAST && (sum(&l) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_lamp_that_goes_off_is_told_from_one_that_moves() {
        let at = |x: f32, v: f32| Source { pos: [x, 0.0, 0.0, 20.0], color: [v; 4], ..bytemuck::Zeroable::zeroed() };
        assert_eq!(went_out(&[at(0.0, 1.0), at(50.0, 1.0)], &[at(50.0, 1.0)]), Some([0.0, 0.0, 0.0, 20.0]));
        assert_eq!(went_out(&[at(0.0, 1.0)], &[at(1.0, 1.0)]), None, "carried along");
        assert_eq!(went_out(&[at(0.0, 1.0)], &[at(0.0, 0.8)]), None, "a little dimmer");
        assert_eq!(went_out(&[at(50.0, 1.0)], &[at(0.0, 1.0), at(50.0, 1.0)]), None, "one more");
        // A power cut: around them all.
        assert_eq!(went_out(&[at(0.0, 1.0), at(50.0, 1.0)], &[]), Some([25.0, 0.0, 0.0, 45.0]));
    }

    #[test]
    fn a_long_tube_is_lit_from_several_points() {
        let g = Glow { pos: Vec3::ZERO, rot: Mat3::IDENTITY, half: Vec3::new(12.0, 0.25, 0.25), color: Vec3::ONE };
        let p = pieces(&g);
        assert_eq!(p.len(), 3);
        // (what is seen of them together is what is seen of the tube)
        assert!((p.iter().map(|p| p.dir[1]).sum::<f32>() - 24.0 * 0.5).abs() < 1e-3);
    }

    /// The light in a cell's six sides, as the graphics chip left it.
    fn light(device: &wgpu::Device, queue: &wgpu::Queue, b: &Bounce, c: [i32; 3]) -> [[f32; 4]; 6] {
        let w = wrap(c);
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 6,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = device.create_command_encoder(&Default::default());
        for side in 0..6 {
            e.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: b.view.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: w[0] as u32, y: w[2] as u32, z: (side * (N[1] + 2) + 1 + w[1]) as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &out,
                    layout: wgpu::TexelCopyBufferLayout { offset: side as u64 * 256, bytes_per_row: Some(256), rows_per_image: None },
                },
                wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            );
        }
        queue.submit([e.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = out.slice(..).get_mapped_range().unwrap().to_vec();
        std::array::from_fn(|s| std::array::from_fn(|i| {
            let at = s * 256 + i * 2;
            // (a half float; none here is negative)
            let v = u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
            if v < 1024 { v as f32 / 2f32.powi(24) } else { (1024 + (v & 1023)) as f32 * 2f32.powi((v >> 10) as i32 - 25) }
        }))
    }

    /// Two rooms with a wall one stud thick between them, a lamp in one of
    /// them: its red wall colors the light there, and none of it, nor of the
    /// day outside, gets into the other.
    #[test]
    fn light_bounces_in_its_room_and_stays_there() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no GPU adapter here: skipped");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let mut solids = Vec::new();
        for y in [0.0, 12.0] {
            solids.push(wall(Vec3::new(0.0, y, 0.0), Vec3::new(41.0, 1.0, 21.0), 0.0));
        }
        for x in [-20.0, 0.0, 20.0] {
            solids.push(wall(Vec3::new(x, 6.0, 0.0), Vec3::new(1.0, 12.0, 21.0), 0.0));
        }
        for z in [-10.0, 10.0] {
            solids.push(wall(Vec3::new(0.0, 6.0, z), Vec3::new(41.0, 12.0, 1.0), 0.0));
        }
        for s in &mut solids {
            s.color = Vec3::splat(0.8);
        }
        solids[4].color = Vec3::new(0.8, 0.02, 0.02);
        let mut b = Bounce::new(&device, Ask::High);
        b.set_level(&queue, Arc::new(level(solids, None).unwrap()));
        let lamp = LightRaw { pos_range: [10.0, 8.0, 0.0, 40.0], color: [2.0, 2.0, 2.0, 0.0], extra: [0.0, 0.0, 1.0, -1.0], ..bytemuck::Zeroable::zeroed() };
        b.set_sources(&queue, Vec3::ZERO, &[lamp], &[]);
        let mut gl: Globals = bytemuck::Zeroable::zeroed();
        gl.outdoor = [0.5, 0.5, 0.5, 1.0];
        gl.sun_color = [1.0, 1.0, 1.0, 0.0];
        gl.sun_dir = [0.3, 0.9, 0.2, 1.0];
        let settle = |b: &mut Bounce| {
            let mut frames = 0;
            while frames < 40 || b.busy() {
                let mut e = device.create_command_encoder(&Default::default());
                b.encode(&queue, &mut e, &gl);
                queue.submit([e.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                frames += 1;
                assert!(frames < 20_000, "it never settles");
            }
        };
        settle(&mut b);
        let bright = light(&device, &queue, &b, [5, 2, 0]);
        assert!(bright.iter().all(|s| s[3] == 1.0 && s[0] > 0.05), "{bright:?}");
        // (the red wall is toward +X)
        assert!(bright[0][0] > bright[0][1] * 1.5, "red comes from the red wall: {bright:?}");
        assert!(bright[3][0] < bright[3][1] * 1.4, "and less of it from the floor: {bright:?}");
        for c in [[-5, 2, 0], [-9, 2, 3], [-2, 2, -3], [-5, 4, 0]] {
            let dark = light(&device, &queue, &b, c);
            assert!(dark.iter().all(|s| s[3] == 1.0 && s[0] + s[1] + s[2] < 1e-3), "light in the dark room at {c:?}: {dark:?}");
        }
        let outside = light(&device, &queue, &b, [0, 7, 0]);
        assert!(outside[2][0] > 0.4, "the open sky: {outside:?}");
        assert_eq!(light(&device, &queue, &b, [5, 0, 0]), [[0.0; 4]; 6], "none in the floor itself");
        // The lamp goes off: what the white walls gave each other has to go too.
        b.set_sources(&queue, Vec3::ZERO, &[], &[]);
        settle(&mut b);
        let after = light(&device, &queue, &b, [5, 2, 0]);
        assert!(after.iter().zip(&bright).all(|(a, b)| a[0] < b[0] * 0.02 + 1e-3), "dark again: {after:?}, was {bright:?}");
    }

    /// What the scene's shader reads (`bounce_in` of shaders/scene/surroundings.wgsl)
    /// at points of a ceiling, each seen from its own eye.
    fn on_a_ceiling(device: &wgpu::Device, queue: &wgpu::Queue, b: &Bounce, seen: &[(Vec3, Vec3)]) -> Vec<[f32; 4]> {
        use wgpu::util::DeviceExt;
        let scene = include_str!("shaders/scene/surroundings.wgsl");
        let from = scene.find("/// The bounced light around").unwrap();
        let reads = &scene[from..from + scene[from..].find("//#endif").unwrap()];
        let source = format!(
            "const BOUNCE_CELLS: vec3<i32> = vec3<i32>({}, {}, {});\nconst BOUNCE_OFFSET: f32 = {:?};\nconst BOUNCE_EDGE: f32 = {:?};\nconst BOUNCE_ASIDE: f32 = {:?};
struct Eye {{ cam_pos: vec4<f32>, bounce_eye: vec4<f32> }};
var<private> g: Eye;
@group(0) @binding(0) var bounce_tex: texture_3d<f32>;
@group(0) @binding(1) var low_material_sampler: sampler;
@group(0) @binding(2) var<storage, read_write> points: array<array<vec4<f32>, 3>>;
{reads}
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    g = Eye(points[id.x][1], points[id.x][2]);
    let down = vec3<f32>(0.0, -1.0, 0.0);
    points[id.x][0] = bounce_in(vec4<f32>(-64.0, -24.0, -64.0, {:?}), 0.0, points[id.x][0].xyz, down, down);
}}",
            N[0], N[1], N[2], mech::BOUNCE_OFFSET, mech::BOUNCE_EDGE, mech::BOUNCE_ASIDE, mech::BOUNCE_CELL[0]
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None, layout: None, module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None,
        });
        let data: Vec<[f32; 4]> = seen.iter().flat_map(|(p, eye)| [*p, *eye, b.eye(*eye)].map(|v| v.extend(1.0).to_array())).collect();
        let points = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None, contents: bytemuck::cast_slice(&data), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: points.size(), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&b.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: points.as_entire_binding() },
            ],
        });
        let mut e = device.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(seen.len() as u32, 1, 1);
        }
        e.copy_buffer_to_buffer(&points, 0, &out, 0, points.size());
        queue.submit([e.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = out.slice(..).get_mapped_range().unwrap().to_vec();
        bytemuck::pod_collect_to_vec::<u8, [f32; 4]>(&bytes).into_iter().step_by(3).collect()
    }

    /// Two long corridors with a wall between them, a row of lamps in one. A
    /// wall fills whole cells, so the ceiling beside it can lie in one: it was
    /// a black strip, seen along the corridor or from close to the wall.
    #[test]
    fn a_ceiling_is_lit_up_to_the_wall_wherever_that_stands() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("no GPU adapter here: skipped");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        for shift in [0.0f32, 0.3, 0.5, 0.8, 1.0, 1.5, 1.8] {
            let mut solids = Vec::new();
            for y in [0.0, 12.0] {
                solids.push(wall(Vec3::new(shift, y, 0.0), Vec3::new(41.0, 1.0, 101.0), 0.0));
            }
            for x in [-20.0, 0.0, 20.0] {
                solids.push(wall(Vec3::new(shift + x, 6.0, 0.0), Vec3::new(1.0, 12.0, 101.0), 0.0));
            }
            for z in [-50.0, 50.0] {
                solids.push(wall(Vec3::new(shift, 6.0, z), Vec3::new(41.0, 12.0, 1.0), 0.0));
            }
            let mut b = Bounce::new(&device, Ask::High);
            b.set_level(&queue, Arc::new(level(solids, None).unwrap()));
            let lamps: Vec<LightRaw> = [-40.0, -20.0, 0.0, 20.0, 40.0].iter()
                .map(|z| LightRaw { pos_range: [shift + 10.0, 8.0, *z, 40.0], color: [2.0, 2.0, 2.0, 0.0], extra: [0.0, 0.0, 1.0, -1.0], ..bytemuck::Zeroable::zeroed() })
                .collect();
            b.set_sources(&queue, Vec3::ZERO, &lamps, &[]);
            let gl: Globals = bytemuck::Zeroable::zeroed();
            let mut frames = 0;
            while frames < 40 || b.busy() {
                let mut e = device.create_command_encoder(&Default::default());
                b.encode(&queue, &mut e, &gl);
                queue.submit([e.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                frames += 1;
                assert!(frames < 20_000, "it never settles");
            }
            // From the wall's own side out into each corridor, from its middle and beside the wall.
            for (side, lit) in [(1.0f32, true), (-1.0, false)] {
                for eye in [10.0, 1.7, 0.9] {
                    let ats = [0.55, 0.7, 0.9, 1.1, 1.4, 1.8, 2.5, 4.0, 10.0];
                    let seen = ats.map(|x| (Vec3::new(shift + side * x, 11.5, -20.0), Vec3::new(shift + side * eye, 6.0, 40.0)));
                    let got = on_a_ceiling(&device, &queue, &b, &seen);
                    for (x, v) in ats.iter().zip(&got) {
                        let found = v[0] * v[3];
                        let what = format!("wall at {shift}, {x} studs off it, eye {eye}, lit {lit}: {v:?}");
                        if lit { assert!(found > got[8][0] * 0.4, "{what}") } else { assert!(found < 1e-2, "{what}") }
                    }
                }
            }
        }
    }

    #[test]
    fn the_shader_is_valid() {
        use wgpu::naga;
        let m = naga::front::wgsl::parse_str(&shader()).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&shader())));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap();
    }
}
