//! The lamps' shadow maps: the lamps the light list gave a slot
//! (LightRaw.extra.w), each face storing EVSM moments. lshadow.rs picks the
//! faces to bring up to date this frame: a face's static casters live in
//! `statics`, redrawn when the light or the static scene it sees changes; its
//! moving casters are drawn over a copy of that when they change; at most a
//! budget of lights a frame, the nearest and longest waiting first.

use super::*;
use crate::lshadow::{Place, Update};

struct Lamp<'a> {
    slot: usize,
    light: &'a LightRaw,
    faces: [(Mat4, Vec3); 6],
    planes: [[glam::Vec4; 5]; 6],
    origin: Vec3,
    inv: f32,
    count: usize,
    pos: Vec3,
    /// Its range around the whole emitting rectangle.
    reach: f32,
}

/// A moving thing (drawn or shadow-only) a shadowed lamp reaches: (instance,
/// key, cutout, sphere centre, radius, skinned).
type Mover = (u32, (usize, usize), bool, Vec3, f32, bool);

/// This frame's work on the lamps' shadows.
struct LampPlan<'a> {
    lits: Vec<Lamp<'a>>,
    movers: Vec<Mover>,
    /// Per lamp and face, the movers drawn into it.
    face_movers: Vec<[Vec<u32>; 6]>,
    updates: Vec<Update>,
    place_of: HashMap<usize, Place>,
    by_slot: HashMap<usize, usize>,
    unit: u32,
    now: f64,
}

impl LampPlan<'_> {
    /// Where a face is in the atlas, and its side.
    fn face_rect(&self, slot: usize, f: usize) -> (wgpu::Origin3d, u32) {
        let p = self.place_of[&slot];
        let (x, y) = p.face_origin(f, self.unit);
        (wgpu::Origin3d { x, y, z: 0 }, p.face_px(self.unit))
    }
}

fn copy(encoder: &mut wgpu::CommandEncoder, src: &wgpu::Texture, from: wgpu::Origin3d, dst: &wgpu::Texture, to: wgpu::Origin3d, side: u32) {
    encoder.copy_texture_to_texture(
        wgpu::TexelCopyTextureInfo { texture: src, mip_level: 0, origin: from, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyTextureInfo { texture: dst, mip_level: 0, origin: to, aspect: wgpu::TextureAspect::All },
        wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
    );
}

fn face_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    globals: &wgpu::BindGroup,
    clear_lin: bool,
    label: &str,
) -> wgpu::RenderPass<'e> {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if clear_lin { wgpu::LoadOp::Clear(wgpu::Color::WHITE) } else { wgpu::LoadOp::Load },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
            stencil_ops: None,
        }),
        timestamp_writes: crate::gpu_timing::pass("gpu: light shadow faces").as_ref().map(|t| t.render()),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_bind_group(0, globals, &[]);
    pass
}

/// How many faces the scratch pictures hold at a time.
const CHUNK: usize = (LSHADOW_BLUR_GRID * LSHADOW_BLUR_GRID) as usize;

impl Renderer {
    /// (the reduced binding set has no light shadow atlas to read)
    pub(super) fn encode_lamps(&mut self, shown: &Shown, listed: &Listed, n_lights: usize, encoder: &mut wgpu::CommandEncoder) {
        if !shown.frame.wireframe && !self.reduced && !self.lshadow.disabled && self.lshadow.allocated {
            let _scope = renge_core::bench::scope("r_lshadow");
            let lits = shadowed_lamps(&shown.frame.lights[..n_lights]);
            let places = self.lamp_places(shown, &lits);
            let plan = self.plan_lamps(shown, listed, lits, &places);
            self.write_lamps(shown, &plan, &places);
            let incomplete = self.encode_lamp_statics(listed.shadow_cull, &plan, encoder);
            self.encode_lamp_faces(shown, &plan, encoder);
            // (a face drawn before all its meshes or textures arrived is drawn again)
            for (slot, faces) in incomplete {
                self.lshadow.planner.mark_static_dirty(slot, faces);
            }
        }
        crate::gpu_timing::mark(encoder, "gpu: light shadows");
    }

