//! What a recipe paints on, and how its result becomes the pictures.

use crate::field::{self, Field, Kind};
use crate::math::*;
use crate::{Maps, Material};

/// One pixel of a material.
#[derive(Clone, Copy)]
pub struct Px {
    pub color: Rgb,
    /// How much of the part's Color it takes on.
    pub tint: f32,
    pub rough: f32,
    pub metal: f32,
    /// 0 to 1.
    pub height: f32,
    pub glow: f32,
}

impl Default for Px {
    fn default() -> Self {
        Px { color: [0.8; 3], tint: 1.0, rough: 0.8, metal: 0.0, height: 0.5, glow: 0.0 }
    }
}

impl Px {
    /// `other` laid over this by `t`.
    pub fn under(self, other: Px, t: f32) -> Px {
        Px {
            color: mix3(self.color, other.color, t),
            tint: mix(self.tint, other.tint, t),
            rough: mix(self.rough, other.rough, t),
            metal: mix(self.metal, other.metal, t),
            height: mix(self.height, other.height, t),
            glow: mix(self.glow, other.glow, t),
        }
    }
}

/// A finished painting.
pub struct Look {
    pub px: Vec<Px>,
    /// Studs between height 0 and 1.
    pub depth: f32,
    /// How dark dents and joints are.
    pub shade: f32,
}

pub struct Canvas {
    pub n: usize,
    pub studs: f32,
}

impl Canvas {
    /// Clouds: `f` bumps to the tile and finer ones on top.
    pub fn clouds(&self, f: usize, octaves: usize, seed: u32) -> Field {
        field::noise(self.n, Kind::Soft, f, f, octaves, 0.5, seed)
    }

    /// Clouds with stronger fine bumps.
    pub fn rough(&self, f: usize, octaves: usize, seed: u32) -> Field {
        field::noise(self.n, Kind::Soft, f, f, octaves, 0.7, seed)
    }

    pub fn ridges(&self, f: usize, octaves: usize, seed: u32) -> Field {
        field::noise(self.n, Kind::Ridged, f, f, octaves, 0.5, seed)
    }

    pub fn lumps(&self, f: usize, octaves: usize, seed: u32) -> Field {
        field::noise(self.n, Kind::Billow, f, f, octaves, 0.5, seed)
    }

    /// Clouds stretched one way: `fx` by `fy` to the tile.
    pub fn streaks(&self, fx: usize, fy: usize, octaves: usize, seed: u32) -> Field {
        field::noise(self.n, Kind::Soft, fx, fy, octaves, 0.6, seed)
    }

    pub fn grain(&self, seed: u32) -> Field {
        field::grain(self.n, seed)
    }

    pub fn field(&self, f: impl Fn(f32, f32) -> f32 + Sync) -> Field {
        Field::make(self.n, f)
    }

