//! Terrain with the engine's own materials (`builtin_materials`): which
//! picture each face shows, and the color it is tinted to. Tiling follows
//! the material; how corners are turned, moved and blended follows the
//! terrain tables where the picture has no layout that would show it.

use crate::builtin_materials as builtin;
use crate::terrain_mat::{material, recolor, Tex};

/// How one face of a terrain material is drawn.
pub struct Face {
    pub tex: Tex,
    /// The picture is multiplied by this (gamma space), as far as its tint mask lets it.
    pub tint: [f32; 3],
    /// The color shown until the picture is there.
    pub flat: [f32; 3],
}

/// Terrain material `m` (Grass, Rock …) seen from above (0), the side (1) or
/// below (2), colored `color` by Terrain.MaterialColors.
pub fn face(m: u8, face: u8, use2022: bool, color: [u8; 3]) -> Option<Face> {
    let table = material(m, use2022)?;
    let top = builtin::standard(crate::doc::enum_item_value("Material", crate::terrain::material_name(m))?)?;
    let shown = match (top.key, face) {
        ("grass" | "leafy-grass", 1) => builtin::by_key("grass-side")?,
        ("grass" | "leafy-grass", 2) => builtin::by_key("ground")?,
        _ => top,
    };
    let unit = |c: [u8; 3]| c.map(|v| v as f32 / 255.0);
    let average = unit(top.average);
    let (color, default) = (unit(color), unit(table.default_color));
    // What the material should look like from afar.
    let want = if top.glow != [0.0; 3] {
        // Its color comes from what glows; the rock stays rock.
        std::array::from_fn(|k| average[k] * crate::mech::TERRAIN_OWN_LAVA_ROCK * (color[k] / default[k].max(0.02)).min(1.5))
    } else if use2022 {
        std::array::from_fn(|k| average[k] * color[k])
    } else {
        let flat = crate::mech::TERRAIN_FALLBACK_ALBEDO.iter().find(|f| f.0 == m && color == default).map(|f| f.1);
        recolored(unit(flat.unwrap_or(table.avg_albedo)), recolor(default, color))
    };
    let like = table.faces[face.min(2) as usize].clone().unwrap_or_default();
    // Laid stones and boards keep to their courses.
    let (detiling, rotation) = match shown.key {
        _ if shown.loose => (like.detiling, like.rotation),
        "brick" | "wood-planks" => (0.5, 0.0),
        _ => (0.0, 0.0),
    };
    let blend = if shown.loose { crate::mech::TERRAIN_OWN_BLEND_LOOSE } else { crate::mech::TERRAIN_OWN_BLEND_LAID };
    Some(Face {
        tex: Tex {
            pack: builtin::pack(shown),
            tiling: 1.0 / shown.studs,
            detiling,
            rotation,
            blend_min: 0.0,
            blend_max: 1.0,
            blend_scale: blend,
        },
        tint: std::array::from_fn(|k| (want[k] / average[k].max(0.05)).clamp(0.0, 2.0)),
        flat: want.map(|v| v.clamp(0.0, 1.0)),
    })
}

/// The decoration grass blades' color (shaders/scene GRASS_BLADE_COLOR) after
/// `terrain_mat::recolor`.
pub fn blade(recolor: [f32; 3]) -> [f32; 3] {
    recolored([106.0 / 255.0, 127.0 / 255.0, 63.0 / 255.0], recolor)
}

/// `terrain_mat::recolor`'s numbers put to a color, as the shader does it.
fn recolored(c: [f32; 3], [k, cs, sn]: [f32; 3]) -> [f32; 3] {
    let y = (c[0] + 2.0 * c[1] + c[2]) * 0.25 * k;
    let (co, cg) = ((c[0] - c[2]) * 0.5, (2.0 * c[1] - c[0] - c[2]) * 0.25);
    let (co, cg) = (cs * co - sn * cg, sn * co + cs * cg);
    [y - cg + co, y + cg, y - cg - co].map(|v| v.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ground_has_a_picture_and_its_old_average() {
        for use2022 in [false, true] {
            for m in 2..crate::terrain::MATERIAL_SLOTS as u8 {
                let table = material(m, use2022).unwrap();
                for f in 0..3 {
                    let own = face(m, f, use2022, table.default_color).unwrap_or_else(|| panic!("{m} {f}"));
                    assert!(builtin::of_pack(own.tex.pack).is_some());
                    assert!(own.tex.tiling > 0.0 && own.tint.iter().all(|v| v.is_finite()));
                }
            }
        }
        // Grass keeps its green with the older table, and takes MaterialColors.
        let green = face(2, 0, false, [106, 127, 63]).unwrap().flat.map(|v| (v * 255.0).round() as u8);
        assert_eq!(green, [91, 96, 51]);
        let red = face(2, 0, false, [200, 40, 40]).unwrap().flat;
        assert!(red[0] > red[1] * 1.5);
        assert!(face(1, 0, false, [0; 3]).is_none() && face(200, 0, true, [0; 3]).is_none());
    }
}