    /// Each lamp's place in the atlas; None when the atlas is full.
    fn lamp_places(&mut self, shown: &Shown, lits: &[Lamp]) -> Vec<Option<Place>> {
        let &Shown { cam, vp_rel, tan_half_fov, .. } = shown;
        // Each light's face size (Studio's chart for its size on screen,
        // halved; big faces while the atlas has room) and its place in
        // the atlas: a new place is reserved now and taken when the
        // light is redrawn there.
        if self.lshadow.sizes.len() < renge_core::mech::LSHADOW_MAX_LIGHTS {
            self.lshadow.sizes.resize(renge_core::mech::LSHADOW_MAX_LIGHTS, Default::default());
        }
        let wants: Vec<(f32, f32)> = lits
            .iter()
            .map(|l| {
                let depth = (vp_rel * (l.pos - cam).extend(1.0)).w;
                let proj = if depth > 0.0 { l.reach / (depth * tan_half_fov.max(1e-3)) } else { 1.0 };
                (self.lshadow.sizes[l.slot].update(proj), (l.pos - cam).length())
            })
            .collect();
        let big = crate::lshadow::big_faces(&wants, self.lshadow.atlas.blocks());
        let present: std::collections::HashSet<usize> = lits.iter().map(|l| l.slot).collect();
        for slot in self.lshadow.atlas.retain(|s| present.contains(&s)) {
            self.lshadow.planner.forget(slot);
        }
        lits
            .iter()
            .zip(&big)
            .map(|(l, &big)| {
                let atlas = &mut self.lshadow.atlas;
                let now = atlas.place(l.slot);
                if now.is_some_and(|p| p.big == big) {
                    return now;
                }
                match atlas.reserve(l.slot, big).or_else(|| if big { atlas.reserve(l.slot, false) } else { None }) {
                    Some(p) if now.is_some_and(|n| n.big == p.big) => {
                        atlas.release(p);
                        now
                    }
                    Some(p) => Some(p),
                    None => now,
                }
            })
            .collect()
    }

