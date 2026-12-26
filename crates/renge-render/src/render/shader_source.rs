//! Puts the shader's text together for a set of bindings, a detail level and the constants of `mech`.

use super::*;

/// The frame-wide conditions fs_part branches on (shaders/scene SPEC_MASK).
pub(super) fn spec_mask(g: &Globals) -> u32 {
    u32::from(g.perf[0] < 0.5)
        | u32::from(g.perf[0] < 1.5) << 1
        | u32::from(g.perf[3] > 0.5) << 2
        | u32::from(g.lamp1[3] > 1.5) << 3
        | u32::from(g.sun_color[3] > 0.5) << 4
        | u32::from(g.env_spec[2] > 0.5) << 5
}

/// An opaque part pipeline over fs_part with `constants` (the opaque
/// pipelines' state: depth write, Greater, no blend).
/// The viewport shader with part_shade's specialisation constants set
/// (shaders/scene SPEC_*; the debug views always kept, see ViewportPipelines).
pub(super) fn spec_source(base: &str, textured: bool, special_kinds: bool, mask: Option<u32>) -> String {
    let mut s = base
        .replace("const SPEC_TEXTURED: bool = true;", &format!("const SPEC_TEXTURED: bool = {textured};"))
        .replace("const SPEC_SPECIAL_KINDS: bool = true;", &format!("const SPEC_SPECIAL_KINDS: bool = {special_kinds};"));
    if let Some(m) = mask {
        s = s
            .replace("const SPEC_GLOBALS: bool = false;", "const SPEC_GLOBALS: bool = true;")
            .replace("const SPEC_MASK: u32 = 0u;", &format!("const SPEC_MASK: u32 = {m}u;"));
    }
    s
}

/// Single-sample textures take a mip level in place of the sample index.
/// Depth readers that already use index zero need only the type change.
pub(crate) fn single_sample_shader(source: String) -> String {
    source
        .replace("texture_depth_multisampled_2d", "texture_depth_2d")
        .replace("texture_multisampled_2d<f32>", "texture_2d<f32>")
        .replace(", @builtin(sample_index) s: u32", "")
        .replace("vec2<i32>(p.xy), i32(s)", "vec2<i32>(p.xy), 0")
        .replace("textureLoad(ssao_depth_ms, pixel, i)", "textureLoad(ssao_depth_ms, pixel, 0)")
        .replace("textureLoad(ssao_depth_ms, p, sample)", "textureLoad(ssao_depth_ms, p, 0)")
}

/// shaders/scene's `//#if FULL_BINDINGS` / `//#if STANDARD_BINDINGS` /
/// `//#if STORAGE_LIGHTS` / `//#if FULL_MAT_PARAMS` / `//#else` / `//#endif`
/// blocks: the first branch when the flag is on, the second when off.
/// The full source is shaders/scene's code unchanged.
pub(super) fn select_bindings(
    src: &str,
    reduced: bool,
    tight: bool,
    storage_lights: bool,
    full_mat: bool,
    pixel_probe: bool,
) -> String {
    let mut out = String::with_capacity(src.len());
    // Active block: Some((flag_enabled, in_then_branch)).
    let mut branch: Option<(bool, bool)> = None;
    for line in src.split_inclusive('\n') {
        match line.trim() {
            "//#if FULL_BINDINGS" => {
                assert!(branch.is_none(), "nested //#if");
                branch = Some((!reduced && !tight, true));
                continue;
            }
            "//#if STANDARD_BINDINGS" => {
                assert!(branch.is_none(), "nested //#if");
                branch = Some((!tight, true));
                continue;
            }
            "//#if STORAGE_LIGHTS" => {
                assert!(branch.is_none(), "nested //#if");
                branch = Some((storage_lights, true));
                continue;
            }
            "//#if FULL_MAT_PARAMS" => {
                assert!(branch.is_none(), "nested //#if");
                branch = Some((full_mat, true));
                continue;
            }
            "//#if PIXEL_PROBE" => {
                assert!(branch.is_none(), "nested //#if");
                branch = Some((pixel_probe, true));
                continue;
            }
            "//#else" => {
                let (flag, in_then) = branch.expect("//#else without //#if");
                assert!(in_then, "duplicate //#else");
                branch = Some((flag, false));
                continue;
            }
            "//#endif" => {
                assert!(branch.is_some(), "//#endif without //#if");
                branch = None;
                continue;
            }
            _ => {}
        }
        if branch.is_none_or(|(flag, in_then)| flag == in_then) {
            out.push_str(line);
        }
    }
    assert!(branch.is_none(), "unterminated //#if");
    out
}

