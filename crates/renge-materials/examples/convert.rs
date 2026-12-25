//! Makes the pictures in `materials/` out of public-domain ones:
//! `convert DOWNLOADS OUT [name …]`.
//!
//! DOWNLOADS has a folder for each of `materials/sources.txt`, with the maps
//! ambientCG and Poly Haven offer in 1K, named Color.jpg, NormalGL.jpg,
//! Roughness.jpg, Metalness.jpg, Displacement.jpg, AmbientOcclusion.jpg and
//! Emission.jpg. What comes out is told in docs/MATERIALS.md. The averages it
//! prints go into base.rs and extra.rs.

use std::path::Path;

use image::imageops::FilterType;
use image::{ImageBuffer, Rgb};
use renge_materials::field::Field;
use renge_materials::{all, Material, Set};

const SIZE: u32 = 1024;
const MASK: u32 = 512;
const QUALITY: u8 = 86;
/// How smooth a lawn may get: a photo of one says wet, and a hill of it glares.
const GRASS_ROUGHNESS: f32 = 0.6;

type Picture = Vec<[f32; 3]>;

/// One map, 0 to 1. A half high or half wide one is laid twice.
fn read(dir: &Path, name: &str, size: u32) -> Option<Picture> {
    let from = image::open(dir.join(format!("{name}.jpg"))).ok()?.to_rgb32f();
    let (w, h) = from.dimensions();
    let (wide, high) = if h * 2 == w { (w, w) } else if w * 2 == h { (h, h) } else { (w, h) };
    let square = ImageBuffer::from_fn(wide, high, |x, y| *from.get_pixel(x % w, y % h));
    let filter = if wide < size { FilterType::CatmullRom } else { FilterType::Triangle };
    let out = if (wide, high) == (size, size) { square } else { image::imageops::resize(&square, size, size, filter) };
    Some(out.pixels().map(|p| p.0.map(|v| v.clamp(0.0, 1.0))).collect())
}

/// The average the way the renderer takes it (squared).
fn average(p: &Picture) -> [f32; 3] {
    [0, 1, 2].map(|c| (p.iter().map(|v| v[c] as f64 * v[c] as f64).sum::<f64>() / p.len() as f64).sqrt().max(1e-3) as f32)
}

fn percentile(values: impl Iterator<Item = f32>, part: f32) -> f32 {
    let mut v: Vec<f32> = values.collect();
    let at = ((v.len() - 1) as f32 * part) as usize;
    *v.select_nth_unstable_by(at, f32::total_cmp).1
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Brought to an average. Contrast goes down where it would pass white.
fn to_average(p: &mut Picture, want: [f32; 3]) {
    let now = average(p);
    p.iter_mut().for_each(|v| [0, 1, 2].into_iter().for_each(|c| v[c] = v[c].max(1e-3) / now[c]));
    let top = percentile(p.iter().map(|v| (v[0] + v[1] + v[2]) / 3.0), 0.99).ln().max(1e-3);
    let room = -want.iter().fold(0.0f32, |a, b| a.max(*b)).ln();
    let contrast = (room / top).clamp(0.3, 1.0);
    p.iter_mut().for_each(|v| [0, 1, 2].into_iter().for_each(|c| v[c] = v[c].powf(contrast) * want[c]));
    for _ in 0..12 {
        p.iter_mut().for_each(|v| *v = v.map(|x| x.min(1.0)));
        let now = average(p);
        p.iter_mut().for_each(|v| [0, 1, 2].into_iter().for_each(|c| v[c] *= want[c] / now[c]));
    }
    p.iter_mut().for_each(|v| *v = v.map(|x| x.min(1.0)));
}

fn save(file: &Path, size: u32, p: &Picture) {
    let picture = ImageBuffer::from_fn(size, size, |x, y| Rgb(p[(y * size + x) as usize].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)));
    let mut bytes = Vec::new();
    let done = picture.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, QUALITY));
    done.map_err(|e| e.to_string()).and_then(|()| std::fs::write(file, bytes).map_err(|e| e.to_string())).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
}

