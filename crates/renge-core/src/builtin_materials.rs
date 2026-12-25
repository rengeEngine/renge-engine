//! The materials that come with the engine (docs/MATERIALS.md). Their
//! pictures are read from the `materials` folder beside it the first time they
//! are needed, off the main thread. One that isn't there is painted by
//! `renge_materials` instead and kept in the cache folder.
//!
//! Everything else sees one of three things: a pack number ([`pack`], drawn
//! like any texture pack by renge-render's matpack), an address
//! (`rbxasset://materials/gold/color.png`, what a MaterialVariant holds, and
//! good anywhere a picture is), or a small picture for pickers ([`thumbnail`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub use renge_materials::{Maps, Material, Set};

use crate::assets::Fetch;
use crate::texture::Rgba;

/// Marks a pack number as one of ours; the rest is the place in [`list`].
/// (Asset numbers are far below it; the bits above it are taken, see
/// texture_pack.rs and matpack.rs.)
pub const PACK_BIT: u64 = 1 << 58;

/// Pictures asked for by address are this size.
const PICTURE_SIZE: usize = 512;

fn list() -> &'static [&'static Material] {
    static LIST: OnceLock<Vec<&'static Material>> = OnceLock::new();
    LIST.get_or_init(|| renge_materials::all().collect())
}

pub fn all() -> impl Iterator<Item = &'static Material> {
    list().iter().copied()
}

pub fn pack(m: &Material) -> u64 {
    PACK_BIT | list().iter().position(|x| x.key == m.key).unwrap_or(0) as u64
}

pub fn of_pack(pack: u64) -> Option<&'static Material> {
    let i = pack.checked_sub(PACK_BIT)?;
    list().get(usize::try_from(i).ok()?).copied()
}

/// What an `Enum.Material` looks like; None for the plain ones.
pub fn standard(material: u32) -> Option<&'static Material> {
    list().iter().find(|m| m.set == Set::Standard && m.base == material).copied()
}

/// The ready-made MaterialVariants, in the order pickers show them.
pub fn extras() -> impl Iterator<Item = &'static Material> {
    list().iter().filter(|m| m.set == Set::Extra).copied()
}

/// The extra material a part gets with this MaterialVariant and Material when
/// the place has no such variant itself.
pub fn extra(name: &str, material: u32) -> Option<&'static Material> {
    extras().find(|m| m.name == name && m.base == material)
}

pub fn by_key(key: &str) -> Option<&'static Material> {
    list().iter().find(|m| m.key == key).copied()
}

/// The average color, linear: what a part is drawn with until the pictures
/// are there.
pub fn average(m: &Material) -> [f32; 3] {
    m.average.map(|c| (c as f32 / 255.0) * (c as f32 / 255.0))
}

// --------------------------------------------------------------- addresses

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Map {
    Color,
    Normal,
    Roughness,
    Metalness,
    Height,
    Glow,
    Occlusion,
}

/// A MaterialVariant's picture properties and what each holds.
pub const VARIANT_MAPS: [(&str, Map); 4] = [
    ("ColorMap", Map::Color),
    ("NormalMap", Map::Normal),
    ("RoughnessMap", Map::Roughness),
    ("MetalnessMap", Map::Metalness),
];

const MAP_NAMES: [(Map, &str); 7] = [
    (Map::Color, "color"),
    (Map::Normal, "normal"),
    (Map::Roughness, "roughness"),
    (Map::Metalness, "metalness"),
    (Map::Height, "height"),
    (Map::Glow, "glow"),
    (Map::Occlusion, "occlusion"),
];

const SCHEME: &str = "rbxasset://materials/";

pub fn address(m: &Material, map: Map) -> String {
    let name = MAP_NAMES.iter().find(|n| n.0 == map).map_or("color", |n| n.1);
    format!("{SCHEME}{}/{name}.png", m.key)
}

/// The material and picture an address names.
pub fn at_address(uri: &str) -> Option<(&'static Material, Map)> {
    let uri = uri.trim();
    let head = uri.get(..SCHEME.len())?;
    if !head.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let (key, file) = uri[SCHEME.len()..].split_once('/')?;
    let map = MAP_NAMES.iter().find(|n| file.strip_suffix(".png") == Some(n.1))?.0;
    Some((by_key(key)?, map))
}