pub(super) fn shader_source(reduced: bool, tight: bool, storage_lights: bool, full_mat: bool) -> String {
    shader_source_opt(reduced, tight, storage_lights, full_mat, false)
}

pub(super) fn shader_source_opt(
    reduced: bool,
    tight: bool,
    storage_lights: bool,
    full_mat: bool,
    pixel_probe: bool,
) -> String {
    let src = crate::custom_shader::compose::select(&shader_source_all(), "CUSTOM_SURFACE", false);
    select_bindings(&src, reduced, tight, storage_lights, full_mat, pixel_probe)
}

/// shaders/scene for a game's own shader to be put into (custom_shader/compose.rs).
pub(crate) fn part_shader_source(reduced: bool, tight: bool, storage_lights: bool, full_mat: bool, samples: u32, custom: bool) -> String {
    let src = crate::custom_shader::compose::select(&shader_source_all(), "CUSTOM_SURFACE", custom);
    let src = select_bindings(&src, reduced, tight, storage_lights, full_mat, false)
        .replace("const VIEWPORT_SAMPLES: i32 = 4;", &format!("const VIEWPORT_SAMPLES: i32 = {samples};"));
    if samples == 1 { single_sample_shader(src) } else { src }
}

pub(super) fn shader_source_all() -> String {
    let grass = format!("const GRASS_RADIUS: f32 = {:?};\nconst GRASS_FADE_LEN: f32 = {:?};\nconst GRASS_NEAR_RADIUS: f32 = {:?};\nconst GRASS_NEAR_FADE_LEN: f32 = {:?};\n", renge_core::mech::GRASS_RADIUS, renge_core::mech::GRASS_FADE_LEN, renge_core::mech::GRASS_NEAR_RADIUS, renge_core::mech::GRASS_NEAR_FADE_LEN);
    use renge_core::mech as m;
    let [a, b, c, d, e] = m::TONE_CURVE;
    format!(
        "{}const SUN_DIST: f32 = {:?};\nconst HYBRID_LERP_SLOPE: f32 = {:?};\nconst TONE_A: f32 = {a:?};\nconst TONE_B: f32 = {b:?};\nconst TONE_C: f32 = {c:?};\nconst TONE_D: f32 = {d:?};\nconst TONE_E: f32 = {e:?};\nconst BLOOM_SIGMA_NARROW: f32 = {:?};\nconst BLOOM_SIGMA_WIDE: f32 = {:?};\nconst BLOOM_WIDE_SHARE: f32 = {:?};\nconst BLOOM_GAIN: f32 = {:?};\nconst BLOOM_MAX_RADIUS: i32 = {};\nconst ATMOS_BAND_DEG: f32 = {:?};\nconst ATMOS_BAND_POW: f32 = {:?};\nconst ATMOS_BAND_FLOOR: f32 = {:?};\nconst ENV_SPEC_LOD_SPAN: f32 = {:?};\nconst LIGHTGRID_BORDER: f32 = {:?};\nconst LIGHTOCC_DENSITY: f32 = {:?};\nconst LIGHTOCC_START_VOXELS: f32 = {:?};\nconst LIGHTOCC_LIGHT_SKIP_VOXELS: f32 = {:?};\nconst LIGHTOCC_MAX_STEPS: f32 = {:?};\nconst ATMOS_T_EPS: f32 = {:?};\nconst ATMOS_FOG_MIP: f32 = {:?};\nconst ATMOS_ENV_CUBE_LEVELS: f32 = {:?};\nconst ENV_SPEC_FADE: f32 = {:?};\nconst ENV_ROUGH_BASE: f32 = {:?};\nconst ENV_ROUGH_SCALE: f32 = {:?};\nconst ENV_SPEC_MIP_PER_ROUGHNESS: f32 = {:?};\nconst ENV_REFLECT_UP_GAIN: f32 = {:?};\nconst SSAO_DEPTH_SCALE: f32 = {:?};\nconst SSAO_DEPTH_MAX: f32 = {:?};\nconst SSAO_RADIUS_K: f32 = {:?};\nconst SSAO_RADIUS_MIN_TEXELS: f32 = {:?};\nconst SSAO_RADIUS_MAX_TEXELS: f32 = {:?};\nconst SSAO_SAMPLES: u32 = {}u;\nconst SSAO_DEPTH_GAIN: f32 = {:?};\nconst SSAO_BLUR_K: f32 = {:?};\nconst SSAO_BLUR_DEPTH: f32 = {:?};\nconst SSAO_BLUR_DEPTH_MIN: f32 = {:?};\nconst SSAO_BLUR_DEPTH_MAX: f32 = {:?};\nconst SSAO_UPSAMPLE_DEPTH: f32 = {:?};\nconst EVSM_POS_EXP: f32 = {:?};\nconst EVSM_NEG_EXP: f32 = {:?};\nconst EVSM_SHADOW_BIAS: f32 = {:?};\nconst EVSM_BLEED_CUT: f32 = {:?};\nconst MIRROR_REACH: f32 = {:?};\nconst MIRROR_THICK: vec2<f32> = vec2<f32>({:?}, {:?});\nconst MIRROR_ROUGH: vec2<f32> = vec2<f32>({:?}, {:?});\nconst MIRROR_BACK: vec2<f32> = vec2<f32>({:?}, {:?});\nconst MIRROR_LEAST: vec2<f32> = vec2<f32>({:?}, {:?});\nconst MIRROR_SPREAD: f32 = {:?};\nconst MIRROR_EDGE: f32 = {:?};\n{}{}",
        format!("const BOUNCE_CELLS: vec3<i32> = vec3<i32>({}, {}, {});\nconst BOUNCE_OFFSET: f32 = {:?};\nconst BOUNCE_EDGE: f32 = {:?};\nconst BOUNCE_ASIDE: f32 = {:?};\n", m::BOUNCE_CELLS[0], m::BOUNCE_CELLS[1], m::BOUNCE_CELLS[2], m::BOUNCE_OFFSET, m::BOUNCE_EDGE, m::BOUNCE_ASIDE),
        m::SUN_DIST,
        m::HYBRID_LERP_SLOPE,
        m::BLOOM_SIGMAS_PX[0],
        m::BLOOM_SIGMAS_PX[1],
        m::BLOOM_WIDE_SHARE,
        m::BLOOM_GAIN,
        m::BLOOM_MAX_RADIUS,
        m::ATMOS_BAND_DEG,
        m::ATMOS_BAND_POW,
        m::ATMOS_BAND_FLOOR,
        m::ENV_SPEC_LOD_SPAN,
        m::LIGHTGRID_BORDER,
        m::LIGHTOCC_DENSITY,
        m::LIGHTOCC_START_VOXELS,
        m::LIGHTOCC_LIGHT_SKIP_VOXELS,
        m::LIGHTOCC_MAX_STEPS,
        m::ATMOS_T_EPS,
        m::ATMOS_FOG_MIP,
        m::ATMOS_ENV_CUBE_LEVELS,
        m::ENV_SPEC_FADE,
        m::ENV_ROUGH_BASE,
        m::ENV_ROUGH_SCALE,
        m::ENV_SPEC_MIP_PER_ROUGHNESS,
        m::ENV_REFLECT_UP_GAIN,
        m::SSAO_DEPTH_SCALE,
        m::SSAO_DEPTH_MAX,
        m::SSAO_RADIUS_K,
        m::SSAO_RADIUS_MIN_TEXELS,
        m::SSAO_RADIUS_MAX_TEXELS,
        m::SSAO_SAMPLES,
        m::SSAO_DEPTH_GAIN,
        m::SSAO_BLUR_K,
        m::SSAO_BLUR_DEPTH,
        m::SSAO_BLUR_DEPTH_MIN,
        m::SSAO_BLUR_DEPTH_MAX,
        m::SSAO_UPSAMPLE_DEPTH,
        m::EVSM_POS_EXP,
        m::EVSM_NEG_EXP,
        m::EVSM_SHADOW_BIAS,
        m::EVSM_BLEED_CUT,
        m::MIRROR_REACH,
        m::MIRROR_THICK[0],
        m::MIRROR_THICK[1],
        m::MIRROR_ROUGH[0],
        m::MIRROR_ROUGH[1],
        m::MIRROR_BACK[0],
        m::MIRROR_BACK[1],
        m::MIRROR_LEAST[0],
        m::MIRROR_LEAST[1],
        m::MIRROR_SPREAD,
        m::MIRROR_EDGE,
        format!("const FRONT_DEPTH: f32 = {:?};\nconst FRONT_LIT: f32 = {:?};\nconst CONTACT_REACH: f32 = {:?};\nconst CONTACT_STEPS: vec2<f32> = vec2<f32>({:?}, {:?});\nconst CONTACT_STEP_PX: f32 = {:?};\nconst CONTACT_THICK: vec2<f32> = vec2<f32>({:?}, {:?});\nconst CONTACT_PIXELS: vec2<f32> = vec2<f32>({:?}, {:?});\nconst CONTACT_LEAD: f32 = {:?};\nconst HAZE_CLUMP_SIZE: f32 = {:?};\nconst HAZE_DIM: f32 = {:?};\nconst HAZE_DIM_REACH: f32 = {:?};\nconst HAZE_LIT: f32 = {:?};\nconst HAZE_AROUND: f32 = {:?};\nconst HAZE_FORWARD: f32 = {:?};\n", m::FRONT_DEPTH, m::FRONT_LIT, m::CONTACT_REACH, m::CONTACT_STEPS[0], m::CONTACT_STEPS[1], m::CONTACT_STEP_PX, m::CONTACT_THICK[0], m::CONTACT_THICK[1], m::CONTACT_PIXELS[0], m::CONTACT_PIXELS[1], m::CONTACT_LEAD, m::HAZE_CLUMP_SIZE, m::HAZE_DIM, m::HAZE_DIM_REACH, m::HAZE_LIT, m::HAZE_AROUND, m::HAZE_FORWARD),
        format!("const TERRAIN_CAPTURE_ID: bool = {};\nconst TERRAIN_CAPTURE_NO_AO: bool = {};\nconst DETILE_LEVELS: f32 = {:?};\nconst DETILE_BLEND: vec2<f32> = vec2<f32>({:?}, {:?});\nconst WANG_CELLS: f32 = {:?};\nconst MATERIAL_DIFFUSE_FADE_DEPTH: f32 = {:?};\nconst MATERIAL_LQ_DIFFUSE_CUTOFF: f32 = {:?};\n{}{}", env_terrain_capture_id(), env_terrain_capture_no_ao(), m::DETILE_LEVELS, m::DETILE_BLEND[0], m::DETILE_BLEND[1], m::WANG_CELLS, m::MATERIAL_DIFFUSE_FADE_DEPTH, m::MATERIAL_LQ_DIFFUSE_CUTOFF, shadow_consts() + &relief_consts(), format!("{grass}{}{}{}", crate::motion::constants(), crate::shaders::SCENE, include_str!("../motion.wgsl")))
    )
}

