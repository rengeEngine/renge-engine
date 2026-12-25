//! The engine's own legacy surfaces: the atlas `Renderer::set_studs` takes
//! when there is no other (four bands of 2 x 8 studs: studs, weld, inlet,
//! universal). Every shape stays inside its stud, whose rim is level, so the
//! bands tile and don't run into each other; smooth plastic reads the level
//! corner of the last one.
use renge_core::mech::{STUD_BAKED_LIGHT, STUD_EDGE, STUD_HEIGHT, STUD_PIXELS, STUD_RADIUS, STUD_SHADE};
use renge_core::texture::Rgba;

/// A band's height at `x`, `y` studs from the middle of a stud, 0 to 1
/// (below the surface: negative).
fn height(band: u32, x: f32, y: f32) -> f32 {
    // (1 inside `at`, 0 from STUD_EDGE outside it, smooth between)
    let step = |d: f32, at: f32| {
        let t = ((at + STUD_EDGE - d) / STUD_EDGE).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let r = x.hypot(y);
    match band {
        0 => step(r, STUD_RADIUS),
        // a cross
        1 => {
            let (a, b) = (((x + y) / 2f32.sqrt()).abs(), ((x - y) / 2f32.sqrt()).abs());
            step(a.min(b).max(a.max(b) - STUD_RADIUS + STUD_EDGE), STUD_EDGE)
        }
        2 => -step(r, STUD_RADIUS),
        // a ring
        _ => step((r - STUD_RADIUS + STUD_EDGE).abs(), STUD_EDGE * 0.5),
    }
}

/// R: shade, G and B: the normal's x and y, A: shade and light in one, for
/// where normals aren't drawn (`surface_sample` in shaders/scene).
pub fn atlas() -> Rgba {
    let n = STUD_PIXELS;
    let (width, tall) = (2 * n, 8 * n);
    let mut pixels = Vec::with_capacity((width * tall * 16) as usize);
    let byte = |v: f32| (v * 128.0).round().clamp(0.0, 255.0) as u8;
    let d = 0.5 / n as f32;
    for band in 0..4 {
        let stud: Vec<[u8; 4]> = (0..n * n)
            .map(|i| {
                let at = |v: u32| (v as f32 + 0.5) / n as f32 - 0.5;
                let (x, y) = (at(i % n), at(i / n));
                let slope = |a: f32, b: f32| (a - b) * STUD_HEIGHT / (2.0 * d);
                let sx = slope(height(band, x + d, y), height(band, x - d, y));
                let sy = slope(height(band, x, y + d), height(band, x, y - d));
                let up = 1.0 / (1.0 + sx * sx + sy * sy).sqrt();
                let shade = 1.0 - STUD_SHADE * (1.0 - up);
                let light = shade + STUD_BAKED_LIGHT * (sx + sy) * up;
                // (the shader squares both)
                [byte(shade.sqrt()), byte(1.0 - sx * up), byte(1.0 + sy * up), byte(light.max(0.0).sqrt())]
            })
            .collect();
        for y in 0..tall {
            for x in 0..width {
                pixels.extend_from_slice(&stud[((y % n) * n + x % n) as usize]);
            }
        }
    }
    Rgba { width, height: tall * 4, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_differ_and_meet_level() {
        let a = atlas();
        assert_eq!((a.width, a.height, a.pixels.len()), (128, 2048, 128 * 2048 * 4));
        let at = |band: u32, x: u32, y: u32| {
            let i = (((band * 512 + y) * a.width + x) * 4) as usize;
            [a.pixels[i], a.pixels[i + 1], a.pixels[i + 2], a.pixels[i + 3]]
        };
        for band in 0..4 {
            for k in 0..64 {
                assert_eq!(at(band, k, 0), [128; 4], "band {band}, rim at {k}");
                assert_eq!(at(band, 0, k), [128; 4], "band {band}, rim at {k}");
            }
            assert!((0..64 * 64).any(|i| at(band, i % 64, i / 64) != [128; 4]), "band {band} is flat");
        }
        // A stud's left side faces left (-x); an inlet's leans the other way.
        let side = (0..32).find(|&x| at(0, x, 32) != [128; 4]).unwrap() + 2;
        assert!(at(0, side, 32)[1] < 120 && at(2, side, 32)[1] > 136);
    }
}
