//! What the Assets panel shows of a file: its picture, and for the one picked
//! what is needed to turn it round, play it or hear it. Files are read on a
//! thread of their own.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use egui::{Color32, ColorImage};
use glam::{Quat, Vec2, Vec3};
use rbx_dom_weak::types::Variant;
use rbx_dom_weak::{ustr, Instance, WeakDom};
use renge_core::asset_folder::{self, Kind, Made, Settings};
use renge_core::pose::{self, Clip};
use renge_core::texture::{self, Rgba};
use renge_core::{assets, character, custom_assets, doc, math::Xform, mech, mesh};

/// How wide a tile's picture is drawn, in pixels.
pub const SMALL: usize = 160;
/// The same for the file picked.
pub const LARGE: usize = 360;
/// Models of more triangles than this stand still.
pub const TURNABLE: usize = 150_000;

#[derive(Clone, Copy)]
pub struct Triangle {
    corners: [Vec3; 3],
    color: [f32; 3],
    /// Which picture of the solid is on it, and where.
    picture: Option<(usize, [Vec2; 3])>,
}

/// Something solid to draw: a middle, how far it reaches and what it is of.
pub struct Solid {
    middle: Vec3,
    reach: f32,
    triangles: Vec<Triangle>,
    pictures: Vec<Rgba>,
}

impl Solid {
    pub fn count(&self) -> usize {
        self.triangles.len()
    }
}

/// All that is known of a file once it is read.
#[derive(Default)]
pub struct Look {
    pub image: Option<ColorImage>,
    pub solid: Option<Solid>,
    pub clips: Vec<(String, Clip)>,
    pub sound: Option<Arc<Vec<u8>>>,
    /// A line about it: "1024 × 1024", "3 parts, 5,210 triangles".
    pub about: String,
}

/// From where things are looked at, turned by `yaw`.
fn view(yaw: f32) -> Quat {
    Quat::from_rotation_x(0.35) * Quat::from_rotation_y(yaw)
}

/// A usual turn: a corner towards you.
pub const YAW: f32 = -0.55;

/// Draws `solid` as seen from `yaw`, `n` pixels square.
pub fn draw(solid: &Solid, yaw: f32, n: usize) -> ColorImage {
    let mut out = ColorImage::filled([n, n], Color32::TRANSPARENT);
    let mut depth = vec![f32::NEG_INFINITY; n * n];
    let turn = view(yaw);
    let scale = 0.47 * n as f32 / solid.reach.max(1e-6);
    let light = Vec3::new(-0.45, 0.7, 0.55).normalize();
    let half = 0.5 * n as f32;
    let place = |p: Vec3| {
        let p = turn * (p - solid.middle) * scale;
        Vec3::new(half + p.x, half - p.y, p.z)
    };
    for t in &solid.triangles {
        let [a, b, c] = t.corners.map(place);
        let (ab, ac) = (b - a, c - a);
        let cross = ab.cross(ac);
        if !cross.is_finite() || cross.z.abs() < 1e-5 {
            continue;
        }
        let normal = cross.normalize() * cross.z.signum();
        let bright = (0.45 + 0.6 * Vec3::new(normal.x, -normal.y, normal.z).dot(light)).clamp(0.22, 1.08);
        let lit = |color: [f32; 3]| {
            let [r, g, b] = color.map(|v| (v * bright * 255.0).clamp(0.0, 255.0) as u8);
            Color32::from_rgb(r, g, b)
        };
        let plain = lit(t.color);
        let (lo, hi) = (a.min(b).min(c).max(Vec3::ZERO), a.max(b).max(c).ceil().max(Vec3::ZERO));
        for y in lo.y as usize..(hi.y as usize).min(n) {
            for x in lo.x as usize..(hi.x as usize).min(n) {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                let u = p.perp_dot(ac.truncate()) / cross.z;
                let v = ab.truncate().perp_dot(p) / cross.z;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let z = a.z + u * ab.z + v * ac.z;
                let i = y * n + x;
                if z > depth[i] {
                    depth[i] = z;
                    out.pixels[i] = match t.picture {
                        Some((n, at)) => lit(sample(&solid.pictures[n], at[0] + (at[1] - at[0]) * u + (at[2] - at[0]) * v)),
                        None => plain,
                    };
                }
            }
        }
    }
    out
}

/// The player `t` seconds into a clip.
pub fn posed(clip: &Clip, t: f32) -> Solid {
    player(&clip.pose(t))
}