/// Sun-shadow caster constants injected into `shaders/scene`.
pub(super) fn shadow_consts() -> String {
    format!("const SHADOW_CASTER_MIN_ALPHA: f32 = {:?};\n", renge_core::mech::SHADOW_CASTER_MIN_ALPHA)
}

/// How the engine's own materials look deep (shaders/scene `relief_shift`).
pub(super) fn relief_consts() -> String {
    use renge_core::mech as m;
    format!(
        "const RELIEF_FADE_DEPTH: f32 = {:?};\nconst RELIEF_STEPS_MIN: f32 = {:?};\nconst RELIEF_STEPS_MAX: f32 = {:?};\nconst RELIEF_MIN_SLOPE: f32 = {:?};\nconst RELIEF_STEPS_PER_PIXEL: f32 = {:?};\nconst RELIEF_MIN_PIXELS: f32 = {:?};\nconst RELIEF_MIN_SHARE: f32 = {:?};\n",
        m::RELIEF_FADE_DEPTH, m::RELIEF_STEPS_MIN, m::RELIEF_STEPS_MAX, m::RELIEF_MIN_SLOPE,
        m::RELIEF_STEPS_PER_PIXEL, m::RELIEF_MIN_PIXELS, m::RELIEF_MIN_SHARE,
    )
}
