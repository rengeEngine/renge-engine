//! The engine's own materials (`renge_core::builtin_materials`) as entries of
//! the material tables: matpack asks here first, and reads its older tables
//! only for what isn't ours (or with material packs switched off).

use std::sync::OnceLock;

use renge_core::builtin_materials::{self as builtin, Material};

use crate::matpack::Entry;

/// The table entry of an `Enum.Material` with a picture of ours.
pub fn entry(material: u32) -> Option<&'static Entry> {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES
        .get_or_init(|| {
            crate::matpack::table(false)
                .iter()
                .filter_map(|e| Some((e, builtin::standard(e.material)?)))
                .map(|(e, m)| {
                    let [r, g, b] = m.average.map(|c| c as u32);
                    Entry { pack: builtin::pack(m), detail: 0, color: 0xff00_0000 | b << 16 | g << 8 | r, ..*e }
                })
                .collect()
        })
        .iter()
        .find(|e| e.material == material)
}

/// `matpack::consts` of one.
pub fn consts(m: &Material) -> [f32; 6] {
    let noise = if m.loose { renge_core::mech::BUILTIN_DETILE } else { 0.0 };
    [1.0, 0.0, 0.0, noise, m.loose as u32 as f32, m.studs]
}

/// The renderer's constant row (`matpack::full_consts`): plain tiling, or the
/// one with a glow (shader type 9). Rows 10 and 11, the far cutoffs of the
/// older packs, tell the shader about the height and occlusion, and 15 that the
/// material is ours.
pub fn full_consts(pack: u64) -> Option<&'static [f32; 21]> {
    static ROWS: OnceLock<Vec<(u64, [f32; 21])>> = OnceLock::new();
    builtin::of_pack(pack)?;
    ROWS.get_or_init(|| {
        renge_core::builtin_materials::all()
            .map(|m| {
                let glows = m.glow != [0.0; 3];
                let mut row = [0.0; 21];
                row[0] = if glows { 9.0 } else { 4.0 };
                for i in [1, 2, 6, 7, 8, 13, 14, 15, 16] {
                    row[i] = 1.0;
                }
                row[17..20].copy_from_slice(&m.glow);
                // (the shader's own_relief: how deep, in repeats, and whether the
                // glow's place holds the occlusion)
                row[10] = m.relief / m.studs;
                row[11] = !glows as u32 as f32;
                // (marks it as ours)
                row[15] = -1.0;
                (builtin::pack(m), row)
            })
            .collect()
    })
    .iter()
    .find(|r| r.0 == pack)
    .map(|r| &r.1)
}

/// What a part with a MaterialVariant is drawn with until its pack is there,
/// linear: the average of one of ours, else its Material's.
pub fn variant_albedo(pack: Option<u64>, material: u32, use2022: bool) -> [f32; 3] {
    match pack.and_then(builtin::of_pack) {
        Some(m) => builtin::average(m),
        None => crate::matpack::fallback_albedo(material, use2022),
    }
}

/// The side the pictures are painted and kept at: half on small graphics
/// cards and while the detail is turned down for a slow computer.
pub fn layer_size() -> u32 {
    let full = crate::matpack::LAYER_SIZE;
    let small = crate::gpu_caps::is_low_vram_global() || crate::gpu_health::oom_seen() || renge_core::renge_settings::weak_gpu();
    if !small {
        full
    } else {
        full / 2
    }
}

/// 32 × 32 soft noise for hiding repeats, where the content folder has none.
pub fn detile_noise() -> [f32; 1024] {
    use renge_materials::field::{noise, Kind};
    let mut out = [0.0; 1024];
    out.copy_from_slice(&noise(32, Kind::Soft, 5, 5, 2, 0.5, 17).v);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_textured_material_is_one_of_ours() {
        // Plastic, SmoothPlastic, Neon, Glass, ForceField, Air and Water stay as they were.
        let plain = [256, 272, 288, 1568, 1584, 1792, 2048];
        for e in crate::matpack::table(true).iter().chain(crate::matpack::table(false)) {
            assert_eq!(entry(e.material).is_none(), plain.contains(&e.material), "{}", e.material);
        }
        for m in renge_core::builtin_materials::all() {
            let pack = builtin::pack(m);
            let row = full_consts(pack).unwrap();
            assert_eq!(row[0] == 9.0, m.glow != [0.0; 3], "{}", m.key);
            assert!(consts(m)[5] > 0.0);
            assert_eq!(row[10], m.relief / m.studs, "{}", m.key);
        }
        assert!(full_consts(7550647503).is_none());
    }

    #[test]
    fn the_flat_color_is_the_average_of_the_picture() {
        let m = builtin::by_key("brick").unwrap();
        let maps = renge_materials::make(m, 64);
        let want = builtin::average(m);
        for c in 0..3 {
            let mean = maps.color.iter().map(|p| (p[c] as f32 / 255.0).powi(2)).sum::<f32>() / maps.color.len() as f32;
            assert!((mean - want[c]).abs() < 0.01, "{mean} {}", want[c]);
        }
    }
}