/// The player with its bones like this.
pub fn player(pose: &[Xform]) -> Solid {
    let color = mech::PLAYER_COLOR.map(|c| c as f32 / 255.0);
    let corners = pose::skinned(pose);
    let triangles = corners.chunks_exact(3).map(|c| Triangle { corners: [c[0], c[1], c[2]], color, picture: None }).collect();
    Solid { middle: Vec3::new(0.0, 2.7, 0.0), reach: 3.2, triangles, pictures: Vec::new() }
}

/// The player faces away from where models are looked at.
pub const PLAYER_YAW: f32 = std::f32::consts::PI - 0.6;

fn vector(i: &Instance, key: &str) -> Option<Vec3> {
    match i.properties.get(&ustr(key))? {
        Variant::Vector3(v) => Some(Vec3::new(v.x, v.y, v.z)),
        _ => None,
    }
}

fn imported(i: &Instance, keys: &[&str]) -> Option<Arc<Vec<u8>>> {
    keys.iter().find_map(|k| assets::generated(custom_assets::import_uri(i.properties.get(&ustr(k))?)?))
}

fn sample(picture: &Rgba, uv: Vec2) -> [f32; 3] {
    let at = |v: f32, n: u32| ((v.rem_euclid(1.0) * n as f32) as u32).min(n.saturating_sub(1));
    let i = ((at(uv.y, picture.height) * picture.width + at(uv.x, picture.width)) * 4) as usize;
    let p = picture.pixels.get(i..i + 3).unwrap_or(&[200; 3]);
    [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]
}

const CUBE: [[usize; 3]; 12] = [
    [0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5], [0, 4, 5], [0, 5, 1],
    [2, 3, 7], [2, 7, 6], [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3],
];

/// Every part of a model, and how many there are.
fn solid(dom: &WeakDom) -> (Option<Solid>, usize) {
    let (mut triangles, mut pictures) = (Vec::new(), Vec::new());
    let mut parts = 0;
    for i in dom.descendants().filter(|i| doc::is_a(&i.class, "BasePart")) {
        if matches!(i.properties.get(&ustr("Transparency")), Some(Variant::Float32(t)) if *t >= 0.99) {
            continue;
        }
        parts += 1;
        let size = vector(i, "Size").unwrap_or(Vec3::ONE);
        let at = match i.properties.get(&ustr("CFrame")) {
            Some(Variant::CFrame(c)) => Xform::from_cframe(c),
            _ => Xform { pos: Vec3::ZERO, rot: glam::Mat3::IDENTITY },
        };
        let color = match i.properties.get(&ustr("Color")) {
            Some(Variant::Color3uint8(c)) => [c.r, c.g, c.b].map(|v| v as f32 / 255.0),
            Some(Variant::Color3(c)) => [c.r, c.g, c.b],
            _ => [0.64, 0.64, 0.65],
        };
        let Some(m) = imported(i, &["MeshId", "MeshContent"]).and_then(|b| mesh::parse(&b).ok()) else {
            let corner = |n: usize| Vec3::new((n & 1) as f32 - 0.5, (n >> 1 & 1) as f32 - 0.5, (n >> 2 & 1) as f32 - 0.5);
            triangles.extend(CUBE.map(|t| Triangle { corners: t.map(|n| at.pos + at.rot * (corner(n) * size)), color, picture: None }));
            continue;
        };
        let picture = imported(i, &["TextureID", "TextureContent"])
            .or_else(|| {
                let inside = i.children().iter().filter_map(|c| dom.get_by_ref(*c));
                inside.filter(|c| c.class == "SurfaceAppearance").find_map(|c| imported(c, &["ColorMap", "ColorMapContent"]))
            })
            .and_then(|b| texture::decode(&b).ok())
            .map(|p| {
                pictures.push(p);
                pictures.len() - 1
            });
        let middle = (m.min + m.max) * 0.5;
        let grow = size / (m.max - m.min).max(Vec3::splat(1e-4));
        for (n, c) in m.positions.chunks_exact(3).enumerate() {
            let color = match m.colors.get(n * 3) {
                Some(v) if v.w > 0.0 => [color[0] * v.x, color[1] * v.y, color[2] * v.z],
                _ => color,
            };
            let on = m.uvs.get(n * 3..n * 3 + 3).map(|uv| [uv[0], uv[1], uv[2]]);
            let corners = [c[0], c[1], c[2]].map(|p| at.pos + at.rot * ((p - middle) * grow));
            triangles.push(Triangle { corners, color, picture: picture.zip(on) });
        }
    }
    let corners = || triangles.iter().flat_map(|t| t.corners).filter(|p| p.is_finite());
    let (lo, hi) = corners().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    if !lo.is_finite() || !hi.is_finite() {
        return (None, parts);
    }
    let middle = (lo + hi) * 0.5;
    let reach = corners().map(|p| p.distance(middle)).fold(1e-3, f32::max);
    (Some(Solid { middle, reach, triangles, pictures }), parts)
}

