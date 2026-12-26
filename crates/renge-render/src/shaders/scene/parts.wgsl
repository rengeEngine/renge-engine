// Parts at Medium and High.

// Specialisations of part_shade (render/ spec_source substitutes these
// constants in a separate module; plain consts here, not overrides: a module
// with overrides is translated again for every pipeline made from it): each
// is true by default (the paths taken at run time, as always); a pipeline that
// sets one false is only used for draws the CPU has checked never take that
// path, so the paths left compile to the same maths with fewer registers.
// SPEC_TEXTURED false: every instance has texture mode 0 (extra.w).
const SPEC_TEXTURED: bool = true;
// SPEC_SPECIAL_KINDS false: no glass (3), water (5) or ForceField (6) kind.
const SPEC_SPECIAL_KINDS: bool = true;
// SPEC_DEBUG_VIEWS false: the frame has no debug view (sky_rot.z <= 0.5).
const SPEC_DEBUG_VIEWS: bool = true;

fn part_shade(in: PartOut) -> vec4<f32> {
    // RENGE_PROBE_FLAT: the raster alone (overdraw, depth, MSAA), with no
    // shading: a measurement switch, not a quality level.
    if (g.perf.y > 0.5) {
        let flat_c = vec3<f32>(0.02, 0.03, 0.02);
        return vec4<f32>(select(flat_c, scene_enc(flat_c), ENC_OUT), 1.0);
    }
    let pd = unpack_part(in);
    let in_world = pd.world;
    let in_normal = pd.normal;
    let in_uv = pd.uv;
    let in_corner = pd.corner;
    let in_oblique = pd.oblique;
    let in_emissive_albedo = pd.emissive_albedo;
    // extra.x: shading kind (0..7), + 8 mesh-UV mapping, + 16 × (layer + 1).
    let code = u32(pd.extra.x + 0.5);
    let kind = f32(code & 7u);
    let layer = i32(code >> 4u) - 1;
    let is_glass = SPEC_SPECIAL_KINDS && kind == 3.0;
    // Modern Realistic lighting uses the HQ material variant even when
    // an old Technology property is absent (env_spec.z is legacy state).
    // GlassTransparentFS keeps the normal and roughness maps in Soft lighting.
    let material_lq = layer >= 0 && !is_glass && !spec_pred(32u, g.env_spec.z > 0.5) && spec_pred(16u, g.sun_color.w > 0.5);
    // Material map coordinate and its screen gradients (taken here, in
    // uniform control flow): the mesh's UVs, or the box face in studs.
    var muv = face_studs(pd.objn, in_corner, pd.size_y, in_oblique, pd.oblique_uv) * pd.mscale.xy + pd.mscale.zw;
    if ((code & 8u) != 0u) {
        muv = in_uv;
    }
    let mdx = dpdx(muv) * g.fog_color.w;
    let mdy = dpdy(muv) * g.fog_color.w;
    let wdx = dpdx(pd.rel) * g.fog_color.w;
    let wdy = dpdy(pd.rel) * g.fog_color.w;
    let udx = dpdx(in_uv) * g.fog_color.w;
    let udy = dpdy(in_uv) * g.fog_color.w;
    let ddx = dpdx(in_corner);
    let ddy = dpdy(in_corner);
    var geo_n = normalize(in_normal);
    // Two-sided meshes: light the side that faces the camera, whatever the
    // triangle winding (imported meshes wind either way).
    if (dot(geo_n, -pd.rel) < 0.0) { geo_n = -geo_n; }
    var n = geo_n;
    let vtint = sq(pd.vtint.rgb);
    var base = pd.color.rgb * vtint;
    var alpha = pd.color.a;
    // Studio's opaque pass ignores VARYING2.w and texel alpha (MeshPart
    // TextureID, SpecialMesh TextureId: transparent texels draw their RGB);
    // once scene.rs selects the translucent pass both multiply alpha
    // (2026-11-13 Studio quads,).
    let translucent = alpha < 0.999;
    if (translucent) {
        alpha = alpha * pd.vtint.a;
    }
    // Textures: 1 = over the part colour (mesh textures, clothing), 2 =
    // decal (its own alpha, tinted by Color3). Studio squares the raw texel
    // (× Color3) like every colour (DefaultUnifiedFlatOpaqueFS,
    // SurfaceAppearanceFS: (texture × VARYING2)²); the texture is stored
    // sRGB here (shared with GUI pipelines), so the sample is re-encoded to
    // its byte value, then squared. The part colour is squared already.
    // An untiled Decal clamps at the image's edges (a skinned mesh's
    // projection reaches past them: skin.rs decal_base); tiled Textures repeat.
    let mode = select(0u, u32(pd.extra.w + 0.5), SPEC_TEXTURED);
    var t_raw = vec3<f32>(1.0);
    var t = vec4<f32>(1.0);
    if (mode != 0u) {
        let decal_clamp = SPEC_TEXTURED && pd.decal_clamp;
        let edge_px = 0.5 / vec2<f32>(textureDimensions(tex));
        let suv = select(in_uv, clamp(in_uv, edge_px, vec2<f32>(1.0) - edge_px), decal_clamp);
        let t_s = textureSampleGrad(tex, tex_sampler, suv, udx, udy);
        t_raw = select(1.055 * pow(max(t_s.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055), 12.92 * t_s.rgb, t_s.rgb <= vec3<f32>(0.0031308));
        t = vec4<f32>(t_raw * t_raw, t_s.a);
    }
    if (SPEC_SPECIAL_KINDS && kind == 6.0) {
        if (alpha > 1.5) {
            discard;
        }
        // DefaultUnifiedForcefieldFS: the texture encodes pulse phase in
        // red (not albedo), with a minimum 5% rim coverage. No lighting.
        let view = normalize(g.cam_pos.xyz - in_world);
        let rim = 1.0 - clamp(2.0 * abs(dot(n, view)), 0.0, 1.0);
        let phase = abs(cos(0.3 * g.cam_pos.w) * cos(g.cam_pos.w));
        // Texture samplers decode sRGB; the pulse uses the original byte.
        let red = t_raw.r;
        let pulse = select(0.0, (1.0 - clamp(13.0 * abs(red - phase), 0.0, 1.0)) * t.a, mode != 0u && red > 0.0);
        let edge = max(rim, pulse);
        let cover = alpha * max(mix(pulse, 1.0, edge) * edge, 0.05);
        let fog = fog_amount(length(in_world - g.cam_pos.xyz));
        return see_out(apply_fog(base, fog_rgb_at(in_world), fog), cover, cover * (1.0 - fog));
    }
    // A SurfaceAppearance (Studio's SurfaceAppearanceFS): its Color
    // multiplies the raw texel (VARYING7, a per-instance constant), the
    // vertex colour only the part colour (VARYING2); every AlphaMode mixes
    // before squaring. Overlay: mix(VARYING2, texel x Color, a); Transparency:
    // texel x Color, alpha x a; TintMask: mix(texel, texel x Color, a).
    let surface = pd.tint.w > 0.5;
    let sa_raw = t_raw * pd.tint.rgb * sqrt(max(in_emissive_albedo, 0.0));
    if (mode == 1u && surface) {
        let under = sqrt(max(pd.color.rgb, vec3<f32>(0.0))) * pd.vtint.rgb;
        let raw = mix(under, sa_raw, t.a);
        base = raw * raw;
    } else if (mode == 1u) {
        base = mix(base, t.rgb * in_emissive_albedo * vtint, t.a);
    } else if (mode == 6u) {
        let raw = t_raw * mix(vec3<f32>(1.0), pd.tint.rgb, t.a) * sqrt(max(in_emissive_albedo, 0.0));
        base = raw * raw;
    } else if (mode == 2u) {
        base = t.rgb * base;
        alpha = alpha * t.a;
    } else if (mode == 3u) {
        base = t.rgb * in_emissive_albedo * vtint;
        if (translucent) { alpha = alpha * t.a; }
    } else if (mode == 5u) {
        base = t.rgb * pd.color.rgb * vtint;
        if (translucent) { alpha = alpha * t.a; }
    } else if (mode == 4u) {
        // Transparency maps contribute coverage even on opaque parts.
        // Only translucent parts also take vertex alpha (applied above).
        base = select(t.rgb * in_emissive_albedo * vtint, sa_raw * sa_raw, surface);
        alpha = alpha * t.a;
    }
    // Performance > Shading detail: Low skips the material atlas below and
    // takes part_shade_low after the box faces' surfaces. Glass, water and
    // ViewportFrames keep their own paths.
//#if CUSTOM_SURFACE
    let low_part = false;
//#else
    let low_part = spec_pred(1u, g.perf.x < 0.5) && kind < 2.5 && pd.extra.z == 0.0 && !spec_pred(8u, g.lamp1.w > 1.5);
//#endif
    let cheap_material = low_part || (spec_pred(4u, g.perf.w > 0.5) && spec_pred(2u, g.perf.x < 1.5) && kind < 2.5 && pd.extra.z == 0.0 && !spec_pred(8u, g.lamp1.w > 1.5));
    // extra.y: placeholder (bit 0) and the six surfaces above it.
    // Material maps (Studio's part shader): colour × part colour, squared;
    // the normal map (OpenGL convention, X right, Y up the image) bends the
    // normal in the face's tangent frame.
    // The material's roughness / metalness (SpecularMap .y / .x in Studio's
    // Tiled FS); -1 = the flat parts' per-material value (env_spec.y).
    var mat_rough = -1.0;
    var mat_metal = 0.0;
    if (!(spec_pred(4u, g.perf.w > 0.5) && cheap_material) && (mode == 1u || mode >= 3u)) {
//#if FULL_BINDINGS
        // Separate native-resolution PBR maps (Studio's
        // DefaultUnifiedSurfaceAppearanceEditableImageFS): each map is sampled
        // directly at its own resolution by hardware linear/anisotropic filtering.
        let sep_pbr = textureDimensions(roughness_tex).x > 1u || textureDimensions(metalness_tex).x > 1u;
        if (sep_pbr) {
            mat_rough = textureSampleGrad(roughness_tex, tex_sampler, in_uv, udx, udy).r;
            mat_metal = textureSampleGrad(metalness_tex, tex_sampler, in_uv, udx, udy).r;
            if (textureDimensions(surface_tex).x > 1u) {
                let nm = textureSampleGrad(surface_tex, tex_sampler, in_uv, udx, udy);
                let det = udx.x * udy.y - udx.y * udy.x;
                if (abs(det) > 1e-10) {
                    let tangent = (wdx * udy.y - wdy * udx.y) / det;
                    let bitangent = (wdy * udx.x - wdx * udy.x) / det;
                    let distance = length(g.cam_pos.xyz - in_world);
                    let normal_weight = clamp(1.0 - distance * ENV_SPEC_FADE, 0.0, 1.0);
                    let tn = mix(vec3<f32>(0.0, 0.0, 1.0), nm.rgb * 2.0 - vec3<f32>(1.0), normal_weight);
                    let tt = normalize(tangent - n * dot(n, tangent));
                    let bb = normalize(bitangent - n * dot(n, bitangent));
                    let nv = tt * tn.x - bb * tn.y + n * tn.z;
                    let nlen = length(nv);
                    if (nlen > 1e-6) {
                        n = nv / nlen;
                    }
                }
            }
        } else
//#endif
        if (textureDimensions(surface_tex).x > 1u) {
            let sa = textureSampleGrad(surface_tex, tex_sampler, in_uv, udx, udy);
            mat_rough = sa.b;
            mat_metal = sa.a;
            let det = udx.x * udy.y - udx.y * udy.x;
            if (abs(det) > 1e-10) {
                let tangent = (wdx * udy.y - wdy * udx.y) / det;
                let bitangent = (wdy * udx.x - wdx * udy.x) / det;
                // The HQ SurfaceAppearance pass fades the tangent-space normal
                // toward the geometric normal with the environment specular distance.
                let distance = length(g.cam_pos.xyz - in_world);
                let normal_weight = clamp(1.0 - distance * ENV_SPEC_FADE, 0.0, 1.0);
                let tn = mix(vec3<f32>(0.0, 0.0, 1.0), mat_normal(sa), normal_weight);
                let tt = normalize(tangent - n * dot(n, tangent));
                let bb = normalize(bitangent - n * dot(n, bitangent));
                n = normalize(tt * tn.x - bb * tn.y + n * tn.z);
            }
        }
    }
    var material_emission = vec3<f32>(0.0);
    // Light from all around that reaches the bottom of the material's dents.
    var material_ao = 1.0;
    // One of the engine's own materials: all of its maps show, in Soft
    // lighting too.
    var own_material = false;
    var is_plastic = mode == 0u && (kind == 2.0 || (kind == 0.0 && layer < 0));
    // Treat a pending glass map as an unmarked texel. The stock glass
    // textures carry near-zero alpha except at surface imperfections.
    var glass_alpha = clamp(2.0 * alpha - 1.0, 0.0, 1.0);
    var glass_scene_alpha = -1.0;
    if (mode == 0u && layer >= 0) {
        // Studio's part shaders (Studio measurements "Part materials").
        var mp0 = vec4<f32>(-1.0, 0.0, 0.0, 1.0);
        var mp1 = vec4<f32>(0.0);
        var mf = vec4<f32>(1.0, 1.0, 1.0, 0.0);
        var mc = vec4<f32>(0.0);
        var ms = vec4<f32>(1.0, 1.0, 1.0, 0.0);
        if (u32(layer) < MAT_PARAM_LAYERS) {
            mp0 = mat_params[5u * u32(layer)];
            mp1 = mat_params[5u * u32(layer) + 1u];
            mf = mat_params[5u * u32(layer) + 2u];
            mc = mat_params[5u * u32(layer) + 3u];
            ms = mat_params[5u * u32(layer) + 4u];
            if (kind == 0.0 && u32(mp1.z + 0.5) == 0u) {
                is_plastic = true;
            }
        }
        // The engine's own materials (builtin_packs.rs marks them) keep their
        // maps on Medium: only the look into their relief is for High.
        if (cheap_material && (low_part || ms.z >= 0.0)) {
            let st = u32(mp1.z + 0.5);
            if (st != 0u) {
                // Cheaper material tiers read the colour map only (the pattern
                // that makes a wall read as brick or wood). No normal map, surface
                // map, emission or detail layer: those are the extra taps and the
                // tangent-frame maths the full path pays for.
                let a = textureSampleGrad(mat_albedo, studs_sampler, muv * mp0.w, layer, mdx, mdy);
                let tint = select(1.0, a.a, mp1.w > 0.5 && st != 10u && st != 11u);
                base = sq(mix(vec3<f32>(1.0), sqrt(max(base, vec3<f32>(0.0))), vec3<f32>(tint)) * a.rgb);
            }
        } else if (u32(mp1.z + 0.5) == 0u) {
            // Detail-only material (Plastic): keep base colour and flat plastic
            // roughness, perturbing only the surface normal by normalDetailScale.
            // Studio fades the detail normal to 0 as Transparency or Reflectance
            // reaches 0.5: clamp(alpha - 0.5, 0, 1) * clamp(1 - 2 * refl, 0, 1).
            let lq = material_lq;
            let depth = 1.0 / in.clip.w;
            let relief_fade = clamp(1.0 - depth * ENV_SPEC_FADE, 0.0, 1.0);
            let plastic_fade = clamp(2.0 * alpha - 1.0, 0.0, 1.0) * clamp(1.0 - 2.0 * pd.extra.z, 0.0, 1.0);
            if (!lq && mp0.z != 0.0 && relief_fade > 0.0 && plastic_fade > 0.0) {
                let dk = mp0.w * mp0.y;
                let dn = textureSampleGrad(mat_surface, studs_sampler, muv * dk, layer, mdx * dk, mdy * dk);
                let xy = (dn.rg * 2.0 - vec2<f32>(1.0)) * (mp0.z * relief_fade * plastic_fade);
                let det = mdx.x * mdy.y - mdx.y * mdy.x;
                if (abs(det) > 1e-20) {
                    let t = (wdx * mdy.y - wdy * mdx.y) / det;
                    let b = (wdy * mdx.x - wdx * mdy.x) / det;
                    let tt = normalize(t - n * dot(n, t));
                    let bb = normalize(b - n * dot(n, b));
                    n = normalize(tt * xy.x - bb * xy.y + n);
                }
            }
        } else {
        let shader_type = u32(mp1.z + 0.5);
        // builtin_packs.rs: mc.y how deep it is, in repeats, mc.z whether the
        // emission texture has its occlusion.
        let own = ms.z < 0.0;
        own_material = own;
        let lq = material_lq && !own;
        let depth = 1.0 / in.clip.w;
        let fades = clamp(vec2<f32>(1.0) - depth * vec2<f32>(1.0 / MATERIAL_DIFFUSE_FADE_DEPTH, ENV_SPEC_FADE), vec2<f32>(0.0), vec2<f32>(1.0));
        var a: vec4<f32>;
        var su: vec4<f32>;
        var nm: vec3<f32>;
        var duv = muv;
        var dk = 1.0;
        // The view follows the height into its joints and dents.
        let relief_near = clamp(1.0 - depth / RELIEF_FADE_DEPTH, 0.0, 1.0);
        var slope = vec2<f32>(0.0);
        var steps = 0.0;
        if (own && mc.y > 0.0 && relief_near > 0.0 && !lq && !is_glass && !spec_pred(2u, g.perf.x < 1.5)) {
            let det = mdx.x * mdy.y - mdx.y * mdy.x;
            if (abs(det) > 1e-20) {
                let look = normalize(pd.rel);
                let t = (wdx * mdy.y - wdy * mdx.y) / det;
                let b = (wdy * mdx.x - wdx * mdy.x) / det;
                let into = max(-dot(look, n), 0.0);
                let along = vec2<f32>(dot(look, normalize(t - n * dot(n, t))), dot(look, normalize(b - n * dot(n, b))));
                slope = along * (mc.y * relief_near / max(into, RELIEF_MIN_SLOPE));
                // No finer than the screen shows: the whole way down is this
                // many pixels.
                let tiling = select(mp0.w, 1.0, mp1.y > 0.5);
                let pixels = length(slope) / max(sqrt(max(dot(mdx, mdx), dot(mdy, mdy))) * tiling, 1e-8);
                steps = min(floor(mix(RELIEF_STEPS_MAX, RELIEF_STEPS_MIN, into)), ceil(pixels * RELIEF_STEPS_PER_PIXEL));
                if (pixels < RELIEF_MIN_PIXELS) { steps = 0.0; }
            }
        }
        if (mp1.y > 0.5) {
            // DefaultUnifiedDetiledFS: two copies of the maps, moved by
            // sin((3, 7) × i) for the noise level i and i + 1, mixed around the
            // middle between them (the uv's own gradients for both). Elsewhere
            // one copy is all there is, and the other isn't read.
            let k = detile_noise(muv * mp1.x) * DETILE_LEVELS;
            var f = smoothstep(DETILE_BLEND.x, DETILE_BLEND.y, fract(k));
            var i = floor(k);
            if (f >= 1.0) {
                f = 0.0;
                i += 1.0;
            }
            var ua = muv + sin(vec2<f32>(3.0, 7.0) * i);
            var ub = muv + sin(vec2<f32>(3.0, 7.0) * (i + 1.0));
            if (steps > 0.0) {
                if (f < 1.0 - RELIEF_MIN_SHARE) { ua += relief_shift(layer, ua, mdx, mdy, slope, steps); }
                if (f > RELIEF_MIN_SHARE) { ub += relief_shift(layer, ub, mdx, mdy, slope, steps); }
            }
            if (own && mc.z > 0.5) {
                material_ao = textureSampleGrad(mat_emission, low_material_sampler, ua, layer, mdx, mdy).r;
            }
            a = textureSampleGrad(mat_albedo, studs_sampler, ua, layer, mdx, mdy);
            su = textureSampleGrad(mat_surface, studs_sampler, ua, layer, mdx, mdy);
            nm = mat_normal(su);
            if (f > 0.0) {
                if (own && mc.z > 0.5) {
                    material_ao = mix(material_ao, textureSampleGrad(mat_emission, low_material_sampler, ub, layer, mdx, mdy).r, f);
                }
                a = mix(a, textureSampleGrad(mat_albedo, studs_sampler, ub, layer, mdx, mdy), f);
                let sb = textureSampleGrad(mat_surface, studs_sampler, ub, layer, mdx, mdy);
                su = mix(su, sb, f);
                nm = mix(nm, mat_normal(sb), f);
            }
        } else if (shader_type == 6u) {
            // DefaultUnifiedWangFS: atlas coordinates, gradients of the
            // unsplit uv. Detail normal still uses the original tiled uv.
            duv = muv * mp0.w;
            dk = mp0.w;
            let atlas = wang_uv(duv);
            a = textureSampleGrad(mat_albedo, studs_sampler, atlas, layer, mdx * dk, mdy * dk);
            su = textureSampleGrad(mat_surface, studs_sampler, atlas, layer, mdx * dk, mdy * dk);
            nm = mat_normal(su);
        } else {
            // DefaultUnifiedTiledFS: uv × textureTiling.
            duv = muv * mp0.w;
            dk = mp0.w;
            if (steps > 0.0) {
                duv += relief_shift(layer, duv, mdx * dk, mdy * dk, slope, steps);
            }
            if (own && mc.z > 0.5) {
                material_ao = textureSampleGrad(mat_emission, low_material_sampler, duv, layer, mdx * dk, mdy * dk).r;
            }
            a = textureSampleGrad(mat_albedo, studs_sampler, duv, layer, mdx * dk, mdy * dk);
            su = textureSampleGrad(mat_surface, studs_sampler, duv, layer, mdx * dk, mdy * dk);
            // LQ's diffuse switch uses unscaled VARYING0 and fixed cutoff
            // 0.6. HQ HideDiffuse/HideAll use the material's cutoff.
            if (lq || shader_type == 7u || shader_type == 8u) {
                let cutoff = select(mc.x, MATERIAL_LQ_DIFFUSE_CUTOFF, lq);
                let uv = select(duv, muv, lq);
                let dx = select(mdx * dk, mdx, lq);
                let dy = select(mdy * dk, mdy, lq);
                let far = textureSampleGrad(mat_albedo, studs_sampler, uv * mf.x, layer, dx * mf.x, dy * mf.x);
                let near = textureSampleGrad(mat_albedo, studs_sampler, uv, layer, dx, dy);
                a = mix(far, near, clamp((fades.x - cutoff) * ms.x, 0.0, 1.0));
            }
            if (shader_type == 10u || shader_type == 11u) {
                // GlassTransparentFS samples the normal at the original UV.
                // Only the specular map switches to the far repeat.
                if (mf.z != 1.0) {
                    let far = textureSampleGrad(mat_surface, studs_sampler, duv * mf.z, layer, mdx * dk * mf.z, mdy * dk * mf.z);
                    su.b = mix(far.b, su.b, clamp((fades.y - mc.z) * ms.z, 0.0, 1.0));
                }
            } else if (!lq && shader_type == 8u) {
                let sn = textureSampleGrad(mat_surface, studs_sampler, duv * mf.y, layer, mdx * dk * mf.y, mdy * dk * mf.y);
                let ss = textureSampleGrad(mat_surface, studs_sampler, duv * mf.z, layer, mdx * dk * mf.z, mdy * dk * mf.z);
                su = vec4<f32>(mix(sn.rg, su.rg, clamp((fades.y - mc.y) * ms.y, 0.0, 1.0)), mix(ss.ba, su.ba, clamp((fades.y - mc.z) * ms.z, 0.0, 1.0)));
            }
            nm = mat_normal(su);
        }
        mat_rough = su.b;
        mat_metal = su.a;
        if (shader_type == 10u || shader_type == 11u) {
            glass_alpha = clamp(2.0 * alpha - 1.0 + a.a, 0.0, 1.0);
        }
        // Built-in repetition-suppression shaders use diffuse alpha as a
        // Color3 mask, in Studio's pre-square colour space.
        // GlassFS multiplies Color3 directly; diffuse alpha only controls coverage.
        let tint = select(1.0, a.a, mp1.w > 0.5 && shader_type != 10u && shader_type != 11u);
        base = sq(mix(vec3<f32>(1.0), sqrt(max(base, vec3<f32>(0.0))), vec3<f32>(tint)) * a.rgb);
        if (shader_type == 9u) {
            let mask = textureSampleGrad(mat_emission, studs_sampler, duv, layer, mdx * dk, mdy * dk).r;
            material_emission = vec3<f32>(mf.w, mc.w, ms.w) * mask;
        }
        var xy = nm.xy;
        let z = nm.z * select(1.0, 10.0, shader_type == 10u || shader_type == 11u);
        // The detail normal (the material's second pack) at normalDetailTiling
        // × the main repeat: its xy × normalDetailScale added (z kept).
        if (mp0.x >= 0.0 && mp0.z != 0.0) {
            let t = mp0.y * dk;
            let dn = textureSampleGrad(mat_surface, studs_sampler, duv * mp0.y, i32(mp0.x), mdx * t, mdy * t);
            xy += (dn.rg * 2.0 - vec2<f32>(1.0)) * mp0.z;
        }
        // Relief fades out with distance (CB0[28].y, as the reflections).
        xy *= fades.y;
        // Invert the UV derivatives to recover the authored tangent frame.
        // The cross-product cotangent shortcut changes handedness with the
        // screen-space derivatives (Y points down), reversing relief.
        // Studio WangVS supplies a rotated object tangent; WangFS uses T *
        // normal.x + cross(N, T) * normal.y + N * normal.z.
        let det = mdx.x * mdy.y - mdx.y * mdy.x;
        if (!lq && abs(det) > 1e-20) {
            let t = (wdx * mdy.y - wdy * mdx.y) / det;
            let b = (wdy * mdx.x - wdx * mdy.x) / det;
            let tt = normalize(t - n * dot(n, t));
            let bb = normalize(b - n * dot(n, b));
            if (is_glass) {
                // Studio flips both N and T on back faces, then constructs
                // the bitangent from those axes, even for mirrored UVs.
                let tangent = select(tt, -tt, dot(in_normal, -pd.rel) < 0.0);
                n = normalize(tangent * xy.x + cross(n, tangent) * xy.y + n * z);
            } else {
                n = normalize(tt * xy.x - bb * xy.y + n * z);
            }
        }
        }
    }
    let packed = u32(pd.extra.y + 0.5);
    // The six faces' surfaces (18 bits; bit 19 is CastShadow, vs_shadow's).
    let faces = (packed >> 1u) & 0x3FFFFu;
    var surface_applied = false;
    if (faces != 0u) {
        let ss = surface_sample(faces, pd.objn, in_corner, ddx, ddy);
        if (ss.has_surface) {
            surface_applied = true;
            if (low_part || cheap_material) {
                base *= ss.legacy_albedo;
            } else {
                base *= ss.albedo;
                let stud_depth = 1.0 / in.clip.w;
                let stud_fade = clamp(1.0 - stud_depth * ENV_SPEC_FADE, 0.0, 1.0);
                let sdet = ss.gx.x * ss.gy.y - ss.gx.y * ss.gy.x;
                if (stud_fade > 0.0 && abs(sdet) > 1e-20) {
                    let st = (wdx * ss.gy.y - wdy * ss.gx.y) / sdet;
                    let sb = (wdy * ss.gx.x - wdx * ss.gy.x) / sdet;
                    let stt = normalize(st - n * dot(n, st));
                    let sbb = normalize(sb - n * dot(n, sb));
                    let sxy = ss.normal_xy * stud_fade;
                    let sz = sqrt(max(1.0 - dot(sxy, sxy), 0.0001));
                    n = normalize(stt * sxy.x - sbb * sxy.y + n * sz);
                }
            }
        }
    }
    // Plastic/SmoothPlastic always modulate albedo by the surface diffuse atlas
    // (sampled at the smooth-face wrap coordinate (0, 0.75) when no stud band is active).
    if (is_plastic && !surface_applied) {
        let t = textureSampleLevel(studs_tex, studs_sampler, vec2<f32>(0.0, 0.75), 0.0);
        let neutral = select(t.r, t.a, low_part || cheap_material);
        base *= sq(vec3<f32>(neutral * 2.0));
    }
    // Mesh placeholder: Studio's 4×4-stud checkerboard box.
    if ((packed & 1u) == 1u) {
        base = placeholder_checker(base, pd.objn, in_corner, pd.size_y, in_oblique, pd.oblique_uv);
    }
//#if CUSTOM_SURFACE
    let rg_flat_rough = select(g.env_spec.y, ENV_ROUGH_BASE + ENV_ROUGH_SCALE * inverseSqrt(36.0 * 0.17453), kind == 2.0);
    let rg_own = rg_surface(in, pd, n, face_studs(pd.objn, in_corner, pd.size_y, in_oblique, pd.oblique_uv), base, alpha,
        select(clamp((rg_flat_rough - ENV_ROUGH_BASE) / ENV_ROUGH_SCALE, 0.0, 1.0), mat_rough, mat_rough >= 0.0), mat_metal);
    n = rg_own.normal;
    base = sq(rg_own.color);
    mat_rough = rg_own.roughness;
    mat_metal = rg_own.metalness;
    let rg_emission = sq(rg_own.emission);
    if (RG_BLENDS) {
        alpha = rg_own.alpha;
    } else if (!translucent) {
        // (a SurfaceAppearance's holes stay holes)
        if (alpha < 0.5) { discard; }
        alpha = 1.0;
    }
    if (spec_pred(8u, g.lamp1.w > 1.5)) {
        let lit = min(g.ambient.rgb + g.sun_color.rgb * max(dot(n, normalize(g.sun_dir.xyz)), 0.0), vec3<f32>(1.0));
        return see_out(lit * base + rg_emission, alpha, alpha);
    }
//#endif
    // Performance > Shading detail Low: the box faces' surfaces above still
    // draw (one texel); the lighting below is what costs.
    if (low_part) {
        return part_shade_low(in, base, alpha, kind, select(0.0, layer_metal(layer), mode == 0u));
    }
    if (spec_pred(8u, g.lamp1.w > 1.5)) {
        // A ViewportFrame (render/vf.rs): Ambient² + LightColor² × N·L
        // toward -LightDirection (ambient, sun_color, sun_dir here, squared
        // already), clamped to 1, times the surface colour² (Studio 0.747,
        // checks/viewport-frame-render/studio); no shadows, sky, fog or
        // local lights. The blit takes the square root.
        let lit = min(g.ambient.rgb + g.sun_color.rgb * max(dot(n, normalize(g.sun_dir.xyz)), 0.0), vec3<f32>(1.0));
        return see_out(lit * base, alpha, alpha);
    }
    var c: vec3<f32>;
//#if PIXEL_PROBE
    var pp_flags: u32 = select(0u, 64u, mode != 0u) | select(0u, 512u, alpha < 0.999);
    var pp_albedo = base;
    var pp_rough = 0.5;
    var pp_f0 = 0.04;
    var pp_ambient = vec3<f32>(0.0);
    var pp_sv = 1.0;
    var pp_outdoor = vec3<f32>(0.0);
    var pp_lgy = 1.0;
    var pp_env_diff = vec3<f32>(0.0);
    var pp_shadow = 1.0;
    var pp_env_spec = vec3<f32>(0.0);
    var pp_sun_diff = vec3<f32>(0.0);
    var pp_sun_spec = vec3<f32>(0.0);
    var pp_local_diff = vec3<f32>(0.0);
    var pp_local_spec = vec3<f32>(0.0);
    var pp_fog = 0.0;
//#endif
    if (SPEC_SPECIAL_KINDS && kind > 4.5 && kind < 5.5) {
        // Terrain water (round 21, Studio's SmoothWater FS LQ): WaterColor
        // lit by ambient and the shadowed sun (no N·L), mixed with the sky's
        // reflection by (clamp(0.78 − 2.5|N·V|) + 0.3) × WaterReflectance;
        // WaterTransparency is how much of what's behind shows (the HQ
        // shader's depth blend). From below, the surface is the lit colour.
        // emissive.x = WaterReflectance, emissive.y = WaterTransparency.
        let up = normalize(in_normal);
        let below = dot(up, g.cam_pos.xyz - in_world) < 0.0;
        if (under_water() && (!below || up.y < WATER_INSIDE_MIN_UP)) {
            discard;
        }
        let vd = normalize(in_world - g.cam_pos.xyz);
        let shadow = sun_shadow(in_world, up);
        let lit = base * (g.ambient.rgb + or_bounced(g.outdoor.rgb * light_grid(in_world, up) * sky_gain(), in_world, up, up)
            + g.sun_color.rgb * g.sun_dir.w * shadow * WATER_SUN);
        let fres = clamp((clamp(0.78 - 2.5 * abs(dot(n, vd)), 0.0, 1.0) + 0.3) * pd.emissive.x, 0.0, 1.0);
        if (below) {
            c = lit;
            alpha = WATER_BELOW_ALPHA;
        } else {
            c = mix(lit, sky_color(reflect(vd, n)), fres);
            alpha = clamp(1.0 - pd.emissive.y * (1.0 - fres), 0.0, 1.0);
        }
        if (g.fog.z > 0.5) {
            let d = length(in_world - g.cam_pos.xyz);
            let f = fog_amount(d);
            c = apply_fog(c, fog_rgb_at(in_world), f);
        }
        return see_out(c, alpha, alpha);
    } else if (kind > 0.5 && kind < 1.5) {
        // Neon glows at its own colour, unlit (and blooms). See-through
        // Neon blends the same radiance (neon_over_scene below).
        c = base * base * NEON_GLOW;
//#if PIXEL_PROBE
        pp_flags |= 32u | 1024u;
//#endif
    } else if (spec_pred(2u, g.perf.x < 1.5) && kind < 2.5 && pd.extra.z == 0.0) {
        // Performance > Shading detail "Medium": the same diffuse light as
        // High (sun shadow, sky light grid, ambient), without the
        // environment BRDF, sky reflections or highlights.
        // Glass (kind == 3) stays on the refraction/composite branch below
        // because the glass pipeline uses blend: None.
        let l = normalize(g.sun_dir.xyz);
        let ndl = max(dot(n, l), 0.0);
        let lg = light_grid_channels(in_world, geo_n);
        let sv = lg.x;
        let shadow = sun_visibility_with_voxel(in_world, in_world, lg.y) * sun_cover();
        let med_env = select(vec3<f32>(0.0), env_cube(n, sv), spec_pred(32u, g.env_spec.z > 0.5));
        let med_voxel_sun = spec_pred(16u, g.sun_color.w > 0.5) && !spec_pred(32u, g.env_spec.z > 0.5);
        let med_sun = g.sun_color.rgb * g.sun_dir.w * ndl * shadow * sun_cover()
            + select(vec3<f32>(0.0), g.lamp1.rgb * clamp(-dot(n, l) * shadow, 0.0, 1.0), med_voxel_sun);
        let med_b = bounced(in_world, geo_n, geo_n);
        let med_out = g.outdoor.rgb * sv * sky_gain() * (1.0 - med_b.w);
        var med_loc = vec3<f32>(0.0);
        let share = metal_share(mat_metal);
        c = base * ((g.ambient.rgb + med_out + (med_env * (1.0 - med_b.w) + med_b.rgb) * share) * material_ao + med_sun * share);
        med_loc = local_lights(in_world, n) * share;
        c += base * med_loc;
//#if PIXEL_PROBE
        pp_flags |= 2u | select(0u, 256u, g.bloom.z > 0.5);
        pp_ambient = g.ambient.rgb;
        pp_sv = sv;
        pp_outdoor = med_out;
        pp_lgy = lg.y;
        pp_env_diff = med_env;
        pp_shadow = shadow;
        pp_sun_diff = med_sun;
        pp_local_diff = med_loc;
//#endif
    } else {
        let l = normalize(g.sun_dir.xyz);
        let ndl = max(dot(n, l), 0.0);
        // Studio's skylight scales OutdoorAmbient and the sky's diffuse
        // light (SkyAmbient, AmbientCube[0..5] in the FS): the light grid,
        // parts and terrain alike. Fetch skylight (.x) and coarse sun (.y) once.
        let lg = light_grid_channels(in_world, geo_n);
        let sv = lg.x;
        let shadow = sun_visibility_with_voxel(in_world, in_world, lg.y) * sun_cover();
        // Studio's HQ part FS (DefaultUnifiedFlatOpaqueFS / TiledFS /
        // PlasticReflectionFS variant 3, Studio measurements "Environment light
        // and AO"). Tiled, Plastic, FlatOpaque and Glass use clip W
        // for specular fade, including off axis (VARYING4.w or VARYING3.w).
        let v = normalize(g.cam_pos.xyz - in_world);
        let nv = max(dot(n, v), 1e-4);
        let spec_depth = 1.0 / in.clip.w;
        let fade = clamp(1.0 - spec_depth * ENV_SPEC_FADE, 0.0, 1.0);
        let sS = select(0.0, g.sky_grad[1].w * fade, is_glass || own_material || spec_pred(32u, g.env_spec.z > 0.5));
        // DefaultUnifiedFlatOpaqueVS decodes the flat material's gloss
        // byte to perceptual roughness. SmoothPlastic's highlight matches
        // byte 36 in the controlled panel captures.
        let smooth_plastic_rough = ENV_ROUGH_BASE + ENV_ROUGH_SCALE * inverseSqrt(36.0 * 0.17453);
        let flat_rough = select(g.env_spec.y, smooth_plastic_rough, kind == 2.0);
        let rough = select(flat_rough, ENV_ROUGH_BASE + ENV_ROUGH_SCALE * mat_rough, mat_rough >= 0.0);
        // Reflectance: Studio draws such parts with PlasticReflectionFS: the
        // albedo becomes the sharp sky reflection by Reflectance, no metal.
        let refl = pd.extra.z;
        let reflective = refl != 0.0 && !is_glass;
        let metal = select(mat_metal * sS, 0.0, reflective || is_glass);
        let f0 = mix(vec3<f32>(0.04), base, metal);
        let ab = brdf_ab(rough, nv);
        let fe = (f0 * ab.x + vec3<f32>(ab.y)) / max(ab.x + ab.y, 1e-4);
        let kd = 1.0 - metal;
        // The sun: GGX (a = roughness⁴), Schlick Fresnel at L·H.
        var sun_spec = vec3<f32>(0.0);
        var fs = vec3<f32>(0.0);
        // Q21's SmoothPlastic panels use GGX in Soft lighting even
        // when the selected shadow technique is the voxel grid.
        if (spec_pred(32u, g.env_spec.z > 0.5) || kind == 2.0 || is_glass || own_material) {
            let h = normalize(v + l);
            let nh = max(dot(n, h), 0.001);
            let lh = dot(l, h);
            let e = pow(1.0 - lh, 5.0);
            fs = vec3<f32>(e) + f0 * (1.0 - e);
            let a = pow(rough, 4.0);
            let d = (nh * a - nh) * nh + 1.0;
            let dterm = (a + a * a) / (d * d * (lh * 3.0 + 0.5) * (nh * 0.75 + 0.25));
            // The Realistic pass applies cover² to the highlight after
            // N·L has already been scaled by cover.
            let cover = sun_cover();
            let spec_cover = cover * select(cover, 1.0, spec_pred(16u, g.sun_color.w > 0.5));
            sun_spec = fs * dterm * ndl * shadow * g.sun_color.rgb * g.sun_dir.w * spec_cover;
        }
        var sun_light = g.sun_color.rgb * g.sun_dir.w * ndl * shadow;
        // CPU always writes Lamp1, but only
        // the non-EVSM Voxel part shaders (variant .3: LightingStyle = Soft,
        // PrioritizeLightingQuality = false) read Lamp1; every EVSM ShadowMap
        // and Realistic variant (.4..8) omits Lamp1 completely.
        let voxel_sun = spec_pred(16u, g.sun_color.w > 0.5) && !spec_pred(32u, g.env_spec.z > 0.5);
        let back = select(0.0, clamp(-dot(n, l) * shadow, 0.0, 1.0), voxel_sun);
        // LQ TiledFS.0 uses AmbientColorNoIBL / SkyAmbientNoIBL and
        // geometric (vertex) normals, with no environment BRDF contribution.
        // Studio 0.750 GlassTransparentFS.8 scales diffuse irradiance
        // by coverage before adding ambient and direct lighting.
        let b = bounced(in_world, geo_n, n);
        let env_diffuse = select((kd - fe * sS * kd) * (env_cube(n, sv) * (1.0 - b.w) + b.rgb), b.rgb, material_lq)
            * select(1.0, glass_alpha, is_glass);
        var local = local_pbr(in_world, select(n, geo_n, spec_pred(16u, g.sun_color.w > 0.5) && !own_material), v, rough, f0, kd, sS);
        let left = touched(in_world, geo_n, sun_light.r + sun_light.g + sun_light.b, local);
        sun_light *= left.x;
        sun_spec *= left.x;
        local.diffuse -= local.first * (1.0 - left.y);
        local.specular -= local.first_specular * (1.0 - left.y);
        var light = (env_diffuse
            + g.ambient.rgb + g.outdoor.rgb * sv * sky_gain() * (1.0 - b.w)) * material_ao
            + (kd - fs * sS * kd) * sun_light
            + g.lamp1.rgb * kd * back;
        light += local.diffuse;
        sun_spec += local.specular;
        // RENGE_SHADE_DEBUG light / local / sun / ambient: that light alone, no albedo.
        if (SPEC_DEBUG_VIEWS && g.sky_rot.z > 4.5) {
            let dm = g.sky_rot.z;
            var dl = light;
            if (dm > 5.5 && dm < 6.5) { dl = local.diffuse; }
            else if (dm > 6.5 && dm < 7.5) { dl = (kd - fs * sS * kd) * sun_light; }
            else if (dm > 10.5) { dl = vec3<f32>(sv); }
            else if (dm > 9.5) { dl = vec3<f32>(light_grid_sun(in_world, n)); }
            else if (dm > 8.5) { dl = vec3<f32>(max(sun_shadow_map(in_world), 0.0)); }
            else if (dm > 7.5) { dl = light - local.diffuse - (kd - fs * sS * kd) * sun_light; }
            let dbg = dl * 0.25;
            return vec4<f32>(select(dbg, scene_enc(dbg), ENC_OUT), 1.0);
        }
        let mirror_ray = reflect(-v, n);
        let mirror = mirrored(in_world - g.cam_pos.xyz, geo_n, mirror_ray, select(rough, 0.0, reflective),
            select(max(fe.r, max(fe.g, fe.b)) * sS, 1.0, reflective));
        var albedo = base;
        if (reflective) {
            // PlasticReflectionFS.3 _2293: outdoor cube, independent of skylight.
            albedo = mix(base, mix(env_reflect(mirror_ray, rough, 1.0, true), mirror.rgb, mirror.a), refl);
        }
        c = light * albedo;
        var env_spec_term = vec3<f32>(0.0);
        if (!is_glass) {
            env_spec_term = mix(env_reflect(mirror_ray, rough, sv, reflective), mirror.rgb, mirror.a) * fe * sS * material_ao;
            c += env_spec_term + sun_spec;
        }
//#if PIXEL_PROBE
        pp_flags |= 1u
            | select(0u, 2u, material_lq)
            | select(0u, 4u, voxel_sun)
            | select(0u, 8u, reflective)
            | select(0u, 16u, is_glass)
            | select(0u, 256u, g.bloom.z > 0.5);
        pp_albedo = albedo;
        pp_rough = rough;
        pp_f0 = (f0.r + f0.g + f0.b) / 3.0;
        pp_ambient = g.ambient.rgb;
        pp_sv = sv;
        pp_outdoor = g.outdoor.rgb * sv * sky_gain();
        pp_lgy = lg.y;
        pp_env_diff = env_diffuse;
        pp_shadow = shadow;
        pp_env_spec = env_spec_term;
        pp_sun_diff = (kd - fs * sS * kd) * sun_light + g.lamp1.rgb * kd * back;
        pp_sun_spec = sun_spec - local.specular;
        pp_local_diff = local.diffuse;
        pp_local_spec = local.specular;
//#endif
        if (is_glass) {
            // GlassTransparentFS.8 uses local diffuse and outdoor sky for
            // grazing reflection, but the indoor and outdoor cubes for
            // the additive BRDF term. Only the latter takes cover squared.
            let a = glass_alpha;
            let reflection = mix(local.diffuse, env_reflect(reflect(-v, n), rough, 1.0, false), sv)
                * mix(vec3<f32>(1.0), base, 0.5);
            let env_glass = mix(env_reflect(mirror_ray, rough, sv, false), mirror.rgb, mirror.a) * fe * sS * a * sun_cover() * sun_cover();
            let grazing = 0.8 * (1.0 - nv) * (1.0 - nv) * clamp(2.0 * alpha, 0.0, 1.0);
//#if STANDARD_BINDINGS
            var scene = vec4<f32>(0.0);
            if (alpha < 0.999) { scene = glass_scene_at(pd.rel, n, alpha); }
            let tinted = scene.rgb * mix(vec3<f32>(1.0), sqrt(max(pd.color.rgb, vec3<f32>(0.0))), clamp(2.0 * alpha, 0.0, 1.0));
            // GlassTransparentFS.8 _1111 includes alpha once here and
            // once in the scene composite below (the shader's intentional a²).
            let lit = mix(light * base * a, reflection, refl);
            c = mix(mix(tinted, lit, a), reflection, grazing) + env_glass + sun_spec;
            // GlassTransparentFS.8 _1094/_1128: preserve scene alpha by
            // the ratio of tinted to untinted scene energy (linear HDR here).
            let energy = dot(tinted, vec3<f32>(1.0)) / (dot(scene.rgb, vec3<f32>(1.0)) + 0.01);
            glass_scene_alpha = mix(mix(mix(1.0, scene.a, energy), 1.0, a), 1.0, grazing);
            // Scene is already composited; replace the pixel before applying fog.
            alpha = 1.0;
//#else
            let lit = mix(light * base, reflection, refl);
            let spec = env_glass + sun_spec;
            c = mix(lit, reflection, grazing) + spec;
            alpha = clamp(a + grazing * (1.0 - a), 0.0, 1.0);
//#endif
        }
    }
    c += material_emission * base;
//#if CUSTOM_SURFACE
    c += rg_emission;
//#endif
    // SurfaceAppearance emission: ColorMap x EmissiveMask x EmissiveTint x
    // EmissiveStrength, unlit.
    if ((mode == 1u || mode >= 3u) && any(pd.emissive > vec3<f32>(0.0))) {
        let emask = textureSampleGrad(emissive_tex, tex_sampler, in_uv, udx, udy).r;
        c += t.rgb * emask * pd.emissive;
    }
    // Debug views (RENGE_SHADE_DEBUG): world normal, or surface colour.
    if (!SPEC_DEBUG_VIEWS) {
    } else if (g.sky_rot.z > 0.5 && g.sky_rot.z < 1.5) {
        c = sq(n * 0.5 + vec3<f32>(0.5));
    } else if (g.sky_rot.z > 1.5 && g.sky_rot.z < 2.5) {
        c = base;
    } else if (g.sky_rot.z > 2.5 && g.sky_rot.z < 3.5) {
        c = sq(vec3<f32>(fract(in_uv), 0.0));
    } else if (g.sky_rot.z > 3.5 && g.sky_rot.z < 4.5) {
        c = vec3<f32>(light_grid(in_world, n));
    }
    // Premultiplied (see-through parts blend One, OneMinusSrcAlpha).
    let see_through_neon = kind > 0.5 && kind < 1.5 && alpha < 0.999;
    // Fog (FogStart..FogEnd, FogColor); neon shader mixes Neon
    // toward the fog colour by the same visibility.
    var visibility = 1.0;
    if (g.fog.z > 0.5) {
        let d = length(in_world - g.cam_pos.xyz);
        let f = fog_amount(d);
        visibility = 1.0 - f;
        c = apply_fog(c, fog_rgb_at(in_world), f);
//#if PIXEL_PROBE
        pp_fog = f;
        if (f > 0.001) { pp_flags |= 128u; }
//#endif
    }
    // (glass that shows a picture of what is behind it: that has it already)
    if (glass_scene_alpha < 0.0) { c = hazed(c, in_world); }
//#if PIXEL_PROBE
    if (any(material_emission > vec3<f32>(0.0))) { pp_flags |= 1024u; }
    pixel_probe_push(in.clip, 1.0, pp_flags, alpha, pp_albedo, pp_rough, n, pp_f0, pp_ambient, pp_sv, pp_outdoor, pp_lgy, pp_env_diff, pp_shadow, pp_env_spec, pp_fog, pp_sun_diff, pp_sun_spec, pp_local_diff, pp_local_spec, c);
//#endif
    if (see_through_neon) {
        // neon shader transparent variant (#460): _1033 = vis * alpha.
        let a = visibility * alpha;
        // Drawn into the encoded scene: Studio's blend itself.
        if (ENC_OUT) { return see_out(c, a, a); }
        return neon_over_scene(c, a, in.clip.xy);
    }
    if (glass_scene_alpha >= 0.0) {
        let visibility = select(1.0, 1.0 - fog_amount(length(in_world - g.cam_pos.xyz)), g.fog.z > 0.5);
        // (No blending: the composite replaces the pixel.)
        return see_out(c, 1.0, glass_scene_alpha * visibility);
    }
    return see_out(c, alpha, alpha);
}

