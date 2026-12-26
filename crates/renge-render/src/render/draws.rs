//! One thing to draw (`PartDraw`), one picture to draw (`Frame`), and how a part becomes an instance.

use super::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct InstanceRaw {
    pub(super) r0: [f32; 4],
    pub(super) r1: [f32; 4],
    pub(super) r2: [f32; 4],
    pub(super) size: [f32; 4],
    pub(super) color: [f32; 4],
    pub(super) extra: [f32; 4],
    pub(super) uvt: [f32; 4],
    /// SurfaceAppearance emission: EmissiveTint² × EmissiveStrength.
    pub(super) emissive: [f32; 4],
    /// SurfaceAppearance.Color (rgb, clamped 0..1) and w 1 for a part drawn
    /// with a SurfaceAppearance (Studio's per-instance constant beside the
    /// instance colour: a script tinting it only rewrites instance data).
    pub(super) tint: [f32; 4],
}

/// The mesh detail policy stored on a MeshPart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MeshFidelity {
    Automatic,
    Precise,
    Performance,
}

impl MeshFidelity {
    pub fn from_enum(value: u32) -> Self {
        match value {
            1 => Self::Precise,
            2 => Self::Performance,
            _ => Self::Automatic,
        }
    }
}

/// How a texture combines with the part (shader `extra.w`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexMode {
    None,
    /// Over the part colour (clothing, SurfaceAppearance AlphaMode Overlay):
    /// transparent texels show Color.
    Over,
    /// A decal: the texture's own alpha, tinted by the colour.
    Decal,
    /// The texture alone, alpha ignored (MeshPart TextureID, SpecialMesh
    /// TextureId: Studio shows neither Color nor alpha through them).
    Opaque,
    /// SpecialMesh TextureId multiplied by its VertexColor.
    OpaqueTinted,
    /// SurfaceAppearance AlphaMode Transparency: blended by texel alpha
    /// (drawn with the see-through parts even at Transparency 0).
    Cutout,
    /// SurfaceAppearance AlphaMode TintMask: texel alpha says where Color
    /// tints the texture; the part stays opaque.
    TintMask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MeshKind {
    Block = 0,
    Ball = 1,
    Cylinder = 2,
    Wedge = 3,
    CornerWedge = 4,
}

/// One part as the renderer sees it.
#[derive(Debug, Clone, Copy)]
pub struct PartDraw {
    pub xf: Xform,
    pub size: Vec3,
    /// Linear RGB.
    pub color: [f32; 3],
    pub alpha: f32,
    pub mesh: MeshKind,
    /// 0 plastic, 1 neon, 2 smooth, 3 glass.
    pub material: f32,
    pub placeholder: bool,
    /// Reflectance (0..1): the sky's reflection mixed into the colour.
    pub reflectance: f32,
    /// A loaded mesh (index from [`Renderer::add_mesh`]) drawn instead of `mesh`.
    pub custom_mesh: Option<u32>,
    /// A texture from [`Renderer::add_texture`].
    pub texture: Option<u32>,
    pub tex_mode: TexMode,
    /// UV scale (x, y) and offset (z, w), e.g. Texture tiling. For a
    /// material-mapped union, set_item packs [uniform scale, du, dv, projection].
    pub uvt: [f32; 4],
    /// Emission (linear): the texture times its emissive mask times this.
    pub emissive: [f32; 3],
    /// The Material's darkening of textures (the part colour already has it).
    pub tex_albedo: f32,
    /// Legacy surfaces, 3 bits per face in Enum.NormalId order (Right, Top,
    /// Back, Left, Bottom, Front): 0 smooth, 1 studs, 2 weld / glue,
    /// 3 inlet, 4 universal (bands of Studio's studs.dds).
    pub surfaces: u32,
    /// Enum.Material value.
    pub material_id: u32,
    /// Material texture array layer (-1: none, draw flat).
    pub mat_layer: i32,
    /// Drawn with a SurfaceAppearance: its Color (sRGB, clamped 0..1), which
    /// multiplies the ColorMap texel before squaring (Studio's
    /// SurfaceAppearanceFS); None for every other part.
    pub surface_tint: Option<[f32; 3]>,
    /// BasePart.CastShadow: false keeps it out of the sun's shadow map.
    pub cast_shadow: bool,
    /// Drawn before everything else (renge-core in_front.rs).
    pub front: bool,
    /// The game's own shader it's drawn with (custom_shader/gpu.rs), 0 for none.
    pub shader: crate::custom_shader::gpu::Tag,
}

