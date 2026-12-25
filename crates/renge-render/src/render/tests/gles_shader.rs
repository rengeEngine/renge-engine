use super::*;
use wgpu::naga;

fn compile_gles(wgsl: &str, stage: naga::ShaderStage, entry: &str, version: u16) -> String {
    let module = naga::front::wgsl::parse_str(wgsl)
        .unwrap_or_else(|e| panic!("WGSL parse failed for {entry}: {}", e.emit_to_string(wgsl)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("WGSL validate failed for {entry}: {e:?}"));
    let (module, info) = naga::back::pipeline_constants::process_overrides(
        &module,
        &info,
        Some((stage, entry)),
        &Default::default(),
    )
    .unwrap_or_else(|e| panic!("override resolution failed for {entry}: {e:?}"));
    let mut glsl = String::new();
    let opts = naga::back::glsl::Options {
        version: naga::back::glsl::Version::new_gles(version),
        ..Default::default()
    };
    let pipe = naga::back::glsl::PipelineOptions {
        shader_stage: stage,
        entry_point: entry.to_string(),
        multiview: None,
    };
    let mut writer = naga::back::glsl::Writer::new(
        &mut glsl,
        &module,
        &info,
        &opts,
        &pipe,
        naga::proc::BoundsCheckPolicies::default(),
    )
    .unwrap_or_else(|e| panic!("GLSL ES {version} writer init failed for {entry}: {e:?}"));
    writer
        .write()
        .unwrap_or_else(|e| panic!("GLSL ES {version} write failed for {entry}: {e:?}"));
    glsl
}

fn count_samplers(glsl: &str) -> usize {
    glsl.lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("uniform ") && t.contains("sampler")
            })
            .count()
    }

    #[test]
    fn free_list_coalesces_and_reuses_best_fit() {
        let mut fl = FreeList::new(100, 0);
        let a = fl.alloc_best_fit(20).unwrap();
        let b = fl.alloc_best_fit(30).unwrap();
        let c = fl.alloc_best_fit(10).unwrap();
        assert_eq!((a, b, c), (0, 20, 50));
        assert_eq!(fl.used, 60);
        fl.free(a, 20);
        fl.free(c, 10);
        let d = fl.alloc_best_fit(15).unwrap();
        assert_eq!(d, 0);
        fl.free(b, 30);
        fl.free(d, 15);
        assert_eq!(fl.used, 0);
        assert_eq!(fl.ranges, vec![(0, 100)]);
    }

    #[test]
    fn spatial_chunk_map_invariants_and_culling() {
        #[derive(Clone, Copy, Debug)]
        struct BoxItem {
            id: u32,
            lo: Vec3,
            hi: Vec3,
        }
        impl ChunkBounds for BoxItem {
            fn bounds(&self) -> (Vec3, Vec3) {
                (self.lo, self.hi)
            }
        }
        let mut m: SpatialChunkMap<[i32; 3], BoxItem> = SpatialChunkMap::default();
        for x in -3..=3 {
            for z in -3..=3 {
                let lo = Vec3::new(x as f32 * 128.0, 0.0, z as f32 * 128.0);
                let hi = lo + Vec3::splat(128.0);
                m.insert([x, 0, z], BoxItem { id: ((x + 3) * 7 + (z + 3)) as u32, lo, hi });
            }
        }
        assert_eq!(m.len(), 49);
        m.insert([0, 0, 0], BoxItem { id: 999, lo: Vec3::new(10.0, 0.0, 10.0), hi: Vec3::new(120.0, 64.0, 120.0) });
        m.insert([1, 0, 1], BoxItem { id: 888, lo: Vec3::new(2000.0, 0.0, 2000.0), hi: Vec3::new(2128.0, 64.0, 2128.0) });
        for x in -3..=-1 {
            for z in -3..=-1 {
                assert!(m.remove(&[x, 0, z]).is_some());
            }
        }
        assert_eq!(m.len(), 40);
        for (k, &idx) in &m.map {
            assert_eq!(m.keys[idx as usize], *k);
            let (ci, pos) = m.locs[idx as usize];
            assert_eq!(m.cells[ci as usize].indices[pos as usize], idx);
        }
        let cam = Vec3::new(0.0, 50.0, 0.0);
        let proj = Mat4::perspective_rh(60f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0);
        let view = Mat4::look_to_rh(Vec3::ZERO, Vec3::new(0.8, -0.2, 0.6).normalize(), Vec3::Y);
        let planes = frustum(proj * view);
        let mut hier: Vec<u32> = Vec::new();
        m.for_each_visible(&planes, cam, Vec3::ZERO, Some(600.0), |_, item| {
            if box_distance(cam, item.lo, item.hi) <= 600.0 {
                hier.push(item.id);
            }
        });
        let mut brute: Vec<u32> = m
            .values()
            .filter(|item| box_visible_rel(&planes, cam, item.lo, item.hi) && box_distance(cam, item.lo, item.hi) <= 600.0)
            .map(|item| item.id)
            .collect();
        hier.sort_unstable();
        brute.sort_unstable();
        assert_eq!(hier, brute);
    }

    #[test]
    fn tight_bindings_fragment_shaders_fit_13_units() {
        // Test both GLES 3.00 (no SSBOs) and GLES 3.20 (SSBOs enabled)
        // using `gl_shader` directly so any missing GLES rewrite (such as
        // `textureNumLevels`) fails here.
        for (storage_lights, gles_ver) in [(false, 300u16), (true, 320u16)] {
            let src = shader_source(true, true, storage_lights, false)
                .replace("const VIEWPORT_SAMPLES: i32 = 4;", "const VIEWPORT_SAMPLES: i32 = 1;");
        let gl_src = crate::gpu_caps::gl_shader(&single_sample_shader(src));
        for entry in [
            "fs_part",
            "fs_part_enc",
            "fs_part_cutout_test",
            "fs_part_opaque_low",
            "fs_part_opaque_shadowed",
            "fs_decal_low_enc",
            "fs_decal_low_shadowed_enc",
            "fs_terrain",
            "fs_terrain_enc",
            "fs_grass",
            "fs_water",
                "fs_sky",
            "fs_post",
            "fs_ssao_down",
            "fs_ssao",
            "fs_ssao_blur_x",
            "fs_ssao_blur_y",
            "fs_ssao_apply",
        ] {
            let glsl = compile_gles(&gl_src, naga::ShaderStage::Fragment, entry, gles_ver);
            let n = count_samplers(&glsl);
            assert!(
                n <= 13,
                "tight GLES {gles_ver} fragment shader `{entry}` (storage={storage_lights}) uses {n} texture image units (> 13)"
            );
            // No non-const local vector arrays: some drivers
            // define no default precision for them (top-level
            // `const` tables are fine).
            for line in glsl.lines() {
                let t = line.trim();
                if t.starts_with("const ") {
                    continue;
                }
                assert!(
                    !t.contains("vec4[") && !t.contains("vec3[") && !t.contains("vec2["),
                    "fragment shader `{entry}` emitted non-const GLES vec array: {t}"
                );
                assert!(
                    !t.starts_with("invariant "),
                    "fragment shader `{entry}` emitted illegal GLES `invariant` input qualifier: {t}"
                );
            }
        }
        for entry in [
            "vs_part",
            "vs_terrain",
            "vs_terrain_depth",
            "vs_terrain_shadow",
            "vs_terrain_wireframe",
            "vs_grass",
            "vs_grass_shadow",
            "vs_water",
                "vs_terrain_water",
            "vs_terrain_water_wireframe",
            "vs_sky",
            "vs_post",
            "vs_line",
        ] {
            let glsl = compile_gles(&gl_src, naga::ShaderStage::Vertex, entry, gles_ver);
            assert!(!glsl.is_empty());
        }
    }
}