    /// Which lamps are brought up to date, and with what.
    fn plan_lamps<'a>(&mut self, shown: &Shown, listed: &Listed, lits: Vec<Lamp<'a>>, places: &[Option<Place>]) -> LampPlan<'a> {
        let &Shown { frame, cam, ref dirty, .. } = shown;
        let Listed { scratch, shadow_only_base, shadow_cull, .. } = listed;
        let (shadow_only_base, shadow_cull) = (*shadow_only_base, *shadow_cull);
        let CullScratch { dyn_opaque, dyn_cutout, shadow_opaque, shadow_cutout, raw, .. } = scratch;
        let unit = self.lshadow.unit;
        // This frame's moving casters (drawn or shadow-only) a shadowed
        // light reaches: (instance, key, cutout, sphere centre, radius,
        // skinned). Studio culls a light's casters by the light's own
        // frustums [verified: ShadowFrustumDispatchView::cullJob].
        let lists: [(&[((usize, usize), InstanceRaw, f32)], u32, bool); 4] = [
            (dyn_opaque, 0, false),
            (dyn_cutout, dyn_opaque.len() as u32, true),
            (shadow_opaque, shadow_only_base, false),
            (shadow_cutout, shadow_only_base + shadow_opaque.len() as u32, true),
        ];
        let mut movers: Vec<Mover> = Vec::new();
        if !lits.is_empty() {
            for (list, base, cutout) in lists {
                for (i, (key, raw, rad)) in list.iter().enumerate() {
                    let (c, r) = raw_sphere(raw, *rad);
                    if raw.extra[1] as u32 & NO_SHADOW_BIT == 0 && lits.iter().any(|l| (c - l.pos).length() <= l.reach + r) {
                        // (nor is what a game's shader makes of its shape)
                        let skinned = self.meshes.get(key.0).is_some_and(|m| m.storage) || self.shaders.reshapes(key_shader(key.1));
                        movers.push((base + i as u32, *key, cutout, c, r, skinned));
                    }
                }
            }
        }
        // Per light and face: the movers drawn into it (not those
        // covering under the pixel cut in that face) and their hash.
        // A skinned mesh's pose isn't in its transform: it counts as
        // changed every frame.
        let salt = self.lshadow.planner.frame();
        let mut face_movers: Vec<[Vec<u32>; 6]> = Vec::with_capacity(lits.len());
        let mut inputs: Vec<crate::lshadow::LightIn> = Vec::with_capacity(lits.len());
        for (i, l) in lits.iter().enumerate() {
            use std::hash::{Hash, Hasher};
            let mut fm: [Vec<u32>; 6] = Default::default();
            // (the atlas is full: no shadow for it)
            let Some(place) = places[i] else {
                face_movers.push(fm);
                continue;
            };
            let face_px = place.face_px(unit) as f32;
            for (mi, m) in movers.iter().enumerate() {
                let d = (m.3 - l.pos).length();
                if d > l.reach + m.4 || crate::lshadow::too_small(m.4, d, face_px, shadow_cull) {
                    continue;
                }
                for (f, list) in fm.iter_mut().enumerate().take(l.count) {
                    if sphere_visible(&l.planes[f], m.3, m.4) {
                        list.push(mi as u32);
                    }
                }
            }
            let lshadow_softness = frame.sun_cascades[0].softness;
            let softness_bits = lshadow_softness.to_bits();
            let mut hashes = [0u64; 6];
            for (f, list) in fm.iter().enumerate().take(l.count) {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                softness_bits.hash(&mut h);
                for &mi in list {
                    let m = &movers[mi as usize];
                    let r = &raw[m.0 as usize];
                    m.1.hash(&mut h);
                    [r.r0, r.r1, r.r2, r.size].map(|a| a.map(f32::to_bits)).hash(&mut h);
                    if m.5 {
                        salt.hash(&mut h);
                    }
                }
                hashes[f] = h.finish() | 1;
            }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let lr = l.light;
            for a in [lr.pos_range, lr.dir, lr.surface_v, [lr.color[3], lr.surface_u[3], lr.extra[0], lr.extra[1]]] {
                a.map(f32::to_bits).hash(&mut h);
            }
            inputs.push(crate::lshadow::LightIn {
                slot: l.slot,
                params: h.finish(),
                pos: l.pos,
                range: lr.pos_range[3],
                kind: lr.color[3],
                dist: (l.pos - cam).length(),
                faces: l.count,
                movers: hashes,
                place,
            });
            face_movers.push(fm);
            // Static casters written in place in a face (their old and
            // new spheres) redraw that face's static cache.
            let mut mask = 0u8;
            for f in 0..l.count {
                if dirty.iter().any(|&(c, r)| (c - l.pos).length() <= l.reach + r && sphere_visible(&l.planes[f], c, r)) {
                    mask |= 1 << f;
                }
            }
            if mask != 0 {
                self.lshadow.planner.mark_static_dirty(l.slot, mask);
            }
        }
        let statics_gen = self.caster_gen.wrapping_sub(self.caster_flushes);
        let budget = if frame.immediate_shadows {
            inputs.len().max(1)
        } else {
            crate::lshadow::updates_per_frame(frame.quality.map_or(21, |p| p.level()))
        };
        let now = lshadow_clock();
        let updates = self.lshadow.planner.plan(&inputs, statics_gen, budget, now);
        // The lights redrawn in a new place take it; the others give
        // back the place reserved for them.
        for (l, place) in lits.iter().zip(places) {
            let Some(place) = *place else { continue };
            if self.lshadow.atlas.place(l.slot) == Some(place) {
                continue;
            }
            if updates.iter().any(|u| u.slot == l.slot) {
                self.lshadow.atlas.commit(l.slot, place);
            } else {
                self.lshadow.atlas.release(place);
            }
        }
        let place_of: HashMap<usize, Place> =
            updates.iter().filter_map(|u| self.lshadow.atlas.place(u.slot).map(|p| (u.slot, p))).collect();
        renge_core::bench::add("count: lshadow lights", lits.len() as f64, 1);
        renge_core::bench::add("count: lshadow lit movers", movers.len() as f64, 1);
        renge_core::bench::add("count: lshadow lights updated", updates.len() as f64, 1);
        renge_core::bench::add("count: lshadow lights waiting", self.lshadow.planner.waiting as f64, 1);
        renge_core::bench::add("count: lshadow static faces", updates.iter().map(|u| u.statics.count_ones()).sum::<u32>() as f64, 1);
        renge_core::bench::add("count: lshadow live faces", updates.iter().map(|u| u.live.count_ones()).sum::<u32>() as f64, 1);
        let by_slot: HashMap<usize, usize> = lits.iter().enumerate().map(|(i, l)| (l.slot, i)).collect();
        LampPlan { lits, movers, face_movers, updates, place_of, by_slot, unit, now }
    }

    /// Tells the shaders the updated lamps' face projections, then every lamp's fade.
    fn write_lamps(&mut self, shown: &Shown, plan: &LampPlan, places: &[Option<Place>]) {
        let &Shown { queue, frame, .. } = shown;
        let LampPlan { lits, updates, place_of, by_slot, unit, .. } = plan;
        let unit = *unit;
        let now = plan.now;
        let atlas_px = self.lshadow.atlas_side as f32;
        let mut slots_changed = false;
        for u in updates {
            let l = &lits[by_slot[&u.slot]];
            let o = l.slot * LSHADOW_SLOT_FLOATS;
            let mut face_data = vec![0u8; 6 * LSHADOW_FACE_STRIDE as usize];
            for (f, (vp, axis)) in l.faces[..l.count].iter().enumerate() {
                self.lshadow.slot_data[o + f * 16..o + f * 16 + 16].copy_from_slice(&vp.to_cols_array());
                let mut uf = [0f32; 24];
                uf[..16].copy_from_slice(&vp.to_cols_array());
                uf[16..20].copy_from_slice(&[l.origin.x, l.origin.y, l.origin.z, l.inv]);
                uf[20..24].copy_from_slice(&[axis.x, axis.y, axis.z, 0.0]);
                let fo = f * LSHADOW_FACE_STRIDE as usize;
                face_data[fo..fo + 96].copy_from_slice(bytemuck::cast_slice(&uf));
            }
            let signed_inv = if l.count == 1 { -l.inv } else { l.inv };
            self.lshadow.slot_data[o + 96..o + 100].copy_from_slice(&[l.origin.x, l.origin.y, l.origin.z, signed_inv]);
            // (fade, then the block's corner and a face's side in the atlas's uv)
            let p = place_of[&l.slot];
            let (x0, y0) = p.face_origin(0, unit);
            self.lshadow.slot_data[o + 101..o + 104].copy_from_slice(&[x0 as f32 / atlas_px, y0 as f32 / atlas_px, p.face_px(unit) as f32 / atlas_px]);
            queue.write_buffer(&self.lshadow.face_buf, l.slot as u64 * 6 * LSHADOW_FACE_STRIDE, &face_data);
            slots_changed = true;
        }
        for (l, place) in lits.iter().zip(places) {
            let fade = if place.is_some() {
                if frame.immediate_shadows {
                    if self.lshadow.planner.is_drawn(l.slot) { 1.0 } else { 0.0 }
                } else {
                    self.lshadow.planner.fade(l.slot, now)
                }
            } else {
                0.0
            };
            let at = l.slot * LSHADOW_SLOT_FLOATS + 100;
            if self.lshadow.slot_data[at] != fade {
                self.lshadow.slot_data[at] = fade;
                slots_changed = true;
            }
        }
        if slots_changed {
            queue.write_buffer(&self.lshadow.slots_buf, 0, bytemuck::cast_slice(&self.lshadow.slot_data));
        }
    }

    /// 1. Static caster cache (`R16Float` linear depth): rasterize dirty
    /// static faces into the compact 4×4 scratch grid, then copy into
    /// `statics_tex` so no full-atlas depth buffer or Rgba16F copy is needed.
    /// The lamps' faces something was missing for.
    fn encode_lamp_statics(&self, shadow_cull: f32, plan: &LampPlan, encoder: &mut wgpu::CommandEncoder) -> Vec<(usize, u8)> {
        let LampPlan { lits, updates, place_of, by_slot, unit, .. } = plan;
        let unit = *unit;
        let max_face = unit * 2;
        let mut incomplete: Vec<(usize, u8)> = Vec::new();
        let Some(work) = self.lshadow.work.as_ref() else { return incomplete };
        let mut static_batches: Vec<(usize, Vec<&Batch>, Vec<&Batch>)> = Vec::new();
        let mut static_faces: Vec<(usize, usize, usize, wgpu::Origin3d, u32)> = Vec::new();
        for u in updates.iter().filter(|u| u.statics != 0) {
            let li = by_slot[&u.slot];
            let l = &lits[li];
            let (pos, reach) = (l.pos, l.reach);
            let face_px = place_of[&u.slot].face_px(unit);
            let near = |pass_kind: Pass| -> Vec<&Batch> {
                self.st
                    .batches
                    .iter()
                    .filter(|b| b.pass == pass_kind)
                    .filter(|b| (pos.clamp(b.lo, b.hi) - pos).length_squared() <= reach * reach)
                    .filter(|b| {
                        let c = (b.lo + b.hi) * 0.5;
                        !crate::lshadow::too_small((b.hi - b.lo).length() * 0.5, (c - pos).length(), face_px as f32, shadow_cull)
                    })
                    .collect()
            };
            let bi = static_batches.len();
            static_batches.push((li, near(Pass::Opaque), near(Pass::Cutout)));
            for f in 0..l.count {
                if u.statics & (1 << f) != 0 {
                    let (o, side) = plan.face_rect(u.slot, f);
                    static_faces.push((bi, li, f, o, side));
                }
            }
        }
        let mut missing_by_bi = vec![0u8; static_batches.len()];
        for chunk in static_faces.chunks(CHUNK) {
            {
                let mut pass = face_pass(encoder, &work.lin_view, &work.depth_view, &self.shadow_globals_bg, true, "light shadow statics");
                let lbound: Bound = std::cell::Cell::new(UNBOUND);
                pass.set_vertex_buffer(1, self.static_buf.slice(..));
                for (j, &(bi, li, f, _, face_px)) in chunk.iter().enumerate() {
                    let l = &lits[li];
                    let (_, ref near_opaque, ref near_cutout) = static_batches[bi];
                    let face_planes = &l.planes[f];
                    let k = l.slot as u32 * 6 + f as u32;
                    let tx = (j as u32 % LSHADOW_BLUR_GRID) * max_face;
                    let ty = (j as u32 / LSHADOW_BLUR_GRID) * max_face;
                    pass.set_viewport(tx as f32, ty as f32, face_px as f32, face_px as f32, 0.0, 1.0);
                    pass.set_scissor_rect(tx, ty, face_px, face_px);
                    pass.set_pipeline(&self.lshadow_pipe);
                    pass.set_bind_group(1, &self.lshadow.face_bg, &[k * LSHADOW_FACE_STRIDE as u32]);
                    for b in near_opaque {
                        if !box_visible(face_planes, b.lo, b.hi) {
                            continue;
                        }
                        match self.meshes.get(b.key.0) {
                            Some(mesh) => {
                                renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (mesh.count / 3) as u64 * b.count as u64);
                                mesh.draw_bound(&mut pass, b.start..b.start + b.count, &lbound);
                            }
                            None => missing_by_bi[bi] |= 1 << f,
                        }
                    }
                    if near_cutout.is_empty() {
                        continue;
                    }
                    pass.set_pipeline(&self.lshadow_cutout_pipe);
                    pass.set_bind_group(1, &self.lshadow.face_bg, &[k * LSHADOW_FACE_STRIDE as u32]);
                    let mut bound_t = usize::MAX;
                    for b in near_cutout {
                        if !box_visible(face_planes, b.lo, b.hi) {
                            continue;
                        }
                        if bound_t != b.key.1 {
                            let Some(bg) = self.textures.get(b.key.1) else {
                                missing_by_bi[bi] |= 1 << f;
                                continue;
                            };
                            pass.set_bind_group(2, bg, &[]);
                            bound_t = b.key.1;
                        }
                        match self.meshes.get(b.key.0) {
                            Some(mesh) => {
                                renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (mesh.count / 3) as u64 * b.count as u64);
                                mesh.draw_bound(&mut pass, b.start..b.start + b.count, &lbound);
                            }
                            None => missing_by_bi[bi] |= 1 << f,
                        }
                    }
                }
            }
            for (j, &(_, _, _, to, side)) in chunk.iter().enumerate() {
                let tx = (j as u32 % LSHADOW_BLUR_GRID) * max_face;
                let ty = (j as u32 / LSHADOW_BLUR_GRID) * max_face;
                copy(encoder, &work.lin_tex, wgpu::Origin3d { x: tx, y: ty, z: 0 }, &self.lshadow.statics_tex, to, side);
            }
        }
        for (bi, &missing) in missing_by_bi.iter().enumerate() {
            if missing != 0 {
                incomplete.push((lits[static_batches[bi].0].slot, missing));
            }
        }
        incomplete
    }

    /// 2. Updated live faces: copy cached static linear depth into the
    /// scratch grid, composite moving casters on top with `Min` blend,
    /// then convert linear depth → blurred EVSM moments (H + V passes)
    /// directly into `moments_tex`.
    fn encode_lamp_faces(&self, shown: &Shown, plan: &LampPlan, encoder: &mut wgpu::CommandEncoder) {
        let &Shown { queue, frame, .. } = shown;
        let LampPlan { lits, movers, face_movers, updates, by_slot, unit, .. } = plan;
        let max_face = *unit * 2;
        let Some(work) = self.lshadow.work.as_ref() else { return };
        let mut live_faces: Vec<(usize, usize, wgpu::Origin3d, u32)> = Vec::new();
        for u in updates {
            let li = by_slot[&u.slot];
            let count = lits[li].count;
            for f in 0..count {
                if u.live & (1 << f) != 0 {
                    let (o, side) = plan.face_rect(u.slot, f);
                    live_faces.push((li, f, o, side));
                }
            }
        }
        let max_faces = renge_core::mech::LSHADOW_MAX_LIGHTS.max(1) * 6;
        live_faces.truncate(max_faces);
        if !live_faces.is_empty() {
            let stride = LSHADOW_BLUR_STRIDE as usize;
            let mut blur_data = vec![0u8; live_faces.len() * stride];
            for (idx, &(_, _, o, side)) in live_faces.iter().enumerate() {
                let slot_in_chunk = (idx % CHUNK) as u32;
                let tx = (slot_in_chunk % LSHADOW_BLUR_GRID) * max_face;
                let ty = (slot_in_chunk / LSHADOW_BLUR_GRID) * max_face;
                let (hw, vw, vo) = lshadow_blur_kernel(side, frame.sun_cascades[0].softness);
                let raw_u = LBlurRaw {
                    tile_rect: [tx as f32, ty as f32, side as f32, 0.0],
                    atlas_rect: [o.x as f32, o.y as f32, 0.0, 0.0],
                    hw,
                    vw,
                    vo,
                };
                let off = idx * stride;
                blur_data[off..off + std::mem::size_of::<LBlurRaw>()].copy_from_slice(bytemuck::bytes_of(&raw_u));
            }
            queue.write_buffer(&work.buf, 0, &blur_data);
            for (chunk_idx, chunk) in live_faces.chunks(CHUNK).enumerate() {
                let base = chunk_idx * CHUNK;
                for (j, &(_, _, from, side)) in chunk.iter().enumerate() {
                    let tx = (j as u32 % LSHADOW_BLUR_GRID) * max_face;
                    let ty = (j as u32 / LSHADOW_BLUR_GRID) * max_face;
                    copy(encoder, &self.lshadow.statics_tex, from, &work.lin_tex, wgpu::Origin3d { x: tx, y: ty, z: 0 }, side);
                }
                if chunk.iter().any(|&(li, f, _, _)| !face_movers[li][f].is_empty()) {
                    let mut pass = face_pass(encoder, &work.lin_view, &work.depth_view, &self.shadow_globals_bg, false, "light shadow movers");
                    let lbound: Bound = std::cell::Cell::new(UNBOUND);
                    pass.set_vertex_buffer(1, self.instance_buf.slice(..));
                    for (j, &(li, f, _, face_px)) in chunk.iter().enumerate() {
                        let list = &face_movers[li][f];
                        if list.is_empty() {
                            continue;
                        }
                        let k = lits[li].slot as u32 * 6 + f as u32;
                        let tx = (j as u32 % LSHADOW_BLUR_GRID) * max_face;
                        let ty = (j as u32 / LSHADOW_BLUR_GRID) * max_face;
                        pass.set_viewport(tx as f32, ty as f32, face_px as f32, face_px as f32, 0.0, 1.0);
                        pass.set_scissor_rect(tx, ty, face_px, face_px);
                        for cutout in [false, true] {
                            let mut started = false;
                            let mut bound_t = usize::MAX;
                            for &mi in list {
                                let (at, key, cut, ..) = movers[mi as usize];
                                if cut != cutout {
                                    continue;
                                }
                                if !started {
                                    pass.set_pipeline(if cutout { &self.lshadow_cutout_pipe } else { &self.lshadow_pipe });
                                    pass.set_bind_group(1, &self.lshadow.face_bg, &[k * LSHADOW_FACE_STRIDE as u32]);
                                    started = true;
                                }
                                if cutout && bound_t != key.1 {
                                    let Some(bg) = self.textures.get(key.1) else { continue };
                                    pass.set_bind_group(2, bg, &[]);
                                    bound_t = key.1;
                                }
                                let own = if key_shader(key.1) == 0 { None } else { self.shaders.light(key_shader(key.1), false) };
                                if let Some((pipe, group)) = &own {
                                    pass.set_pipeline(pipe);
                                    pass.set_bind_group(3, group, &[]);
                                }
                                if let Some(mesh) = mesh_of(&self.meshes, &self.fine_meshes, &self.shaders, key) {
                                    renge_core::bench::perf::draw(renge_core::bench::perf::SHADOW, 1, (mesh.count / 3) as u64);
                                    mesh.draw_bound(&mut pass, at..at + 1, &lbound);
                                }
                                if own.is_some() {
                                    pass.set_pipeline(&self.lshadow_pipe);
                                }
                            }
                        }
                    }
                }
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("light shadow blur h"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &work.blur_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: crate::gpu_timing::pass("gpu: light shadow blur").as_ref().map(|t| t.render()),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&work.h_pipe);
                    for (j, &(_, _, _, side)) in chunk.iter().enumerate() {
                        let tx = (j as u32 % LSHADOW_BLUR_GRID) * max_face;
                        let ty = (j as u32 / LSHADOW_BLUR_GRID) * max_face;
                        pass.set_viewport(tx as f32, ty as f32, side as f32, side as f32, 0.0, 1.0);
                        pass.set_scissor_rect(tx, ty, side, side);
                        pass.set_bind_group(0, &work.h_bg, &[((base + j) as u64 * LSHADOW_BLUR_STRIDE) as u32]);
                        pass.draw(0..3, 0..1);
                    }
                }
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("light shadow blur v"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.lshadow.moments_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: crate::gpu_timing::pass("gpu: light shadow blur").as_ref().map(|t| t.render()),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&work.v_pipe);
                    pass.set_bind_group(1, &work.v_bg, &[]);
                    for (j, &(_, _, o, side)) in chunk.iter().enumerate() {
                        pass.set_viewport(o.x as f32, o.y as f32, side as f32, side as f32, 0.0, 1.0);
                        pass.set_scissor_rect(o.x, o.y, side, side);
                        pass.set_bind_group(0, &work.pass_bg, &[((base + j) as u64 * LSHADOW_BLUR_STRIDE) as u32]);
                        pass.draw(0..3, 0..1);
                    }
                }
            }
        }
    }
}

/// The lamps with a slot, and what each of their faces sees.
fn shadowed_lamps(lights: &[LightRaw]) -> Vec<Lamp<'_>> {
    lights
        .iter()
        .filter(|l| l.extra[3] >= 0.0 && (l.extra[3] as usize) < renge_core::mech::LSHADOW_MAX_LIGHTS)
        .map(|light| {
            let pos = Vec3::from_slice(&light.pos_range[..3]);
            let range = light.pos_range[3];
            let (faces, origin, inv, count) = match LightShadows::surface_face(light, pos, range) {
                Some((vp, axis, origin, inv)) => ([(vp, axis); 6], origin, inv, 1),
                None => (LightShadows::faces(pos, range), pos, range.max(1e-3).recip(), 6),
            };
            let reach = range + light.extra[0].hypot(light.extra[1]);
            Lamp { slot: light.extra[3] as usize, light, planes: faces.map(|f| frustum(f.0)), faces, origin, inv, count, pos, reach }
        })
        .collect()
}
