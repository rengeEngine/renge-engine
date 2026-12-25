//! Square, wrapping pictures of one number per pixel, and the noises they are
//! filled with. Every one of them tiles: what leaves on one side comes back on
//! the other.

use crate::math::*;

/// Rows `f(y, row)` of a picture `n` wide, on a few threads.
pub fn rows<T: Send>(n: usize, out: &mut [T], f: impl Fn(usize, &mut [T]) + Sync) {
    let threads = threads().min(n.div_ceil(64)).max(1);
    if threads == 1 {
        out.chunks_mut(n).enumerate().for_each(|(y, row)| f(y, row));
        return;
    }
    let band = n.div_ceil(threads);
    std::thread::scope(|s| {
        for (b, part) in out.chunks_mut(n * band).enumerate() {
            let f = &f;
            s.spawn(move || part.chunks_mut(n).enumerate().for_each(|(y, row)| f(b * band + y, row)));
        }
    });
}

/// A quarter of the computer, so that a game running meanwhile keeps its pace.
fn threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| (n.get() / 4).clamp(1, 4)))
}

#[derive(Clone)]
pub struct Field {
    pub n: usize,
    pub v: Vec<f32>,
}

impl Field {
    pub fn new(n: usize) -> Self {
        Field { n, v: vec![0.0; n * n] }
    }

    /// From a function of the place in the tile, 0 to 1 both ways.
    pub fn make(n: usize, f: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let mut out = Field::new(n);
        let k = 1.0 / n as f32;
        rows(n, &mut out.v, |y, row| {
            let v = (y as f32 + 0.5) * k;
            for (x, o) in row.iter_mut().enumerate() {
                *o = f((x as f32 + 0.5) * k, v);
            }
        });
        out
    }

    pub fn map(mut self, f: impl Fn(f32) -> f32) -> Self {
        self.v.iter_mut().for_each(|v| *v = f(*v));
        self
    }

    pub fn zip(mut self, other: &Field, f: impl Fn(f32, f32) -> f32) -> Self {
        self.v.iter_mut().zip(&other.v).for_each(|(a, b)| *a = f(*a, *b));
        self
    }

    /// The value at a place in the tile, wrapping, blended between pixels.
    #[inline]
    pub fn at(&self, u: f32, v: f32) -> f32 {
        let n = self.n;
        let x = fract(u) * n as f32 - 0.5;
        let y = fract(v) * n as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let wrap = |i: f32| if i < 0.0 { n - 1 } else { (i as usize) % n };
        let (x0, x1) = (wrap(x0), wrap(x0 + 1.0));
        let (y0, y1) = (wrap(y0) * n, wrap(y0 + 1.0) * n);
        let top = self.v[y0 + x0] * (1.0 - tx) + self.v[y0 + x1] * tx;
        let low = self.v[y1 + x0] * (1.0 - tx) + self.v[y1 + x1] * tx;
        top * (1.0 - ty) + low * ty
    }

    /// Average 0.5, nearly everything between 0 and 1.
    pub fn even(mut self) -> Self {
        let count = self.v.len() as f32;
        let mean = self.v.chunks(self.n).map(|r| r.iter().sum::<f32>()).sum::<f32>() / count;
        let square = self.v.chunks(self.n).map(|r| r.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>()).sum::<f32>();
        let k = 0.2 / (square / count).sqrt().max(1e-6);
        self.v.iter_mut().for_each(|v| *v = sat(0.5 + (*v - mean) * k));
        self
    }

    /// Lowest 0, highest 1.
    pub fn full(mut self) -> Self {
        let (lo, hi) = self.v.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let k = 1.0 / (hi - lo).max(1e-6);
        self.v.iter_mut().for_each(|v| *v = (*v - lo) * k);
        self
    }

    /// Softened over about `radius` of the tile.
    pub fn blur(&self, radius: f32) -> Self {
        let r = (radius * self.n as f32 * 0.6).round() as usize;
        if r == 0 {
            return self.clone();
        }
        let r = r.min(self.n / 2 - 1);
        self.box_across(r).box_across(r).turned().box_across(r).box_across(r).turned()
    }

    /// Softened along one way only.
    pub fn smear(&self, along_u: bool, radius: f32) -> Self {
        let r = ((radius * self.n as f32 * 0.6).round() as usize).clamp(1, self.n / 2 - 1);
        if along_u {
            self.box_across(r).box_across(r)
        } else {
            self.turned().box_across(r).box_across(r).turned()
        }
    }

    fn box_across(&self, r: usize) -> Self {
        let n = self.n;
        let mut out = Field::new(n);
        let k = 1.0 / (2 * r + 1) as f32;
        rows(n, &mut out.v, |y, row| {
            let src = &self.v[y * n..(y + 1) * n];
            let mut sum: f32 = (0..=2 * r).map(|i| src[(n + i - r) % n]).sum();
            for (x, o) in row.iter_mut().enumerate() {
                *o = sum * k;
                sum += src[(x + r + 1) % n] - src[(n + x - r) % n];
            }
        });
        out
    }