impl PartDraw {
    pub const NO_UVT: [f32; 4] = [1.0, 1.0, 0.0, 0.0];
}

pub struct Frame<'a> {
    pub globals: Globals,
    pub postfx: crate::postfx::PostFxParams,
    pub quality: Option<crate::quality::Profile>,
    /// Ordinary (not reverse-Z) view-projection, for culling.
    pub cull_view_proj: Mat4,
    pub fov_y: f32,
    /// Local lights (at most MAX_LIGHTS).
    pub lights: &'a [LightRaw],
    /// Draw the sun's shadow cascades (`sun_cascades`).
    pub shadows: bool,
    /// Redraw touched distant sun cascades immediately whenever a dynamic
    /// caster changes (Edit mode), rather than waiting for the staggered
    /// Play-mode refresh turn.
    pub immediate_shadows: bool,
    pub sun_cascades: [crate::sun_shadow::Cascade; crate::sun_shadow::CASCADES],
    pub lines: &'a [LineVertex],
    /// Draw the sky (an orthographic game camera has none: Studio leaves
    /// black where nothing is).
    pub sky: bool,
    /// Terrain water's waves, animation and clearness (water.rs).
    pub water: crate::water::WaterLook,
    /// Terrain.Clouds (clouds.rs), drawn with the sky.
    pub clouds: Option<crate::clouds::CloudsLook>,
    /// The scene environment probe's work this frame (env_probe.rs).
    pub probe: Option<env_probe_gpu::ProbeFrame>,
    /// Studio's View > Show Wireframe Rendering: draws parts and terrain as
    /// cross-platform `LineList` wireframes over the sky.
    pub wireframe: bool,
    /// 3D viewport adornments for this frame. Depth-tested (`!always_on_top`)
    /// opaque items draw with depth writes before refraction and translucent
    /// passes; depth-tested translucent/outline items sort back-to-front with
    /// transparent geometry and decals. `always_on_top` items are drawn later
    /// over the display image by `finish_frame_with_overlays` / `draw_adorn`.
    pub adorn: &'a [crate::adorn::AdornDraw],
}

/// Which pass a draw belongs to; None = blended part, sorted every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Pass {
    Opaque,
    Cutout,
    Decal,
}

pub(super) fn pass_of(p: &PartDraw) -> Option<Pass> {
    if p.shader != 0 {
        // (it leaves a cutout texture's holes out itself)
        (p.alpha >= 0.999 && !custom::blends(p.shader)).then_some(Pass::Opaque)
    } else if p.tex_mode == TexMode::Decal && p.texture.is_some() {
        // Texture batching changes coplanar decal layer order. Keep decals
        // with the sorted translucent draws so their source order survives
        // equal distances, and translucent hosts draw behind their decals.
        None
    } else if p.tex_mode == TexMode::Cutout && p.texture.is_some() {
        // SurfaceAppearance AlphaMode Transparency: opaque parts draw in the
        // opaque pass with alpha-to-coverage (MSAA) and cast alpha-tested
        // shadows (Studio's DefaultUnifiedSurfaceAppearanceDitheredFS / DepthFS);
        // translucent parts (Transparency > 0) blend back-to-front.
        if p.alpha >= 0.999 && p.material_id != 1584 {
            Some(Pass::Cutout)
        } else {
            None
        }
    } else if p.alpha >= 0.999 && p.material_id != 1584 {
        Some(Pass::Opaque)
    } else {
        None
    }
}

/// Whether a draw can stay in the static cells. One with a game's shader is
/// drawn with the moving parts: its pipeline and values are its own. So is one
/// in front: it follows the camera, and nothing hides it.
pub(super) fn static_draw(p: &PartDraw) -> bool {
    p.shader == 0 && !p.front && pass_of(p).is_some()
}