/// The pack of a MaterialVariant's four pictures, by their addresses: one of
/// ours when they are all of the same built-in material, else one put
/// together from them. None without a color picture.
pub fn pack_of_maps(maps: [Option<String>; 4]) -> Option<u64> {
    use crate::texture_pack::{self, Pack};
    let color = maps[0].as_deref()?;
    if let Some((m, Map::Color)) = at_address(color) {
        let same = VARIANT_MAPS.iter().zip(&maps).all(|((_, want), uri)| {
            uri.as_deref().is_none_or(|u| at_address(u).is_some_and(|(o, map)| o.key == m.key && map == *want))
        });
        if same {
            return Some(pack(m));
        }
    }
    let [color, normal, roughness, metalness] = maps.map(|uri| uri.and_then(|u| texture_pack::picture_id(&u)));
    Some(texture_pack::register_terrain_variant(Pack {
        color: Some(color?),
        normal,
        roughness,
        metalness,
        tiling: 1.0,
        ..Default::default()
    }))
}

// ---------------------------------------------------------------- pictures

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The pictures of a material: those that come with the engine, else from the
/// cache folder, else painted now (and kept there). Takes up to a second or
/// so: not for the main thread.
pub fn maps(m: &Material, size: usize) -> Maps {
    if let Some(maps) = shipped(m, size) {
        return maps;
    }
    let file = cache_file(&format!("{}-{size}.bin", m.key));
    if let Some(maps) = file.as_deref().and_then(|f| load(f, size)) {
        return maps;
    }
    let maps = renge_materials::make(m, size);
    if let Some(file) = file {
        save(&file, &packed(&maps));
    }
    maps
}

/// The pictures in `materials/<key>` (tools: renge-materials' example
/// `convert`): color, normal, a mask with roughness, metalness and height, and
/// a mix with the tint, glow and occlusion.
fn shipped(m: &Material, size: usize) -> Option<Maps> {
    let side = size as u32;
    let read = |name: &str| {
        let bytes = crate::game_pack::resource(&format!("materials/{}/{name}.jpg", m.key))?;
        let picture = image::load_from_memory(&bytes).map_err(|e| log::warn!("material {} {name}: {e}", m.key)).ok()?.into_rgb8();
        if picture.dimensions() == (side, side) {
            return Some(picture);
        }
        Some(image::imageops::resize(&picture, side, side, image::imageops::FilterType::Triangle))
    };
    let (color, normal, mask, mix) = (read("color")?, read("normal")?, read("mask")?, read("mix")?);
    let count = size * size;
    Some(Maps {
        size,
        color: (0..count).map(|i| { let [r, g, b] = texel(&color, i); [r, g, b, texel(&mix, i)[0]] }).collect(),
        surface: (0..count).map(|i| { let ([x, y, _], [rough, metal, _]) = (texel(&normal, i), texel(&mask, i)); [x, y, rough, metal] }).collect(),
        height: (0..count).map(|i| texel(&mask, i)[2]).collect(),
        glow: (0..count).map(|i| texel(&mix, i)[1]).collect(),
        occlusion: (0..count).map(|i| texel(&mix, i)[2]).collect(),
    })
}

fn texel(p: &image::RgbImage, i: usize) -> [u8; 3] {
    let p = &p.as_raw()[i * 3..];
    [p[0], p[1], p[2]]
}

/// A file of this version's folder in the cache; None where there is no disk.
fn cache_file(name: &str) -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let root = crate::assets::cache_dir();
        let name = format!("materials-{}", renge_materials::VERSION);
        // Those of other versions are of no more use.
        for old in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let old_name = old.file_name();
            let old_name = old_name.to_string_lossy();
            let number = old_name.strip_prefix("materials-").is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
            if number && old_name != name {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    });
    Some(dir.as_ref()?.join(name))
}

/// Whole or not at all, also with two programs at it.
fn save(file: &Path, bytes: &[u8]) {
    let part = file.with_extension(format!("{}.part", std::process::id()));
    if std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, file)).is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

