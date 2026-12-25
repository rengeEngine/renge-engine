//! Wood grain, shared by every board, plank and shingle.

use crate::canvas::{Canvas, Px};
use crate::field::Field;
use crate::math::*;

pub struct Grain {
    wave: Field,
    fibre: Field,
    pores: Field,
    blotch: Field,
}

/// What the grain is like at a place.
#[derive(Clone, Copy)]
pub struct Cut {
    /// Dark late wood of a year ring, 0 to 1.
    pub ring: f32,
    /// Fine fibres, 0 to 1, average 0.5.
    pub fibre: f32,
    /// Short dark pores, 0 to 1.
    pub pore: f32,
    /// Slow changes of tone, average 0.5.
    pub blotch: f32,
    /// 1 inside a knot.
    pub knot: f32,
}

impl Grain {
    pub fn new(c: &Canvas, seed: u32) -> Self {
        Grain {
            wave: c.streaks(2, 5, 3, seed + 1),
            fibre: c.streaks(4, 90, 3, seed + 2),
            pores: c.streaks(20, 170, 2, seed + 3),
            blotch: c.streaks(3, 7, 3, seed + 4),
        }
    }

    /// The cut of piece `id` at `x` along and `y` across the grain, in
    /// tiles, with `rings` year rings to the tile. Every piece is cut from
    /// another part of the tree.
    pub fn cut(&self, x: f32, y: f32, id: u32, rings: f32, wide: f32, long: f32) -> Cut {
        let (ox, oy) = (rnd(id, 21), rnd(id, 22));
        let (u, v) = (x + ox, y + oy);
        // (curved as if sawn through the middle of a trunk)
        let mid = (y / wide.max(1e-3) - 0.5 + srnd(id, 23) * 0.9) * wide;
        let arch = rnd(id, 24) * 0.5;
        let mut phase = mid.abs() * rings + arch * x * rings * 0.25 + (self.wave.at(u, v) - 0.5) * 2.6;
        let mut knot = 0.0;
        if rnd(id, 25) < 0.3 {
            let (kx, ky) = (mix(0.15, 0.85, rnd(id, 26)) * long, mix(0.25, 0.75, rnd(id, 27)) * wide);
            let (dx, dy) = ((x - kx) * 0.42, y - ky);
            let d = (dx * dx + dy * dy).sqrt();
            let r = wide * mix(0.10, 0.2, rnd(id, 28));
            let near = smooth(r * 3.2, r * 0.7, d);
            phase = mix(phase, d * rings * 2.4, near);
            knot = smooth(r, r * 0.55, d);
        }
        let f = fract(phase);
        // Slowly darker through the summer, back at once in spring.
        let ring = f * f * smooth(1.0, 0.86, f);
        Cut {
            ring,
            fibre: self.fibre.at(u, v),
            pore: smooth(0.66, 0.9, self.pores.at(u, v)),
            blotch: self.blotch.at(u, v),
            knot,
        }
    }
}

/// A sawn board's surface: `light` to `dark` along the grain. The board's
/// own tone comes from its number.
pub fn board(cut: &Cut, id: u32, light: Rgb, dark: Rgb, tones: f32) -> Px {
    let t = sat(cut.ring * 0.62 + (cut.fibre - 0.5) * 0.55 + (cut.blotch - 0.5) * 0.35 + 0.14);
    let mut color = mix3(light, dark, t);
    color = mul(color, 1.0 - cut.pore * 0.2);
    color = mix3(color, mul(dark, 0.55), cut.knot * 0.8);
    color = warm(mul(color, 1.0 + srnd(id, 31) * tones), srnd(id, 32) * tones * 0.25);
    Px {
        color,
        rough: 0.62 + cut.ring * 0.1 + cut.pore * 0.14 + (cut.fibre - 0.5) * 0.12,
        height: 0.8 - cut.ring * 0.09 - cut.pore * 0.12 + (cut.fibre - 0.5) * 0.1 - cut.knot * 0.05,
        ..Px::default()
    }
}