#[test]
fn gles320_shaders_pass_glslang_validator() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if Command::new("glslangValidator").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() {
        return;
    }
    let check = |label: &str, stage: naga::ShaderStage, glsl: &str| {
        let ext = match stage {
            naga::ShaderStage::Vertex => "vert",
            naga::ShaderStage::Fragment => "frag",
            naga::ShaderStage::Compute => "comp",
            _ => unreachable!(),
        };
        let mut child = Command::new("glslangValidator")
                .args(["--stdin", "-S", ext])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn glslangValidator");
            child.stdin.as_mut().unwrap().write_all(glsl.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            if !out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                panic!("glslangValidator failed for {label} ({ext}):\n{stdout}\n{stderr}\n--- GLSL ---\n{glsl}");
        }
    };
    for (storage_lights, gles_ver) in [(false, 300u16), (true, 320u16)] {
        let src = shader_source(true, true, storage_lights, false)
            .replace("const VIEWPORT_SAMPLES: i32 = 4;", "const VIEWPORT_SAMPLES: i32 = 1;");
        let gl_src = crate::gpu_caps::gl_shader(&single_sample_shader(src));
        for entry in [
            "vs_part",
            "vs_terrain",
            "vs_terrain_depth",
            "vs_terrain_shadow",
            "vs_terrain_wireframe",
            "vs_grass",
            "vs_grass_shadow",
            "vs_water",
                "vs_terrain_water",
            "vs_terrain_water_wireframe",
            "vs_sky",
            "vs_post",
            "vs_line",
        ] {
            let glsl = compile_gles(&gl_src, naga::ShaderStage::Vertex, entry, gles_ver);
            check(&format!("shaders/scene:{entry} (ES {gles_ver}, ssbo={storage_lights})"), naga::ShaderStage::Vertex, &glsl);
        }
        for entry in [
            "fs_part",
            "fs_part_enc",
            "fs_part_cutout_test",
            "fs_part_opaque_low",
            "fs_part_opaque_shadowed",
            "fs_decal_low_enc",
            "fs_decal_low_shadowed_enc",
            "fs_terrain",
            "fs_terrain_enc",
            "fs_grass",
            "fs_water",
                "fs_sky",
            "fs_post",
            "fs_line",
            "fs_ssao_down",
            "fs_ssao",
            "fs_ssao_blur_x",
            "fs_ssao_blur_y",
            "fs_ssao_apply",
        ] {
            let glsl = compile_gles(&gl_src, naga::ShaderStage::Fragment, entry, gles_ver);
            check(&format!("shaders/scene:{entry} (ES {gles_ver}, ssbo={storage_lights})"), naga::ShaderStage::Fragment, &glsl);
        }
    }
    let postfx_src = crate::gpu_caps::gl_shader(include_str!("../../postfx.wgsl"));
    for gles_ver in [300u16, 320u16] {
        check(&format!("postfx:vs_post (ES {gles_ver})"), naga::ShaderStage::Vertex, &compile_gles(&postfx_src, naga::ShaderStage::Vertex, "vs_post", gles_ver));
        for entry in ["fs_bloom_extract", "fs_bloom_down", "fs_bloom_up", "fs_sunrays_march", "fs_sunrays_radial", "fs_blur_down", "fs_fx_composite", "fs_blur_1d", "fs_dof_cheap", "fs_dof_down_v", "fs_dof_coc_filter", "fs_dof_edge_fatten", "fs_dof_fixup_coc", "fs_dof_bokeh_far", "fs_dof_bokeh_near", "fs_dof_tent", "fs_image_process", "fs_fxaa"] {
            check(&format!("postfx:{entry} (ES {gles_ver})"), naga::ShaderStage::Fragment, &compile_gles(&postfx_src, naga::ShaderStage::Fragment, entry, gles_ver));
        }
        let combined = format!("{}\n{}", include_str!("../../postfx.wgsl"), include_str!("../../postfx_depth.wgsl"))
            .replace("texture_depth_multisampled_2d", "texture_depth_2d");
        let depth_src = crate::gpu_caps::gl_shader(&combined);
        for entry in ["fs_sunrays_depth", "fs_dof_cheap_prep", "fs_dof_far_down_h", "fs_dof_near_down_h", "fs_dof_resolve_far", "fs_dof_resolve_near"] {
            check(&format!("postfx_depth:{entry} (ES {gles_ver})"), naga::ShaderStage::Fragment, &compile_gles(&depth_src, naga::ShaderStage::Fragment, entry, gles_ver));
        }
        let base = single_sample_shader(
            shader_source(true, true, gles_ver >= 320, false)
                .replace("const VIEWPORT_SAMPLES: i32 = 4;", "const VIEWPORT_SAMPLES: i32 = 1;"),
        );
        let clouds_src = crate::gpu_caps::gl_shader(&single_sample_shader(crate::clouds::shader(&base)));
        for (stage, entry) in [
            (naga::ShaderStage::Vertex, "vs_clouds"),
            (naga::ShaderStage::Fragment, "fs_clouds_bsm"),
            (naga::ShaderStage::Fragment, "fs_clouds_cover"),
                (naga::ShaderStage::Fragment, "fs_clouds_wind"),
            (naga::ShaderStage::Fragment, "fs_clouds_up"),
            (naga::ShaderStage::Fragment, "fs_clouds_sky"),
        ] {
            check(&format!("clouds:{entry} (ES {gles_ver})"), stage, &compile_gles(&clouds_src, stage, entry, gles_ver));
        }
        let ff_src = crate::gpu_caps::gl_shader(&crate::forcefield::shader_source(1));
        for (stage, entry) in [
            (naga::ShaderStage::Vertex, "vs_shell"),
            (naga::ShaderStage::Fragment, "fs_shell"),
            (naga::ShaderStage::Vertex, "vs_vortex"),
            (naga::ShaderStage::Fragment, "fs_vortex"),
            (naga::ShaderStage::Vertex, "vs_sparkle"),
            (naga::ShaderStage::Fragment, "fs_sparkle"),
        ] {
            check(&format!("forcefield:{entry} (ES {gles_ver})"), stage, &compile_gles(&ff_src, stage, entry, gles_ver));
        }
        for (kind, mip_src, is_array) in [
            ("mipgen_2d", egui_wgpu::mipgen::MIPGEN_2D_WGSL, false),
            ("mipgen_array", egui_wgpu::mipgen::MIPGEN_ARRAY_WGSL, true),
        ] {
            check(&format!("{kind}:vs (ES {gles_ver})"), naga::ShaderStage::Vertex, &compile_gles(mip_src, naga::ShaderStage::Vertex, "vs", gles_ver));
            for entry in ["fs_linear", "fs_srgb", "fs_srgb_alpha", "fs_squared", "fs_premul_srgb", "fs_straight_srgb"] {
                let glsl = compile_gles(mip_src, naga::ShaderStage::Fragment, entry, gles_ver);
                if is_array {
                    assert!(glsl.contains("sampler2DArray"), "{kind}:{entry} (ES {gles_ver}) must bind sampler2DArray:\n{glsl}");
                    assert!(!glsl.contains("sampler2D "), "{kind}:{entry} (ES {gles_ver}) must not bind sampler2D:\n{glsl}");
                }
                for line in glsl.lines() {
                    let t = line.trim();
                    if !t.starts_with("const ") {
                        assert!(
                            !t.contains("vec4[") && !t.contains("vec3[") && !t.contains("vec2["),
                            "{kind}:{entry} (ES {gles_ver}) emitted non-const vec array: {t}"
                        );
                    }
                }
                check(&format!("{kind}:{entry} (ES {gles_ver})"), naga::ShaderStage::Fragment, &glsl);
            }
        }
    }
}