const PLANES: usize = 10;

/// The pictures as ten planes, each byte as the change from the one before it
/// (which packs far better), packed with a checksum.
fn packed(maps: &Maps) -> Vec<u8> {
    let count = maps.size * maps.size;
    let mut raw = vec![0u8; count * PLANES];
    for (k, plane) in raw.chunks_exact_mut(count.max(1)).enumerate() {
        let mut last = 0u8;
        for (i, o) in plane.iter_mut().enumerate() {
            let c = maps.color[i];
            let v = match k {
                0 => c[1],
                1 => c[0].wrapping_sub(c[1]),
                2 => c[2].wrapping_sub(c[1]),
                3 => c[3],
                4..=7 => maps.surface[i][k - 4],
                8 => maps.height[i],
                _ => maps.glow[i],
            };
            *o = v.wrapping_sub(last);
            last = v;
        }
    }
    let pack = || {
        let mut z = zstd::bulk::Compressor::new(1)?;
        z.include_checksum(true)?;
        z.compress(&raw)
    };
    pack().unwrap_or_default()
}

fn load(file: &Path, size: usize) -> Option<Maps> {
    let bytes = std::fs::read(file).ok()?;
    let count = size * size;
    let raw = zstd::bulk::decompress(&bytes, count * PLANES).ok().filter(|r| r.len() == count * PLANES)?;
    let mut maps = Maps { size, color: vec![[0; 4]; count], surface: vec![[0; 4]; count], height: vec![0; count], glow: vec![0; count], occlusion: vec![255; count] };
    for (k, plane) in raw.chunks_exact(count).enumerate() {
        let mut v = 0u8;
        for (i, d) in plane.iter().enumerate() {
            v = v.wrapping_add(*d);
            match k {
                0 => maps.color[i] = [v, v, v, 0],
                1 => maps.color[i][0] = maps.color[i][0].wrapping_add(v),
                2 => maps.color[i][2] = maps.color[i][2].wrapping_add(v),
                3 => maps.color[i][3] = v,
                4..=7 => maps.surface[i][k - 4] = v,
                8 => maps.height[i] = v,
                _ => maps.glow[i] = v,
            }
        }
    }
    Some(maps)
}

/// One of a material's pictures as RGBA. The tint mask stays out of it: as a
/// picture's alpha it would be see-through.
fn picture(m: &Material, map: Map, size: usize) -> Rgba {
    let maps = maps(m, size);
    let gray = |v: u8| [v, v, v, 255];
    let texel = |i: usize| match map {
        Map::Color => [maps.color[i][0], maps.color[i][1], maps.color[i][2], 255],
        Map::Normal => {
            let [x, y, ..] = maps.surface[i];
            let (a, b) = (x as f32 / 127.5 - 1.0, y as f32 / 127.5 - 1.0);
            [x, y, (((1.0 - a * a - b * b).max(0.0).sqrt() * 0.5 + 0.5) * 255.0) as u8, 255]
        }
        Map::Roughness => gray(maps.surface[i][2]),
        Map::Metalness => gray(maps.surface[i][3]),
        Map::Height => gray(maps.height[i]),
        Map::Glow => gray(maps.glow[i]),
        Map::Occlusion => gray(maps.occlusion[i]),
    };
    let side = maps.size as u32;
    Rgba { width: side, height: side, pixels: (0..maps.size * maps.size).flat_map(texel).collect() }
}

fn png(picture: &Rgba) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&picture.pixels, picture.width, picture.height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

// ------------------------------------------------- pictures by their address

#[derive(Default)]
struct Made {
    /// The last few asked for, oldest first.
    ready: Vec<(String, Arc<Vec<u8>>)>,
    coming: HashSet<String>,
}

fn made() -> &'static Mutex<Made> {
    static MADE: OnceLock<Mutex<Made>> = OnceLock::new();
    MADE.get_or_init(Default::default)
}