/// Semi-transparent parts that still cast a sun shadow, as runs of the
/// instance buffer (`blended` starts at `base`): parts with alpha at least
/// `SHADOW_CASTER_MIN_ALPHA` (`Transparency <= 0.748`) cast in full. Plain
/// parts go to the depth-only caster; `SurfaceAppearance` Transparency parts
/// go to the alpha-tested caster. Decals never cast.
pub(super) fn blend_casters(
    blended: &[(f32, (usize, usize), InstanceRaw)],
    base: u32,
) -> (Vec<((usize, usize), u32, u32)>, Vec<((usize, usize), u32, u32)>) {
    let mut plain: Vec<((usize, usize), u32, u32)> = Vec::new();
    let mut cutout: Vec<((usize, usize), u32, u32)> = Vec::new();
    for (i, (_, key, raw)) in blended.iter().enumerate() {
        // Reject before planning cascades. The vertex shader masks these
        // too, but a nonempty run alone forces the sun atlas to refresh.
        if raw.extra[1] as u32 & NO_SHADOW_BIT != 0
            || raw.extra[3] == DECAL_TEX_MODE
            || raw.color[3] < renge_core::mech::SHADOW_CASTER_MIN_ALPHA
        {
            continue;
        }
        let at = base + i as u32;
        let dst = if raw.extra[3] == CUTOUT_TEX_MODE { &mut cutout } else { &mut plain };
        match dst.last_mut() {
            Some(l) if l.0 == *key && l.2 == at => l.2 = at + 1,
            _ => dst.push((*key, at, at + 1)),
        }
    }
    (plain, cutout)
}

// The ordinary projection's Z row points forward for both perspective and
// orthographic cameras. Use the same axis as effects even on frames with no
// effects, so toggling an emitter cannot reorder two translucent parts.
pub(super) fn transparent_axis(cull_view_proj: Mat4) -> Vec3 {
    cull_view_proj.row(2).truncate().normalize_or_zero()
}

pub(super) fn transparent_order(a_kind: f32, a_distance: f32, b_kind: f32, b_distance: f32) -> std::cmp::Ordering {
    let a_glass = (a_kind as u32 & 7) == 3;
    let b_glass = (b_kind as u32 & 7) == 3;
    b_glass.cmp(&a_glass).then_with(|| b_distance.total_cmp(&a_distance))
}

pub(super) fn shows(p: &PartDraw) -> bool {
    p.alpha > 0.0
}

pub(super) fn shows_for(p: &PartDraw, highlighted_glass: bool) -> bool {
    p.alpha > 0.0 || (highlighted_glass && p.material_id == 1568 && p.material == 3.0)
}

pub(super) fn radius_of(p: &PartDraw) -> f32 {
    let r = p.size.length() * 0.5;
    if custom::moves(p.shader) {
        // (as far as custom_shader/part.wgsl lets a point go)
        return r + renge_core::mech::SHADER_MOVE_STUDS + renge_core::mech::SHADER_MOVE_SHARE * 2.0 * r;
    }
    r
}

/// The camera is inside the part's box.
pub(super) fn camera_inside(p: &PartDraw, cam: Vec3) -> bool {
    let local = p.xf.rot.transpose() * (cam - p.xf.pos);
    local.abs().cmple(p.size * 0.5).all()
}

/// Sort / batch key: mesh slot, then texture and the game's shader above it.
pub(super) fn draw_key(p: &PartDraw) -> (usize, usize) {
    (
        mesh_slot(p),
        if p.tex_mode == TexMode::None {
            0
        } else {
            p.texture.unwrap_or(0) as usize
        } | custom::place(p.shader) << SHADER_BITS,
    )
}

pub(super) const SHADER_BITS: u32 = 22;

/// The texture of a key's second half.
pub(super) fn key_tex(k: usize) -> usize {
    k & ((1 << SHADER_BITS) - 1)
}

/// The place of its game's shader (custom_shader/gpu.rs), 0 for none.
pub(super) fn key_shader(k: usize) -> usize {
    k >> SHADER_BITS
}

