//! The arithmetic the pictures are made with. Only `+ - * /`, `sqrt` and
//! `floor`, which give the same bits on every computer; the usual `sin` and
//! `powf` come from each system's own library and don't.

pub const TAU: f32 = std::f32::consts::TAU;

pub type Rgb = [f32; 3];

pub fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The smaller of two, rounded off where they are within `k` of each other.
pub fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// 0 below `a`, 1 above `b` (or the other way round), eased between.
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = sat((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}

pub fn fract(x: f32) -> f32 {
    x - x.floor()
}

/// 0 at whole numbers, 1 halfway.
pub fn tri(x: f32) -> f32 {
    1.0 - (fract(x) * 2.0 - 1.0).abs()
}

/// Sine of `turns` whole turns.
pub fn sin_turn(turns: f32) -> f32 {
    // A parabola through the zeros and peaks, then one step closer to a sine.
    let t = fract(turns);
    let x = if t < 0.5 { t * 2.0 } else { t * 2.0 - 1.0 };
    let y = 4.0 * x * (1.0 - x);
    let y = y * (0.775 + 0.225 * y);
    if t < 0.5 { y } else { -y }
}

pub fn cos_turn(turns: f32) -> f32 {
    sin_turn(turns + 0.25)
}

fn log2(x: f32) -> f32 {
    let bits = x.max(1e-12).to_bits();
    let e = ((bits >> 23) & 255) as f32 - 127.0;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    // (within 1e-4 on 1..2)
    e + ((((-0.081_615_81 * m + 0.645_142_4) * m - 2.120_675_3) * m + 4.070_091) * m - 2.512_854)
}

fn exp2(x: f32) -> f32 {
    let x = x.clamp(-60.0, 60.0);
    let i = x.floor();
    let f = x - i;
    let m = ((0.079_202_6 * f + 0.224_338_9) * f + 0.696_458_4) * f + 1.0;
    m * f32::from_bits((((i as i32) + 127) as u32) << 23)
}

pub fn pow(x: f32, e: f32) -> f32 {
    if x <= 0.0 { 0.0 } else { exp2(e * log2(x)) }
}

pub fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = seed
        .wrapping_mul(0x9e37_79b9)
        ^ (x as u32).wrapping_mul(0x85eb_ca6b)
        ^ (y as u32).wrapping_mul(0xc2b2_ae35).rotate_left(13);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// The `k`-th random number, 0 to 1, of something with this hash.
pub fn rnd(h: u32, k: u32) -> f32 {
    (hash(h as i32, k as i32, 0x51ed_270b) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// As `rnd`, from -1 to 1.
pub fn srnd(h: u32, k: u32) -> f32 {
    rnd(h, k) * 2.0 - 1.0
}

// ------------------------------------------------------------------- colors

pub fn rgb(hex: u32) -> Rgb {
    [(hex >> 16) & 255, (hex >> 8) & 255, hex & 255].map(|c| c as f32 / 255.0)
}

pub fn gray(v: f32) -> Rgb {
    [v, v, v]
}

pub fn mix3(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

pub fn mul(c: Rgb, k: f32) -> Rgb {
    c.map(|v| v * k)
}

/// Warmer above 0, cooler below; about as bright either way.
pub fn warm(c: Rgb, k: f32) -> Rgb {
    let k = k * 0.55;
    [c[0] * (1.0 + k), c[1], c[2] * (1.0 - k)]
}

/// The color at `t` along stops in rising order.
pub fn ramp(stops: &[(f32, Rgb)], t: f32) -> Rgb {
    let Some(first) = stops.first() else { return [0.0; 3] };
    if t <= first.0 {
        return first.1;
    }
    for pair in stops.windows(2) {
        if t <= pair[1].0 {
            return mix3(pair[0].1, pair[1].1, (t - pair[0].0) / (pair[1].0 - pair[0].0).max(1e-6));
        }
    }
    stops[stops.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_to_the_real_functions() {
        for i in 0..200 {
            let t = i as f32 / 100.0;
            assert!((sin_turn(t) - (t * TAU).sin()).abs() < 0.002, "sin {t}");
            for e in [0.3, 1.0, 2.2, 6.0] {
                let want = (t + 0.01).powf(e);
                assert!((pow(t + 0.01, e) - want).abs() < 0.012 * want.max(0.05), "pow {t} {e}: {} {want}", pow(t + 0.01, e));
            }
        }
    }
}