/// The file an address of ours stands for, made if need be: for loaders that
/// may wait. None for any other address.
pub fn file(uri: &str) -> Option<Arc<Vec<u8>>> {
    let (m, map) = at_address(uri)?;
    let id = address(m, map);
    if let Some((_, bytes)) = lock(made()).ready.iter().find(|r| r.0 == id) {
        return Some(bytes.clone());
    }
    let bytes = Arc::new(png(&picture(m, map, PICTURE_SIZE))?);
    let mut made = lock(made());
    made.ready.retain(|r| r.0 != id);
    if made.ready.len() >= 16 {
        made.ready.remove(0);
    }
    made.ready.push((id, bytes.clone()));
    Some(bytes)
}

/// As [`file`] for the main thread: `Pending` while it is made, and
/// `assets::arrivals` moves when it is there.
pub fn fetch(uri: &str) -> Option<Fetch> {
    let (m, map) = at_address(uri)?;
    let id = address(m, map);
    {
        let mut made = lock(made());
        if let Some((_, bytes)) = made.ready.iter().find(|r| r.0 == id) {
            return Some(Fetch::Ready(bytes.clone()));
        }
        if !made.coming.insert(id.clone()) {
            return Some(Fetch::Pending);
        }
    }
    let job = {
        let id = id.clone();
        move || {
            file(&id);
            lock(made()).coming.remove(&id);
            crate::assets::note_arrival();
        }
    };
    if background(job) {
        return Some(Fetch::Pending);
    }
    lock(made()).coming.remove(&id);
    Some(file(&id).map_or_else(|| Fetch::Unavailable(format!("{id} could not be made")), Fetch::Ready))
}

/// Runs a job on the one thread kept for small pictures. False where there
/// are no threads.
fn background(job: impl FnOnce() + Send + 'static) -> bool {
    type Job = Box<dyn FnOnce() + Send>;
    static QUEUE: OnceLock<Option<Mutex<std::sync::mpsc::Sender<Job>>>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("material previews".into())
            .spawn(move || {
                for job in rx {
                    // (one failed picture must not take the others with it)
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            })
            .ok()
            .map(|_| Mutex::new(tx))
    });
    queue.as_ref().is_some_and(|q| lock(q).send(Box::new(job)).is_ok())
}

// ---------------------------------------------------------------- previews

/// Pixels a side of [`thumbnail`].
pub const THUMBNAIL: usize = 112;