    fn turned(&self) -> Self {
        let n = self.n;
        let mut out = Field::new(n);
        rows(n, &mut out.v, |y, row| {
            for (x, o) in row.iter_mut().enumerate() {
                *o = self.v[x * n + y];
            }
        });
        out
    }
}

const DIRECTIONS: [[f32; 2]; 16] = [
    [1.0, 0.0], [0.923_88, 0.382_683], [0.707_107, 0.707_107], [0.382_683, 0.923_88],
    [0.0, 1.0], [-0.382_683, 0.923_88], [-0.707_107, 0.707_107], [-0.923_88, 0.382_683],
    [-1.0, 0.0], [-0.923_88, -0.382_683], [-0.707_107, -0.707_107], [-0.382_683, -0.923_88],
    [0.0, -1.0], [0.382_683, -0.923_88], [0.707_107, -0.707_107], [0.923_88, -0.382_683],
];

/// How the octaves of a noise add up.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Clouds.
    Soft,
    /// Sharp ridges on top.
    Ridged,
    /// Round lumps with sharp creases between.
    Billow,
}

/// Gradient noise with `fx` by `fy` bumps to the tile, and `octaves` finer
/// ones on top, each `gain` as strong.
pub fn noise(n: usize, kind: Kind, fx: usize, fy: usize, octaves: usize, gain: f32, seed: u32) -> Field {
    let mut out = Field::new(n);
    let layers: Vec<(usize, usize, f32, u32)> = (0..octaves)
        .map(|o| (fx << o, fy << o, (0..o).fold(1.0, |a, _| a * gain), seed.wrapping_add(o as u32 * 101)))
        // (finer than the pixels would only be static)
        .filter(|(x, y, _, _)| (*x).max(*y) * 2 <= n)
        .collect();
    rows(n, &mut out.v, |y, row| {
        for &(fx, fy, amp, seed) in &layers {
            octave(n, y, row, fx, fy, amp, seed, kind);
        }
    });
    out.even()
}

#[allow(clippy::too_many_arguments)]
fn octave(n: usize, y: usize, row: &mut [f32], fx: usize, fy: usize, amp: f32, seed: u32, kind: Kind) {
    // (every octave from another start, or their lattices would line up)
    let start = hash(fx as i32, fy as i32, seed ^ 0x5bd1);
    let py = fract((y as f32 + 0.5) / n as f32 + rnd(start, 1)) * fy as f32;
    let iy = py as usize;
    let ty = py - iy as f32;
    let gradient = |x: usize, y: usize| DIRECTIONS[(hash((x % fx) as i32, (y % fy) as i32, seed) & 15) as usize];
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let wy = ease(ty);
    let (across, rnd_x) = (1.0 / n as f32, rnd(start, 2));
    let mut cell = usize::MAX;
    let (mut a, mut b, mut c, mut d) = ([0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]);
    for (x, o) in row.iter_mut().enumerate() {
        let px = fract((x as f32 + 0.5) * across + rnd_x) * fx as f32;
        let ix = px as usize;
        if ix != cell {
            cell = ix;
            (a, b) = (gradient(ix, iy), gradient(ix + 1, iy));
            (c, d) = (gradient(ix, iy + 1), gradient(ix + 1, iy + 1));
        }
        let tx = px - ix as f32;
        let wx = ease(tx);
        let top = mix(a[0] * tx + a[1] * ty, b[0] * (tx - 1.0) + b[1] * ty, wx);
        let low = mix(c[0] * tx + c[1] * (ty - 1.0), d[0] * (tx - 1.0) + d[1] * (ty - 1.0), wx);
        let v = mix(top, low, wy) * 1.5;
        *o += amp
            * match kind {
                Kind::Soft => v,
                Kind::Ridged => {
                    let r = 1.0 - v.abs();
                    r * r
                }
                Kind::Billow => v.abs(),
            };
    }
}

/// Every pixel its own number.
pub fn grain(n: usize, seed: u32) -> Field {
    let mut out = Field::new(n);
    rows(n, &mut out.v, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            *o = (hash(x as i32, y as i32, seed) >> 8) as f32 * (1.0 / 16_777_216.0);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_wraps_and_is_even() {
        for kind in [Kind::Soft, Kind::Ridged, Kind::Billow] {
            let f = noise(128, kind, 4, 6, 4, 0.5, 7);
            let mean = f.v.iter().sum::<f32>() / f.v.len() as f32;
            assert!((mean - 0.5).abs() < 0.03, "{mean}");
            // The step over the edge is no bigger than the steps inside.
            let step = |a: usize, b: usize| (0..128).map(|y| (f.v[y * 128 + a] - f.v[y * 128 + b]).abs()).sum::<f32>();
            let inside = (0..127).map(|x| step(x, x + 1)).fold(0.0, f32::max);
            assert!(step(127, 0) <= inside * 1.2);
        }
    }

    #[test]
    fn blur_keeps_the_average_and_wraps() {
        let f = grain(64, 3);
        let b = f.blur(0.05);
        let mean = |f: &Field| f.v.iter().sum::<f32>() / f.v.len() as f32;
        assert!((mean(&f) - mean(&b)).abs() < 1e-3);
        assert!((f.at(0.0, 0.3) - f.at(1.0, 0.3)).abs() < 1e-6);
    }
}
