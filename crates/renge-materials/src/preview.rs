//! A lit ball with a material on it, for pickers and contact sheets.

use crate::math::*;
use crate::{Maps, Material};

/// The place on a face seen from the front, `reach` tiles across, lit from
/// above on the left. `ball`: wrapped on a ball (clear around it), else a
/// flat tile. RGBA, `size` square.
pub fn draw(material: &Material, maps: &Maps, size: usize, reach: f32, ball: bool, tint: Rgb) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    let light = {
        let l: [f32; 3] = [-0.5, 0.62, 0.6];
        let k = 1.0 / (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        [l[0] * k, l[1] * k, l[2] * k]
    };
    // Sampled as coarsely as it is shown.
    let step = (reach * maps.size as f32 / size as f32).max(1.0);
    let taps = (step.ceil() as usize).clamp(1, 6);
    let fetch = |u: f32, v: f32| -> ([f32; 3], [f32; 4], f32) {
        let (mut c, mut s, mut g) = ([0.0f32; 3], [0.0f32; 4], 0.0);
        for j in 0..taps {
            for i in 0..taps {
                let off = |k: usize| ((k as f32 + 0.5) / taps as f32 - 0.5) * step;
                let x = (u * maps.size as f32 + off(i)).floor() as i64;
                let y = (v * maps.size as f32 + off(j)).floor() as i64;
                let at = y.rem_euclid(maps.size as i64) as usize * maps.size + x.rem_euclid(maps.size as i64) as usize;
                let p = maps.color[at].map(|b| b as f32 / 255.0);
                for k in 0..3 {
                    let t = p[k] * mix(1.0, pow(tint[k], 0.5), p[3]);
                    c[k] += t * t;
                }
                let q = maps.surface[at].map(|b| b as f32 / 255.0);
                for k in 0..4 {
                    s[k] += q[k];
                }
                g += maps.glow[at] as f32 / 255.0;
            }
        }
        let k = 1.0 / (taps * taps) as f32;
        (c.map(|v| v * k), s.map(|v| v * k), g * k)
    };
    for y in 0..size {
        for x in 0..size {
            let px = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let py = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let r2 = (px * px + py * py) / (0.96 * 0.96);
            let (mut n, u, v, alpha) = if ball {
                if r2 >= 1.03 {
                    continue;
                }
                let z = (1.0 - r2).max(0.0).sqrt();
                let (nx, ny) = (px / 0.96, -py / 0.96);
                // Around the ball, not through it: the picture turns away at the rim.
                let wrap = 1.0 / (0.55 + 0.45 * z);
                ([nx, ny, z.max(0.02)], 0.5 + px * wrap * 0.5 * reach, 0.5 + py * wrap * 0.5 * reach, smooth(1.03, 0.97, r2))
            } else {
                ([0.0, 0.0, 1.0], 0.5 + px * 0.5 * reach, 0.5 + py * 0.5 * reach, 1.0)
            };
            let (color, s, glow) = fetch(u, v);
            let (tx, ty) = ((s[0] * 2.0 - 1.0) * 1.1, (s[1] * 2.0 - 1.0) * 1.1);
            let k = n[2];
            // Bent by the picture's own slope, in the frame of the face.
            n = [n[0] + tx * (1.0 - n[0] * n[0] * 0.5), n[1] + ty * (1.0 - n[1] * n[1] * 0.5), k - (tx * n[0] + ty * n[1])];
            let l = 1.0 / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            n = [n[0] * l, n[1] * l, n[2] * l];
            let ndl = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
            let h = {
                let v = [light[0], light[1], light[2] + 1.0];
                let k = 1.0 / (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                [v[0] * k, v[1] * k, v[2] * k]
            };
            let ndh = (n[0] * h[0] + n[1] * h[1] + n[2] * h[2]).max(0.0);
            let (rough, metal) = (s[2].max(0.06), s[3]);
            let a = rough * rough;
            let d = a * a / (3.1416 * pow(ndh * ndh * (a * a - 1.0) + 1.0, 2.0).max(1e-4));
            let rim = pow(1.0 - sat(n[2]), 5.0);
            // Sky above, ground below, blurred by how rough it is.
            let up = n[1] * 2.0 * n[2];
            let sky = mix(mix(0.28, 0.95, smooth(-0.25 - rough, 0.25 + rough, up)), 0.55, rough * 0.6);
            let mut lit = [0.0f32; 3];
            for k in 0..3 {
                let f0 = mix(0.04, color[k], metal);
                let f = f0 + (1.0 - f0) * rim * (1.0 - rough * 0.8);
                let diffuse = color[k] * (1.0 - metal) * (ndl * 0.95 + 0.34 + n[1] * 0.08);
                lit[k] = diffuse + f * (sky * 0.9 + (d * ndl * 0.32).min(4.0)) + glow * material.glow[k] * 0.5;
            }
            let o = (y * size + x) * 4;
            for k in 0..3 {
                let v = lit[k];
                out[o + k] = (pow(v / (1.0 + v * 0.18), 1.0 / 2.2).min(1.0) * 255.0) as u8;
            }
            out[o + 3] = (alpha * 255.0) as u8;
        }
    }
    out
}
