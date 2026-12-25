//! The materials that come with the engine. Their pictures are photos in
//! `materials/` (docs/MATERIALS.md). Where those aren't there, each has a recipe
//! here that paints tileable ones from noise and layouts (bricks, boards, stones,
//! threads): the same bytes on every computer, so a place only has to name a
//! material.
//!
//! [`all`] is the list, [`make`] paints one. Where the pictures are read, used
//! and cached: `renge_core::builtin_materials`.

mod base;
mod canvas;
mod extra;
pub mod field;
pub mod math;
pub mod preview;
pub mod shapes;
mod wood;

pub use canvas::{Canvas, Look, Px};

/// Raise it when any recipe changes: cached pictures of other versions are
/// made again.
pub const VERSION: u32 = 2;

/// One built-in material.
pub struct Material {
    /// Its name in addresses: lower case with dashes.
    pub key: &'static str,
    /// Its name for people, and what `MaterialVariant` is set to.
    pub name: &'static str,
    /// The `Enum.Material` it is the picture of, or is based on.
    pub base: u32,
    pub set: Set,
    /// Studs one repeat covers.
    pub studs: f32,
    /// Studs between the lowest and highest point of the height picture: how
    /// deep its joints and dents look.
    pub relief: f32,
    /// The color picture's average, as bytes. The picture is brightened or
    /// darkened to come out at it, so it can stand in until that is there.
    pub average: [u8; 3],
    /// Has no layout that would show it: repeats are hidden by mixing copies.
    pub loose: bool,
    /// Light given off where the glow picture is white.
    pub glow: [f32; 3],
    paint: fn(&Canvas) -> Look,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Set {
    /// What an `Enum.Material` looks like. Nearly gray, to take a part's Color.
    Standard,
    /// A ready-made MaterialVariant in its own colors.
    Extra,
    /// Only for terrain: another face of a material.
    Terrain,
}

/// The pictures of a material, `size` pixels square.
pub struct Maps {
    pub size: usize,
    /// Color, and how much of a part's Color it takes on.
    pub color: Vec<[u8; 4]>,
    /// Normal X and Y (green points up), roughness, metalness.
    pub surface: Vec<[u8; 4]>,
    pub height: Vec<u8>,
    pub glow: Vec<u8>,
    /// How much of the light from all around gets in. (A painted color has its
    /// dents dark already: all of it.)
    pub occlusion: Vec<u8>,
}

/// Every built-in material: the standard ones, then the extra ones.
pub fn all() -> impl Iterator<Item = &'static Material> {
    base::LIST.iter().chain(extra::LIST)
}

/// Paints a material. Takes a while: not for the main thread.
pub fn make(material: &Material, size: usize) -> Maps {
    canvas::finish(material, (material.paint)(&Canvas { n: size.clamp(16, 4096), studs: material.studs }))
}
