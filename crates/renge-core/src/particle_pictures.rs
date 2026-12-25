//! The pictures particles, Fire, Smoke, Sparkles, Explosion and ForceField are
//! drawn with, carried in the program so they are there in every game.
//! `tools/particles/build.py` draws them.

use std::sync::{Arc, OnceLock};

macro_rules! pictures {
    ($($address:literal => $file:literal),* $(,)?) => {
        [$(($address, include_bytes!(concat!("../../../assets/particles/", $file, ".png")).as_slice())),*]
    };
}

/// Address after `rbxasset://textures/`, and the PNG.
const PICTURES: [(&str, &[u8]); 10] = pictures![
    "particles/sparkles_main.dds" => "sparkles_main",
    "particles/fire_main.dds" => "fire_main",
    "particles/fire_sparks_main.dds" => "fire_sparks_main",
    "particles/smoke_main.dds" => "smoke_main",
    "particles/explosion01_core_main.dds" => "explosion01_core_main",
    "particles/explosion01_shockwave_main.dds" => "explosion01_shockwave_main",
    "particles/explosion01_implosion_main.dds" => "explosion01_implosion_main",
    "particles/forcefield_vortex_main.dds" => "forcefield_vortex_main",
    "particles/forcefield_glow_main.dds" => "forcefield_glow_main",
    "sparkle.png" => "sparkle",
];

/// The picture at `uri`, if it is one of these.
pub fn file(uri: &str) -> Option<Arc<Vec<u8>>> {
    const PREFIX: &str = "rbxasset://textures/";
    static SHARED: [OnceLock<Arc<Vec<u8>>>; PICTURES.len()] = [const { OnceLock::new() }; PICTURES.len()];
    let uri = uri.trim();
    if !uri.get(..PREFIX.len())?.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let name = &uri[PREFIX.len()..];
    let i = PICTURES.iter().position(|(address, _)| address.eq_ignore_ascii_case(name))?;
    Some(SHARED[i].get_or_init(|| Arc::new(PICTURES[i].1.to_vec())).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_loads_and_has_clear_edges() {
        for (address, _) in PICTURES {
            let uri = format!("rbxasset://textures/{address}");
            let bytes = crate::assets::read_local_bytes(&uri, None).unwrap_or_else(|| panic!("{uri} is missing"));
            let picture = crate::texture::decode(&bytes).unwrap_or_else(|e| panic!("{uri}: {e}"));
            let (w, h) = (picture.width as usize, picture.height as usize);
            let alpha = |x: usize, y: usize| picture.pixels[(y * w + x) * 4 + 3];
            assert!((0..w * h).any(|i| alpha(i % w, i / w) > 10), "{uri} can't be seen");
            for i in 0..w {
                assert_eq!([alpha(i, 0), alpha(i, h - 1), alpha(0, i), alpha(w - 1, i)], [0; 4], "{uri} shows its square");
            }
        }
        assert!(file("RBXASSET://Textures/Particles/Smoke_Main.dds").is_some());
        assert!(file("rbxasset://textures/particles/other.dds").is_none());
        assert!(file("é").is_none());
    }
}