/// A ball of a material's colour.
fn ball(picture: &Rgba, n: usize) -> ColorImage {
    let mut out = ColorImage::filled([n, n], Color32::TRANSPARENT);
    let light = Vec3::new(-0.45, 0.7, 0.55).normalize();
    for y in 0..n {
        for x in 0..n {
            let at = (Vec2::new(x as f32, y as f32) + 0.5) / n as f32 * 2.0 - 1.0;
            let at = Vec2::new(at.x, -at.y) / 0.94;
            let z = 1.0 - at.length_squared();
            if z <= 0.0 {
                continue;
            }
            let normal = Vec3::new(at.x, at.y, z.sqrt());
            let uv = Vec2::new(normal.x.atan2(normal.z) / std::f32::consts::PI, -normal.y.asin() / std::f32::consts::PI);
            let bright = 0.3 + 0.8 * normal.dot(light).max(0.0);
            let [r, g, b] = sample(picture, uv * 1.5).map(|v| (v * bright * 255.0).min(255.0) as u8);
            out.pixels[y * n + x] = Color32::from_rgb(r, g, b);
        }
    }
    out
}

fn small(picture: Rgba, n: usize) -> Option<ColorImage> {
    let raw = image::RgbaImage::from_raw(picture.width, picture.height, picture.pixels)?;
    let raw = image::DynamicImage::ImageRgba8(raw);
    let raw = if raw.width().max(raw.height()) as usize > n { raw.thumbnail(n as u32, n as u32) } else { raw }.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([raw.width() as usize, raw.height() as usize], &raw))
}

fn clips(made: &[Made]) -> Vec<(String, Clip)> {
    made.iter().filter_map(|m| Some((m.name.clone(), Clip::read(&assets::generated(&m.uri)?)?))).collect()
}

/// "12345" as "12,345".
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn some(n: usize, what: &str) -> String {
    format!("{} {what}{}", count(n), if n == 1 { "" } else { "s" })
}

/// The clip of a file to show first: packs often start with the skeleton at
/// rest.
pub fn first(clips: &[(String, Clip)]) -> usize {
    let rest = |name: &str| name.to_ascii_lowercase().replace(['-', '_', ' '], "").ends_with("tpose");
    clips.iter().position(|c| !rest(&c.0)).unwrap_or(0)
}

pub fn about_clip(clip: &Clip) -> String {
    format!("{:.2} seconds{}", clip.seconds, if clip.looped { ", loops" } else { "" })
}

/// Reads a file of the folder, or a built-in animation.
pub fn read(folder: &std::path::Path, path: &str, settings: &Settings, n: usize) -> Look {
    let mut look = Look::default();
    let of_clips = |look: &mut Look| {
        if let Some((_, clip)) = look.clips.get(first(&look.clips)) {
            // (a third in, most animations look like themselves)
            look.image = Some(draw(&posed(clip, clip.seconds * 0.35), PLAYER_YAW, n));
            look.about = about_clip(clip);
        }
    };
    if path.starts_with(character::ANIMATIONS) {
        if let Some(clip) = character::bytes(path).and_then(|b| Clip::read(&b)) {
            look.clips.push((path[character::ANIMATIONS.len()..].to_string(), clip));
        }
        of_clips(&mut look);
        return look;
    }
    let Ok(import) = asset_folder::import(folder, path, settings) else { return look };
    match import.entry.kind {
        Kind::Animation => {
            look.clips = clips(&import.entry.made);
            of_clips(&mut look);
            if import.entry.made.len() > 1 {
                look.about = some(import.entry.made.len(), "animation");
            } else if look.clips.is_empty() && import.entry.error.is_none() {
                look.about = "Moves something other than the player".into();
            }
        }
        Kind::Model => {
            let (solid, parts) = solid(&import.dom);
            if let Some(solid) = solid {
                look.image = Some(draw(&solid, YAW, n));
                look.about = format!("{}, {}", some(parts, "part"), some(solid.triangles.len(), "triangle"));
                look.solid = Some(solid);
            }
        }
        Kind::Material => {
            let material = import.dom.descendants().find(|i| i.class == "MaterialVariant");
            let picture = material.and_then(|m| imported(m, &["ColorMap"])).and_then(|b| texture::decode(&b).ok());
            look.image = picture.map(|p| ball(&p, n));
            let maps = custom_assets::MATERIAL_MAPS.iter().zip(["colour", "bumps", "roughness", "metalness"]);
            let has: Vec<&str> = maps
                .filter(|((key, _), _)| material.is_some_and(|m| m.properties.contains_key(&ustr(key))))
                .map(|(_, name)| name)
                .collect();
            look.about = format!("Has {}", has.join(", "));
        }
        Kind::Picture => {
            if let Ok(bytes) = std::fs::read(folder.join(path)) {
                if let Ok((picture, [w, h])) = texture::decode_with_orig_size(&bytes) {
                    look.about = format!("{w} × {h} pixels");
                    look.image = small(picture, n);
                }
            }
        }
        Kind::Sound => {
            if let Ok(bytes) = std::fs::read(folder.join(path)) {
                let long = renge_engine::audio::Audio::length(&bytes);
                look.about = long.map_or_else(String::new, |s| format!("{}:{:04.1}", s as u64 / 60, s % 60.0));
                look.sound = Some(Arc::new(bytes));
            }
        }
    }
    look
}