    /// `f(index, u, v)` for every pixel.
    pub fn paint(&self, depth: f32, shade: f32, f: impl Fn(usize, f32, f32) -> Px + Sync) -> Look {
        let n = self.n;
        let mut px = vec![Px::default(); n * n];
        let k = 1.0 / n as f32;
        field::rows(n, &mut px, |y, row| {
            for (x, o) in row.iter_mut().enumerate() {
                *o = f(y * n + x, (x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
            }
        });
        Look { px, depth, shade }
    }

    /// Draws `count` strokes over each other; see [`Strokes`].
    pub fn strokes(&self) -> Strokes {
        Strokes { n: self.n, height: vec![0.0; self.n * self.n], id: vec![0; self.n * self.n], at: vec![[0.0; 2]; self.n * self.n] }
    }

    /// Fine scratches, `count` of them, along `turn` (in turns) give or take
    /// `spread`: 1 in a scratch.
    pub fn scratches(&self, count: u32, turn: f32, spread: f32, length: f32, seed: u32) -> Field {
        let n = self.n;
        let mut out = Field::new(n);
        for i in 0..count {
            let h = hash(i as i32, 77, seed);
            let a = turn + srnd(h, 1) * spread;
            let (dx, dy) = (cos_turn(a), sin_turn(a));
            let len = length * mix(0.3, 1.0, rnd(h, 2)) * n as f32;
            let (x0, y0) = (rnd(h, 3) * n as f32, rnd(h, 4) * n as f32);
            let bend = srnd(h, 5) * 0.12;
            let k = mix(0.3, 1.0, rnd(h, 6));
            let steps = len.max(1.0) as usize;
            for s in 0..steps {
                let t = s as f32 / steps as f32;
                let (px, py) = (x0 + dx * s as f32 - dy * bend * t * t * len, y0 + dy * s as f32 + dx * bend * t * t * len);
                let i = (py.floor() as i32).rem_euclid(n as i32) as usize * n + (px.floor() as i32).rem_euclid(n as i32) as usize;
                out.v[i] = out.v[i].max(k * sat(4.0 * t * (1.0 - t) + 0.2));
            }
        }
        out
    }
}

/// Many small things lying over each other (blades, leaves, stones): the
/// highest shows.
pub struct Strokes {
    n: usize,
    pub height: Vec<f32>,
    /// Which stroke shows, 0 for none.
    pub id: Vec<u32>,
    /// Where on it: along 0 to 1, across -1 to 1.
    pub at: Vec<[f32; 2]>,
}

/// One bent, pointed stroke.
#[derive(Clone, Copy)]
pub struct Stroke {
    pub u: f32,
    pub v: f32,
    /// Direction in turns, length and half width in tiles.
    pub turn: f32,
    pub length: f32,
    pub width: f32,
    /// How far it curls sideways, in lengths.
    pub bend: f32,
    pub from: f32,
    pub to: f32,
    /// Height lost from its middle to its sides.
    pub round: f32,
}

impl Strokes {
    /// `shape(t)` is the width, 0 to 1, at `t` along it.
    pub fn draw(&mut self, s: &Stroke, id: u32, shape: impl Fn(f32) -> f32) {
        let n = self.n as f32;
        let (dx, dy) = (cos_turn(s.turn), sin_turn(s.turn));
        let len = (s.length * n).max(1.0);
        // (half a pixel at least, or it would be missed)
        let width = (s.width * n).max(0.5);
        let steps = (len * 1.5) as usize + 1;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let side = s.bend * t * t * len;
            let (cx, cy) = (s.u * n + dx * t * len - dy * side, s.v * n + dy * t * len + dx * side);
            // The way it runs here, for a square cut.
            let (tx, ty) = (dx - dy * 2.0 * s.bend * t, dy + dx * 2.0 * s.bend * t);
            let k = 1.0 / (tx * tx + ty * ty).sqrt();
            let (nx, ny) = (-ty * k, tx * k);
            let w = (width * shape(t)).max(0.35);
            let across = (w * 1.5) as i32 + 1;
            for j in -across..=across {
                let a = j as f32 / across as f32;
                let (x, y) = (cx + nx * a * w, cy + ny * a * w);
                let at = (y.floor() as i32).rem_euclid(self.n as i32) as usize * self.n
                    + (x.floor() as i32).rem_euclid(self.n as i32) as usize;
                let h = mix(s.from, s.to, t) - s.round * a * a;
                if h > self.height[at] {
                    self.height[at] = h;
                    self.id[at] = id;
                    self.at[at] = [t, a];
                }
            }
        }
    }
}

fn byte(v: f32) -> u8 {
    (sat(v) * 255.0 + 0.5) as u8
}

pub(crate) fn finish(material: &Material, look: Look) -> Maps {
    let count = look.px.len();
    let n = {
        let mut n = 1;
        while n * n < count {
            n += 1;
        }
        n
    };
    let height = Field { n, v: look.px.iter().map(|p| sat(p.height)).collect() };
    // Dents are darker: less light gets in, and dirt stays.
    let near = height.blur(0.05 / material.studs * 2.0);
    let far = height.blur(0.35 / material.studs * 2.0);
    let studs_high = look.depth;
    let mut colors: Vec<Rgb> = look
        .px
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let h = height.v[i];
            let dent = ((near.v[i] - h) * 9.0 + (far.v[i] - h) * 4.0) * studs_high * look.shade * 2.0;
            let k = if dent > 0.0 { 1.0 / (1.0 + dent * 0.7) } else { 1.0 - dent * 0.2 };
            mul(p.color, k)
        })
        .collect();
    // To the average it is said to have, the way the renderer averages it
    // (squared). Whatever would be brighter than white pulls the rest up a bit.
    for c in 0..3 {
        let want = material.average[c] as f32 / 255.0;
        for _ in 0..3 {
            let sum: f32 = colors.chunks(n).map(|r| r.iter().map(|p| p[c].min(1.0) * p[c].min(1.0)).sum::<f32>()).sum();
            let now = (sum / count as f32).sqrt().max(1e-4);
            let k = want / now;
            colors.iter_mut().for_each(|p| p[c] = (p[c] * k).min(1.0));
        }
    }
    let slope = n as f32 / material.studs * look.depth / 8.0;
    let mut surface = vec![[0u8; 4]; count];
    field::rows(n, &mut surface, |y, row| {
        let up = (y + n - 1) % n * n;
        let here = y * n;
        let down = (y + 1) % n * n;
        let h = &height.v;
        for (x, o) in row.iter_mut().enumerate() {
            let (l, r) = ((x + n - 1) % n, (x + 1) % n);
            let gx = (h[up + r] + 2.0 * h[here + r] + h[down + r]) - (h[up + l] + 2.0 * h[here + l] + h[down + l]);
            let gy = (h[down + l] + 2.0 * h[down + x] + h[down + r]) - (h[up + l] + 2.0 * h[up + x] + h[up + r]);
            let (nx, ny) = (-gx * slope, gy * slope);
            let k = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
            let p = &look.px[here + x];
            *o = [byte(nx * k * 0.5 + 0.5), byte(ny * k * 0.5 + 0.5), byte(p.rough), byte(p.metal)];
        }
    });
    Maps {
        size: n,
        color: colors.iter().zip(&look.px).map(|(c, p)| [byte(c[0]), byte(c[1]), byte(c[2]), byte(p.tint)]).collect(),
        surface,
        height: height.v.iter().map(|h| byte(*h)).collect(),
        glow: look.px.iter().map(|p| byte(p.glow)).collect(),
        occlusion: vec![255; count],
    }
}