/// A small lit ball of the material, tinted: None while it is painted (ask
/// again; `done` is called once it is there).
pub fn thumbnail(m: &'static Material, tint: [u8; 3], done: impl FnOnce() + Send + 'static) -> Option<Arc<Rgba>> {
    type Key = (&'static str, [u8; 3]);
    static BALLS: OnceLock<Mutex<HashMap<Key, Option<Arc<Rgba>>>>> = OnceLock::new();
    let balls = BALLS.get_or_init(Default::default);
    let key = (m.key, tint);
    {
        let mut balls = lock(balls);
        if let Some(ball) = balls.get(&key) {
            return ball.clone();
        }
        balls.insert(key, None);
    }
    let paint = move || {
        // A quarter of the texels is plenty here, and takes no time.
        let maps = maps(m, 256);
        let reach = (4.6 / m.studs).clamp(0.4, 1.4);
        let pixels = renge_materials::preview::draw(m, &maps, THUMBNAIL, reach, true, tint.map(|c| c as f32 / 255.0));
        let side = THUMBNAIL as u32;
        lock(balls).insert(key, Some(Arc::new(Rgba { width: side, height: side, pixels })));
        done();
    };
    // (the job comes back when there is no thread to run it)
    let paint = Arc::new(Mutex::new(Some(paint)));
    let run = {
        let paint = paint.clone();
        move || {
            let paint = lock(&paint).take();
            if let Some(paint) = paint {
                paint();
            }
        }
    };
    if !background(run) {
        let paint = lock(&paint).take();
        if let Some(paint) = paint {
            paint();
        }
        return lock(balls).get(&key).cloned().flatten();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_go_both_ways() {
        for m in list() {
            for (map, _) in MAP_NAMES {
                let (n, back) = at_address(&address(m, map)).unwrap();
                assert_eq!((n.key, back), (m.key, map));
            }
            assert_eq!(of_pack(pack(m)).unwrap().key, m.key);
        }
        for bad in ["", "rbxasset://materials/", "rbxasset://materials/gold", "rbxasset://materials/nope/color.png", "rbxasset://materials/gold/../x.png", "rbxassetid://5", "rbxasset://matérials/gold/color.png"] {
            assert!(at_address(bad).is_none(), "{bad}");
        }
        assert!(of_pack(PACK_BIT | 9999).is_none() && of_pack(7).is_none() && of_pack(u64::MAX).is_none());
    }

    #[test]
    fn names_need_their_material() {
        assert_eq!(extra("Gold", 1088).unwrap().key, "gold");
        assert!(extra("Gold", 256).is_none());
        assert!(extra("Brick", 848).is_none());
        // Every name once, and no variant called like a standard material.
        let mut names: Vec<&str> = extras().map(|m| m.name).collect();
        names.sort();
        let count = names.len();
        names.dedup();
        assert!(names.len() == count && count >= 30);
    }

    #[test]
    fn the_cache_gives_back_what_was_painted_and_refuses_damage() {
        let m = by_key("sci-fi-panels").unwrap();
        let maps = renge_materials::make(m, 64);
        let dir = std::env::temp_dir().join(format!("renge-materials-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bin");
        let mut bytes = packed(&maps);
        save(&file, &bytes);
        let back = load(&file, 64).unwrap();
        assert!(back.color == maps.color && back.surface == maps.surface && back.height == maps.height && back.glow == maps.glow);
        assert!(load(&file, 128).is_none());
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0x55;
        save(&file, &bytes);
        assert!(load(&file, 64).is_none());
        save(&file, &bytes[..40]);
        assert!(load(&file, 64).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn variants_of_one_material_share_its_pack() {
        let m = by_key("gold").unwrap();
        let all = VARIANT_MAPS.map(|(_, map)| Some(address(m, map)));
        assert_eq!(pack_of_maps(all.clone()), Some(pack(m)));
        assert_eq!(pack_of_maps([all[0].clone(), None, None, None]), Some(pack(m)));
        // One picture swapped for another: a pack of its own.
        let mut mixed = all.clone();
        mixed[1] = Some(address(by_key("bark").unwrap(), Map::Normal));
        let other = pack_of_maps(mixed).unwrap();
        assert!(crate::texture_pack::is_variant_pack(other));
        assert_eq!(pack_of_maps([None, all[1].clone(), None, None]), None);
    }

    #[test]
    fn an_address_loads_as_a_picture() {
        let bytes = file("rbxasset://materials/gold/normal.png").unwrap();
        let img = crate::texture::decode(&bytes).unwrap();
        assert_eq!(img.width as usize, PICTURE_SIZE);
        assert!(img.pixels[2] > 128);
        assert!(crate::assets::read_local_bytes("rbxasset://materials/gold/color.png", None).is_some());
    }

    #[test]
    fn the_shipped_pictures_have_the_averages_the_list_says() {
        for m in list() {
            // (the only one nobody has a free photo of)
            // (at full size: shrinking blurs speckles, which darkens the average)
            let Some(maps) = shipped(m, 1024) else { assert_eq!(m.key, "circuit-board"); continue };
            let want = average(m);
            for c in 0..3 {
                let mean = maps.color.iter().map(|p| (p[c] as f32 / 255.0).powi(2)).sum::<f32>() / maps.color.len() as f32;
                assert!((mean - want[c]).abs() < 0.01, "{}: {mean} {}", m.key, want[c]);
            }
            // Every picture has something in it: relief, dents and a surface.
            let flat = |v: &[u8]| v.iter().max() == v.iter().min();
            assert!(!flat(&maps.height) && !flat(&maps.occlusion), "{}", m.key);
            assert!((0..3).all(|k| maps.surface.iter().any(|s| s[k] != maps.surface[0][k])), "{}", m.key);
            assert_eq!(maps.glow.iter().any(|g| *g > 128), m.glow != [0.0; 3], "{}", m.key);
        }
    }
}
