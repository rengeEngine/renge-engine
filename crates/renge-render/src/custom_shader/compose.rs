//! Puts a game's shader together with the engine's own: the game's names get
//! an ending so that they can't meet the engine's, and its loops a limit.

use std::collections::HashSet;

use renge_core::mech;
use renge_core::shader_class::Param;

use super::check::{self, Checked};
use super::text;

const ENDING: &str = "_ofgame";
const STOP: &str = " if (rg_tick()) { break; } ";

/// The branches of `//#if NAME` … `//#else` … `//#endif` for `on`; blocks
/// with other names are left as they are.
pub fn select(src: &str, name: &str, on: bool) -> String {
    let mut out = String::with_capacity(src.len());
    // For each open block: whether it's ours, and whether we're in its first branch.
    let mut open: Vec<(bool, bool)> = Vec::new();
    for line in src.split_inclusive('\n') {
        let word = line.trim();
        let ours = |open: &[(bool, bool)]| open.last().is_some_and(|b| b.0);
        if let Some(n) = word.strip_prefix("//#if ") {
            open.push((n == name, true));
            if n == name {
                continue;
            }
        } else if word == "//#else" && ours(&open) {
            if let Some(b) = open.last_mut() {
                b.1 = false;
            }
            continue;
        } else if word == "//#endif" && open.pop().is_some_and(|b| b.0) {
            continue;
        }
        if open.iter().all(|&(ours, first)| !ours || first == on) {
            out.push_str(line);
        }
    }
    out
}

/// One of a shader's programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The lit surface: `engine` is shaders/scene with CUSTOM_SURFACE on.
    Surface,
    /// Its shadows: shaders/scene as it is.
    Shadow,
    /// Over the whole picture; `engine` is screen.wgsl.
    Screen,
}

/// The whole program for the graphics driver.
pub fn compose(part: Part, engine: &str, user: &str, params: &[Param], checked: &Checked) -> String {
    let ours: HashSet<&str> = check::helpers().chain(["Params", "surface", "vertex", "screen"]).collect();
    let tokens = text::tokens(user).unwrap_or_default();
    let mut all = ours.clone();
    all.extend(text::top_names(&tokens).iter().map(|t| t.text));

    let mut glue = String::new();
    glue.push_str(&check::params_struct(params));
    glue.push_str("fn rg_load_params() {\n");
    for (k, p) in check::usable(params).enumerate() {
        glue.push_str(&check::load(p, k));
    }
    glue.push_str("}\n");
    for k in (0..4).filter(|k| checked.textures & (1 << k) != 0) {
        let n = k + 1;
        let group = if part == Part::Screen { 0 } else { 3 };
        glue.push_str(&format!("@group({group}) @binding({}) var rg_texture{n}: texture_2d<f32>;\n", 2 + k));
        // (vertex and shadows have no neighbouring pixels to pick a size by)
        if part == Part::Shadow {
            glue.push_str(&format!("fn texture{n}(uv: vec2<f32>) -> vec4<f32> {{ return textureSampleLevel(rg_texture{n}, rg_sampler, uv, 0.0); }}\n"));
        } else if part != Part::Screen {
            // (finer when the scene is drawn smaller than it is shown)
            glue.push_str(&format!("fn texture{n}(uv: vec2<f32>) -> vec4<f32> {{ return textureSampleBias(rg_texture{n}, rg_sampler, uv, rg_data.screen.w); }}\n"));
        } else {
            glue.push_str(&format!("fn texture{n}(uv: vec2<f32>) -> vec4<f32> {{ return textureSample(rg_texture{n}, rg_sampler, uv); }}\n"));
        }
        glue.push_str(&format!("fn texture{n}_level(uv: vec2<f32>, level: f32) -> vec4<f32> {{ return textureSampleLevel(rg_texture{n}, rg_sampler, uv, level); }}\n"));
    }
    // (one shader can hold both kinds: what only the other kind calls)
    match part {
        Part::Screen => glue.push_str("fn sunlight(world_position: vec3<f32>) -> f32 { return 1.0; }\n"),
        Part::Surface | Part::Shadow => {
            glue.push_str(
                "fn scene_color(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }\n\
                 fn scene_distance(uv: vec2<f32>) -> f32 { return 0.0; }\n\
                 fn scene_position(uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0); }\n",
            );
            if !checked.surface {
                glue.push_str("fn surface(in: SurfaceInput) -> Surface { return part_surface(in); }\n");
            }
            if !checked.vertex {
                glue.push_str("fn vertex(in: VertexInput) -> vec3<f32> { return in.position; }\n");
            }
            glue.push_str(&select(include_str!("part.wgsl"), "RG_SHADOW", part == Part::Shadow));
        }
    }

    let mut out = String::with_capacity(engine.len() + user.len() + 32 * 1024);
    out.push_str("diagnostic(off, derivative_uniformity);\n");
    match part {
        // (its names are the prelude's own)
        Part::Screen => out.push_str(&text::rewrite(engine, &ours, ENDING, None)),
        // The scene behind glass and Neon isn't bound for these parts.
        Part::Surface => out.push_str(&engine.replace(GLASS, "scene = vec4<f32>(0.0);").replace(NEON, "return see_out(c, a, a);")),
        Part::Shadow => out.push_str(engine),
    }
    out.push_str(&format!(
        "\nconst RG_PARAMS: u32 = {}u;\nconst RG_LOOP_TURNS: u32 = {}u;\nconst RG_MOVE_STUDS: f32 = {:?};\nconst RG_MOVE_SHARE: f32 = {:?};\n\
         const RG_MOVES: bool = {};\nconst RG_BLENDS: bool = {};\nconst RG_HOLES: bool = {};\nconst RG_DISTANCE: bool = {};\n",
        mech::SHADER_PARAMS,
        checked.turns(),
        mech::SHADER_MOVE_STUDS,
        mech::SHADER_MOVE_SHARE,
        checked.vertex,
        checked.blends,
        checked.holes(),
        checked.uses_distance,
    ));
    out.push_str(&text::rewrite(check::prelude(), &ours, ENDING, None));
    out.push_str(&text::rewrite(&glue, &ours, ENDING, None));
    out.push_str(&text::rewrite(user, &all, ENDING, Some(STOP)));
    out.push('\n');
    out
}