#[test]
fn postfx_gles300_no_mali_s0032_vec_arrays() {
    let src = crate::gpu_caps::gl_shader(include_str!("../../postfx.wgsl"));
    for gles_ver in [300u16, 320u16] {
        let vs = compile_gles(&src, naga::ShaderStage::Vertex, "vs_post", gles_ver);
        for line in vs.lines() {
            let t = line.trim();
            if t.starts_with("const ") {
                continue;
            }
            assert!(
                !t.contains("vec2["),
                "vs_post emitted non-const vec2 array on GLES {gles_ver}: {t}"
            );
        }
        for entry in [
            "fs_bloom_extract",
            "fs_bloom_down",
            "fs_bloom_up",
            "fs_sunrays_march",
            "fs_sunrays_radial",
            "fs_blur_down",
            "fs_fx_composite",
            "fs_blur_1d",
            "fs_dof_cheap",
            "fs_dof_down_v",
            "fs_dof_coc_filter",
                "fs_dof_edge_fatten",
            "fs_dof_fixup_coc",
            "fs_dof_bokeh_far",
                "fs_dof_bokeh_near",
            "fs_dof_tent",
            "fs_image_process",
            "fs_fxaa",
        ] {
            let glsl = compile_gles(&src, naga::ShaderStage::Fragment, entry, gles_ver);
            assert!(!glsl.is_empty());
            if entry == "fs_dof_fixup_coc" {
                for line in glsl.lines() {
                    assert!(
                        !line.contains("vec2[4]"),
                        "fs_dof_fixup_coc still emitted vec2[4]: {line}"
                    );
                }
            }
        }
        let combined = format!(
            "{}\n{}",
            include_str!("../../postfx.wgsl"),
            include_str!("../../postfx_depth.wgsl")
        )
        .replace("texture_depth_multisampled_2d", "texture_depth_2d");
        let depth_src = crate::gpu_caps::gl_shader(&combined);
        for entry in [
            "fs_sunrays_depth",
            "fs_dof_cheap_prep",
            "fs_dof_far_down_h",
            "fs_dof_near_down_h",
            "fs_dof_resolve_far",
                "fs_dof_resolve_near",
        ] {
            let glsl = compile_gles(&depth_src, naga::ShaderStage::Fragment, entry, gles_ver);
            assert!(!glsl.is_empty());
        }
    }
}
