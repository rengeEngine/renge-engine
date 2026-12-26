//! The shaders, by what they draw.

/// The scene's shader, the parts of `scene/` in order. `render/shader_source.rs`
/// adds the constants of `mech` and picks the `//#if` branches for the
/// bindings there are.
pub const SCENE: &str = concat!(
    include_str!("scene/frame.wgsl"),
    include_str!("scene/lamp_cells.wgsl"),
    include_str!("scene/pictures.wgsl"),
    include_str!("scene/see_through.wgsl"),
    include_str!("scene/tone.wgsl"),
    include_str!("scene/atmosphere.wgsl"),
    include_str!("scene/air.wgsl"),
    include_str!("scene/sky.wgsl"),
    include_str!("scene/part_vertex.wgsl"),
    include_str!("scene/sun.wgsl"),
    include_str!("scene/surroundings.wgsl"),
    include_str!("scene/contact.wgsl"),
    include_str!("scene/lamps.wgsl"),
    include_str!("scene/lamp_faces.wgsl"),
    include_str!("scene/surfaces.wgsl"),
    include_str!("scene/encode.wgsl"),
    include_str!("scene/parts_low.wgsl"),
    include_str!("scene/parts.wgsl"),
    include_str!("scene/water.wgsl"),
    include_str!("scene/terrain.wgsl"),
    include_str!("scene/casters.wgsl"),
    include_str!("scene/lines.wgsl"),
    include_str!("scene/bloom.wgsl"),
    include_str!("scene/depth_of_field.wgsl"),
    include_str!("scene/finish.wgsl"),
    include_str!("scene/ssao.wgsl"),
);