fn convert(m: &Material, from: &Path, to: &Path) {
    let must = |name: &str, size| read(from, name, size).unwrap_or_else(|| panic!("{}: no {name}.jpg", from.display()));
    let mut color = must("Color", SIZE);
    // (rust and brick, against bare metal and mortar)
    let red: Vec<f32> = color.iter().map(|v| (v[0] - v[2]) / v[0].max(v[1]).max(v[2]).max(0.05)).collect();
    if let Some(shade) = read(from, "AmbientOcclusion", SIZE) {
        color.iter_mut().zip(&shade).for_each(|(v, s)| *v = v.map(|x| x * (0.7 + 0.3 * s[0])));
    }
    if m.set == Set::Standard {
        // Nearly gray, for the part's Color to decide.
        let keep = match m.key {
            "corroded-metal" => 1.0,
            "brick" => 0.6,
            "cracked-lava" => 0.25,
            _ => 0.45,
        };
        for v in &mut color {
            let gray = (v[0] + v[1] + v[2]) / 3.0;
            *v = v.map(|x| gray + (x - gray) * keep);
        }
    }
    // The ready-made ones keep the color of the photo, but for these.
    let own = m.set != Set::Standard && !["gold", "wet-stone", "knitted-wool", "quilted-leather", "crackled-ceramic"].contains(&m.key);
    if !own {
        to_average(&mut color, m.average.map(|v| v as f32 / 255.0));
    }
    let glow: Option<Vec<f32>> = read(from, "Emission", SIZE).map(|p| {
        let light = || p.iter().map(|v| v[0].max(v[1]).max(v[2]));
        let top = percentile(light(), 0.995).max(1e-3);
        light().map(|v| (v / top).min(1.0).powf(1.5)).collect()
    });
    let height = read(from, "Displacement", MASK).map(|p| {
        let (low, high) = (percentile(p.iter().map(|v| v[0]), 0.005), percentile(p.iter().map(|v| v[0]), 0.995));
        Field { n: MASK as usize, v: p.iter().map(|v| ((v[0] - low) / (high - low).max(1e-3)).clamp(0.0, 1.0)).collect() }
    });
    let shade = read(from, "AmbientOcclusion", SIZE).unwrap_or_else(|| {
        // Not offered: what lies below its surroundings gets less light.
        let height = height.as_ref().unwrap_or_else(|| panic!("{}: no Displacement.jpg", from.display()));
        let (near, far) = (height.blur(0.01), height.blur(0.05));
        let deep = (m.relief * 40.0).clamp(0.4, 4.0);
        let small = ImageBuffer::from_fn(MASK, MASK, |x, y| {
            let i = (y * MASK + x) as usize;
            Rgb([1.0 / (1.0 + ((near.v[i] - height.v[i]).max(0.0) + (far.v[i] - height.v[i]).max(0.0)) * deep); 3])
        });
        image::imageops::resize(&small, SIZE, SIZE, FilterType::Triangle).pixels().map(|p| p.0).collect()
    });
    if let (Set::Standard, Some(glow)) = (m.set, &glow) {
        // What glows has its own color, also where the glow isn't drawn.
        let lava = read(from, "Emission", SIZE).unwrap_or_default();
        for ((v, own), g) in color.iter_mut().zip(&lava).zip(glow) {
            let t = smooth(0.05, 0.4, *g);
            [0, 1, 2].into_iter().for_each(|c| v[c] += (own[c] - v[c]) * t);
        }
    }
    let mix: Picture = (0..color.len())
        .map(|i| {
            let tint = match m.key {
                "corroded-metal" => 1.0 - 0.7 * smooth(0.15, 0.5, red[i]),
                "brick" => 0.35 + 0.65 * smooth(0.12, 0.35, red[i]),
                "grass-side" => 0.5,
                _ => 1.0,
            };
            let glow = glow.as_ref().map_or(0.0, |g| g[i]);
            [tint * (1.0 - smooth(0.05, 0.4, glow)), glow, shade[i][0]]
        })
        .collect();
    let metal = read(from, "Metalness", MASK);
    let mut roughness = must("Roughness", MASK);
    if ["grass", "leafy-grass", "stylized-grass"].contains(&m.key) {
        roughness.iter_mut().for_each(|r| r[0] = GRASS_ROUGHNESS + (1.0 - GRASS_ROUGHNESS) * r[0]);
    }
    let mask: Picture = roughness
        .iter()
        .enumerate()
        .map(|(i, r)| {
            [r[0], metal.as_ref().map_or(0.0, |p| p[i][0]), height.as_ref().map_or(0.5, |h| h.v[i])]
        })
        .collect();
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{}: {e}", to.display()));
    save(&to.join("color.jpg"), SIZE, &color);
    save(&to.join("normal.jpg"), SIZE, &must("NormalGL", SIZE));
    save(&to.join("mask.jpg"), MASK, &mask);
    save(&to.join("mix.jpg"), SIZE, &mix);
    let [r, g, b] = average(&color).map(|v| (v * 255.0 + 0.5) as u8);
    println!("{:20} 0x{r:02x}{g:02x}{b:02x}", m.key);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, keys @ ..] = &args[..] else { panic!("convert DOWNLOADS OUT [name …]") };
    let (from, to) = (Path::new(from), Path::new(to));
    let list = std::fs::read_to_string(to.join("sources.txt")).expect("sources.txt");
    let jobs: Vec<(&Material, &str)> = list
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(key, _)| keys.is_empty() || keys.iter().any(|k| k == key))
        .map(|(key, source)| (all().find(|m| m.key == key).unwrap_or_else(|| panic!("no material {key}")), source.trim()))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some((m, source)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    convert(m, &from.join(source.rsplit('/').next().unwrap_or(source)), &to.join(m.key));
                }
            });
        }
    });
}