/// A file to read, under the key its picture is kept by.
pub struct Wanted {
    pub folder: PathBuf,
    pub path: String,
    pub settings: Settings,
    pub key: String,
    /// All of it, for the file picked, or its picture alone.
    pub whole: bool,
}

pub struct Reader {
    ask: Sender<Wanted>,
    done: Receiver<(Wanted, Look)>,
}

impl Reader {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (ask, asked) = channel::<Wanted>();
        let (tell, done) = channel();
        let _ = std::thread::Builder::new().name("asset-pictures".into()).spawn(move || {
            let mut waiting: Vec<Wanted> = Vec::new();
            loop {
                if waiting.is_empty() {
                    match asked.recv() {
                        Ok(w) => waiting.push(w),
                        Err(_) => return,
                    }
                }
                waiting.extend(asked.try_iter());
                // The file picked before pictures of the others.
                let next = waiting.iter().rposition(|w| w.whole).unwrap_or(0);
                let w = waiting.remove(next);
                let mut look = read(&w.folder, &w.path, &w.settings, if w.whole { LARGE } else { SMALL });
                if !w.whole {
                    (look.solid, look.clips, look.sound) = Default::default();
                }
                if tell.send((w, look)).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { ask, done }
    }

    pub fn ask(&self, wanted: Wanted) {
        let _ = self.ask.send(wanted);
    }

    pub fn done(&self) -> Vec<(Wanted, Look)> {
        self.done.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(image: &ColorImage) -> f32 {
        image.pixels.iter().filter(|p| p.a() > 0).count() as f32 / image.pixels.len() as f32
    }

    /// Every built-in animation has a picture with the player whole in it.
    #[test]
    fn built_in_animations_have_pictures() {
        for clip in &character::library().clips {
            let path = format!("{}{}", character::ANIMATIONS, clip.name);
            let look = read(std::path::Path::new(""), &path, &Settings::default(), 80);
            let image = look.image.unwrap_or_else(|| panic!("{path} has no picture"));
            assert!((0.04..0.6).contains(&filled(&image)), "{path}: {}", filled(&image));
        }
    }

    #[test]
    fn a_box_is_drawn_where_it_is() {
        let mut dom = WeakDom::new(rbx_dom_weak::InstanceBuilder::new("DataModel"));
        let root = dom.root_ref();
        let far = rbx_dom_weak::types::CFrame::new(
            rbx_dom_weak::types::Vector3::new(500.0, 20.0, -90.0),
            rbx_dom_weak::types::Matrix3::identity(),
        );
        let size = rbx_dom_weak::types::Vector3::new(4.0, 4.0, 4.0);
        dom.insert(root, rbx_dom_weak::InstanceBuilder::new("Part").with_property("CFrame", far).with_property("Size", size));
        let (solid, parts) = solid(&dom);
        let image = draw(&solid.unwrap(), YAW, 64);
        assert_eq!(parts, 1);
        assert!(filled(&image) > 0.3);
        assert_eq!(image.pixels[0], Color32::TRANSPARENT);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(count(7), "7");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(some(1, "part"), "1 part");
        assert_eq!(some(5210, "triangle"), "5,210 triangles");
    }
}