/// What of shaders/scene reads the scene behind a part (group 2).
const GLASS: &str = "scene = glass_scene_at(pd.rel, n, alpha);";
const NEON: &str = "return neon_over_scene(c, a, in.clip.xy);";

/// screen.wgsl for pictures of `samples` samples.
pub fn screen_engine(samples: u32) -> String {
    let src = include_str!("screen.wgsl");
    if samples > 1 { src.to_owned() } else { src.replace("texture_depth_multisampled_2d", "texture_depth_2d") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_wgpu::wgpu::naga;
    use renge_core::shader_class::TEMPLATES;

    fn valid(src: &str, what: &str) {
        let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{what}: {}", e.emit_to_string(src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{what}: {}", e.emit_to_string(src)));
    }

    /// Every way the engine's shader comes: (reduced, tight, storage lights, full materials, samples).
    const WAYS: [(bool, bool, bool, bool, u32); 4] =
        [(false, false, true, true, 4), (false, false, false, true, 1), (true, false, false, false, 1), (true, true, false, false, 1)];

    fn try_all(user: &str, params: &[Param], what: &str) {
        let c = check::check(user, params).unwrap_or_else(|m| panic!("{what}: {m}"));
        for (reduced, tight, storage, full, samples) in WAYS {
            if c.surface || c.vertex {
                for (part, custom) in [(Part::Surface, true), (Part::Shadow, false)] {
                    let engine = crate::render::part_shader_source(reduced, tight, storage, full, samples, custom);
                    valid(&compose(part, &engine, user, params, &c), what);
                    if samples == 1 {
                        valid(&compose(part, &crate::gpu_caps::gl_shader(&engine), user, params, &c), what);
                    }
                }
            }
            if c.screen {
                let engine = screen_engine(samples);
                valid(&compose(Part::Screen, &engine, user, params, &c), what);
                if samples == 1 {
                    valid(&compose(Part::Screen, &crate::gpu_caps::gl_shader(&engine), user, params, &c), what);
                }
            }
        }
    }

    #[test]
    fn every_template_fits_the_engine() {
        crate::with_shader_stack(|| {
            for t in TEMPLATES {
                try_all(t.source, &t.params(), t.name);
            }
        });
    }

    #[test]
    fn names_the_engine_uses_are_free_to_use() {
        // (g, sq, tex, fog_amount, PartIn … are shaders/scene's; a param named like a helper)
        let user = "const g = 2.0;\nstruct PartIn { tex: f32, noise: f32 }\nvar<private> seen: f32;\n\
            fn sq(tex: f32) -> f32 { var p = PartIn(tex, noise(vec2f(tex))); for (var i = 0; i < 4; i++) { p.noise += fog_amount(p.tex); } return p.noise * g; }\n\
            fn fog_amount(rg_data: f32) -> f32 { let noise = rg_data; return noise; }\n\
            fn vertex(in: VertexInput) -> vec3f { return in.position + in.normal * sq(TIME) * params.noise; }\n\
            fn surface(in: SurfaceInput) -> Surface { var s = part_surface(in); seen = sq(in.uv.x); s.color *= seen + texture1(in.uv).r + texture4_level(in.uv, 1.0).r; s.alpha = params.alpha; return s; }\n\
            fn screen(in: ScreenInput) -> vec4f { return scene_color(in.uv) * sq(in.uv.x) + texture2(in.uv) * scene_distance(in.uv); }";
        let number = |n: &str| Param { name: n.into(), kind: renge_core::shader_class::ParamKind::Number, value: [0.0; 4] };
        crate::with_shader_stack(|| try_all(user, &[number("noise"), number("alpha")], "names"));
    }

    #[test]
    fn what_reads_the_scene_is_taken_out() {
        let engine = crate::render::part_shader_source(false, false, true, true, 4, true);
        assert!(engine.contains(GLASS) && engine.contains(NEON));
        let t = &TEMPLATES[1];
        let c = check::check(t.source, &t.params()).unwrap();
        let src = compose(Part::Surface, &engine, t.source, &t.params(), &c);
        assert!(!src.contains(GLASS) && !src.contains(NEON));
    }
}