pub(super) const DECAL_TEX_MODE: f32 = 2.0;
pub(super) const CUTOUT_TEX_MODE: f32 = 4.0;

pub(super) fn tex_mode(p: &PartDraw) -> f32 {
    match (p.tex_mode, p.texture) {
        (_, None) | (TexMode::None, _) => 0.0,
        (TexMode::Over, Some(_)) => 1.0,
        (TexMode::Decal, Some(_)) => DECAL_TEX_MODE,
        (TexMode::Opaque, Some(_)) => 3.0,
        (TexMode::Cutout, Some(_)) => CUTOUT_TEX_MODE,
        (TexMode::OpaqueTinted, Some(_)) => 5.0,
        (TexMode::TintMask, Some(_)) => 6.0,
    }
}

// Studio 0.750: apply phase after scaling the union UV.
// Reuse the duplicate scale slot to retain the projection tag.
pub(super) fn material_transform(uvt: [f32; 4], union: bool, [du, dv]: [f32; 2]) -> [f32; 4] {
    if union {
        [uvt[0], du, dv, uvt[3]]
    } else {
        [uvt[0], uvt[1], du, dv]
    }
}

/// InstanceRaw.extra.y bit for CastShadow false (vs_shadow drops the part).
pub(super) const NO_SHADOW_BIT: u32 = 1 << 19;

// selects PlasticReflection only for 256/272; tiled
// materials (including Metal) keep their texture-driven metalness/roughness.
pub fn material_reflectance(material: u32, reflectance: f32) -> f32 {
    match material {
        256 | 272 | 1568 if reflectance.is_finite() => reflectance,
        _ => 0.0,
    }
}

/// InstanceRaw.size.w: part_vertex.wgsl `in_front`.
pub(super) fn front_depth(p: &PartDraw) -> f32 {
    if p.front { renge_core::mech::FRONT_DEPTH } else { 0.0 }
}

pub(super) fn to_raw(p: &PartDraw) -> InstanceRaw {
    let r = p.xf.rot;
    let pos = p.xf.pos;
    InstanceRaw {
        r0: [r.x_axis.x, r.x_axis.y, r.x_axis.z, pos.x],
        r1: [r.y_axis.x, r.y_axis.y, r.y_axis.z, pos.y],
        r2: [r.z_axis.x, r.z_axis.y, r.z_axis.z, pos.z],
        // w: where the depths it is drawn at begin, 0 for its own (`in_front`)
        size: [p.size.x, p.size.y, p.size.z, front_depth(p)],
        color: [
            p.color[0], p.color[1], p.color[2],
            // scene::part_draw halves finite ForceField opacity; values > 1.5 mark shadow-only -inf ForceField.
            if p.material_id == 1584 {
                if p.alpha > 1.5 { p.alpha } else { (p.alpha * 2.0).min(1.0) }
            } else {
                p.alpha
            },
        ],
        // y: placeholder (bit 0), the six surfaces (3 bits each above it)
        // and NO_SHADOW_BIT (CastShadow false).
        // x: the shading kind (0..7), 8 = map materials by the mesh UVs,
        // 16 × (material layer + 1).
        extra: [
            (if p.shader != 0 && (p.material_id == 1584 || p.material == 3.0) {
                // (glass and ForceField with a game's shader: a smooth surface to start from)
                2.0
            } else if p.material_id == 1584 {
                6.0
            } else {
                p.material
            })
                + if p.custom_mesh.is_some() { 8.0 } else { 0.0 }
                + 16.0 * (p.mat_layer + 1) as f32,
            (p.placeholder as u32 | p.surfaces << 1 | if p.cast_shadow { 0 } else { NO_SHADOW_BIT })
                as f32,
            // z: Reflectance.
            material_reflectance(p.material_id, p.reflectance),
            tex_mode(p),
        ],
        uvt: p.uvt,
        emissive: [p.emissive[0], p.emissive[1], p.emissive[2], p.tex_albedo],
        tint: match p.surface_tint {
            Some(c) => [c[0], c[1], c[2], 1.0],
            None => [1.0, 1.0, 1.0, 0.0],
        },
    }
}
