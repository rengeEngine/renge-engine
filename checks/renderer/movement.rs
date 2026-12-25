//! Checks the movement data (crates/renge-render/src/motion.rs) against real
//! frames: each frame is compared with the one before it, moved by what the
//! data says. Needs nothing but the compiler:
//!
//!     rustc -O -o movement checks/renderer/movement.rs
//!     RENGE_MOTION=frames:FOLDER,FIRST,COUNT renge-player ... --fixed-dt 0.016667
//!     ./movement FOLDER picture.bmp
//!
//! In the picture gray fits, blue wasn't to be seen in the frame before, and
//! red doesn't fit: what remains there should be reflections, glow and
//! shadows, which don't move with the surface they are on.

use std::{env, fs};

const NEAR: f32 = 0.1;
/// A colour (0 to 255) further off than this is a pixel that doesn't fit.
const BAD: f32 = 12.0;

struct Frame {
    rgb: Vec<[f32; 3]>,
    /// In pixels, to where it was.
    by: Vec<[f32; 2]>,
    away: Vec<f32>,
}

fn half(b: u16) -> f32 {
    let (sign, exp, frac) = (b >> 15, (b >> 10) & 31, b & 1023);
    let v = match exp {
        0 => frac as f32 * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1024 + frac) as f32 * 2f32.powi(exp as i32 - 25),
    };
    if sign == 1 { -v } else { v }
}

fn load(folder: &str, n: usize, w: usize, h: usize) -> Option<Frame> {
    let read = |kind: &str| fs::read(format!("{folder}/{n}.{kind}")).ok();
    let half_at = |p: &[u8], at: usize| half(u16::from_le_bytes([p[at], p[at + 1]]));
    Some(Frame {
        rgb: read("rgba")?.chunks_exact(4).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect(),
        by: read("motion")?.chunks_exact(4).map(|p| [half_at(p, 0) * w as f32, half_at(p, 2) * h as f32]).collect(),
        away: read("depth")?.chunks_exact(4).map(|p| (NEAR / f32::from_le_bytes([p[0], p[1], p[2], p[3]]).max(1e-6)).min(5000.0)).collect(),
    })
}

/// How far `c` is outside the colours at `places` (an edge may be any of them).
fn off(c: [f32; 3], rgb: &[[f32; 3]], places: [usize; 4]) -> f32 {
    (0..3).fold(0.0, |worst: f32, k| {
        let lo = places.iter().fold(255f32, |a, p| a.min(rgb[*p][k]));
        let hi = places.iter().fold(0f32, |a, p| a.max(rgb[*p][k]));
        worst.max(lo - c[k]).max(c[k] - hi)
    })
}

fn save(path: &str, img: &[[u8; 3]], w: usize, h: usize) {
    let row = (w * 3).div_ceil(4) * 4;
    let mut f = b"BM".to_vec();
    for n in [(54 + row * h) as u32, 0, 54, 40, w as u32, h as u32, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
        f.extend(n.to_le_bytes());
    }
    for y in (0..h).rev() {
        let start = f.len();
        img[y * w..(y + 1) * w].iter().for_each(|[r, g, b]| f.extend([*b, *g, *r]));
        f.resize(start + row, 0);
    }
    fs::write(path, f).expect("can't write the picture");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let [_, folder, out] = &args[..] else { return eprintln!("movement FOLDER picture.bmp") };
    let size = fs::read_to_string(format!("{folder}/size.txt")).expect("no size.txt: nothing was recorded there");
    let size: Vec<usize> = size.split_whitespace().map(|n| n.parse().unwrap()).collect();
    let (w, h) = (size[0], size[1]);
    let mut last = load(folder, 0, w, h).expect("no first frame");
    let mut n = 1;
    println!("frame   moving  furthest  new to view    off: unmoved  moved   don't fit: unmoved  moved");
    while let Some(now) = load(folder, n, w, h) {
        let mut img = vec![[0u8; 3]; w * h];
        let (mut moving, mut far, mut new, mut seen) = (0, 0f32, 0, 0);
        let (mut off_still, mut off_moved, mut bad_still, mut bad_moved) = (0f64, 0f64, 0, 0);
        for i in (1..h - 1).flat_map(|y| (1..w - 1).map(move |x| y * w + x)) {
            let [dx, dy] = now.by[i];
            let (x, y) = ((i % w) as f32 + dx, (i / w) as f32 + dy);
            let four = |at: usize| [at, at + 1, at + w, at + w + 1];
            let inside = x >= 0.0 && y >= 0.0 && x < (w - 2) as f32 && y < (h - 2) as f32;
            let was = four(if inside { y as usize * w + x as usize } else { 0 });
            // (the camera itself goes a stud or so in a frame)
            let same = |p: usize| (last.away[p] - now.away[i]).abs() <= 0.06 * now.away[i].max(last.away[p]) + 2.0;
            if !inside || !was.iter().any(|p| same(*p)) {
                new += 1;
                img[i] = [0, 0, 120];
                continue;
            }
            let length = dx.hypot(dy);
            moving += usize::from(length > 0.5);
            far = far.max(length);
            let (a, b) = (off(now.rgb[i], &last.rgb, four(i)), off(now.rgb[i], &last.rgb, was));
            seen += 1;
            off_still += f64::from(a);
            off_moved += f64::from(b);
            bad_still += usize::from(a > BAD);
            bad_moved += usize::from(b > BAD);
            let gray = (now.rgb[i][0] * 0.25 + 20.0) as u8;
            img[i] = [gray.max((b * 6.0).min(255.0) as u8), gray, gray];
        }
        let share = |k: usize, of: usize| k as f64 / of.max(1) as f64 * 100.0;
        println!(
            "{n:5}  {:6.1}%  {far:6.1}px  {:10.2}%  {:15.3}  {:5.3}  {:18.2}%  {:4.2}%",
            share(moving, w * h), share(new, w * h), off_still / seen.max(1) as f64, off_moved / seen.max(1) as f64, share(bad_still, seen), share(bad_moved, seen),
        );
        save(out, &img, w, h);
        last = now;
        n += 1;
    }
}
