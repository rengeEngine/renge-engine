//! What a frame draws: which static batches and moving things the camera or a
//! shadow sees, and the instances of the moving ones.

use super::*;

impl Renderer {
    /// Draws the big solid things into the small depth picture the others are
    /// tested against (occlusion.rs).
    pub(super) fn build_occlusion(&mut self, shown: &Shown, off: &CullOff) {
        let &Shown { frame, cam, vp_rel, ref planes, draw_distance, .. } = shown;
        if !off.occlusion && !frame.wireframe {
            let _occ_scope = renge_core::bench::scope("r_occlusion");
            let dyn_key = (self.items_generation, self.static_gen, self.mesh_gen, self.dyn_occluders.len());
            let occ_key = (
                vp_rel.to_cols_array().map(f32::to_bits),
                [cam.x.to_bits(), cam.y.to_bits(), cam.z.to_bits()],
                draw_distance.to_bits(),
                off.frustum,
                dyn_key,
            );
            if self.cull_scratch.occ_build_key != Some(occ_key) {
                self.cull_scratch.occ_build_key = Some(occ_key);
                if self.cull_scratch.dyn_occ_key != dyn_key {
                    self.cull_scratch.dyn_occ_key = dyn_key;
                    self.cull_scratch.dyn_occ_boxes.clear();
                    for r in &self.dyn_occluders {
                        let Some(item) = self.items.get(r) else { continue };
                        for d in &item.draws {
                            if !shows(d) || pass_of(d) != Some(Pass::Opaque) || d.alpha < 0.999 || d.shader != 0 {
                                continue;
                            }
                            let mslot = mesh_slot(d);
                            let Some(m) = self.meshes.get(mslot) else { continue };
                            if m.storage || m.cull == Some(false) {
                                continue;
                            }
                            let Some((olo, ohi)) = m.occluder else { continue };
                            let raw = to_raw(d);
                            if !raw_is_solid_occluder(&raw) {
                                continue;
                            }
                            if let Some(ob) = crate::occlusion::OccluderBox::from_part(
                                u32::MAX,
                                raw.r0,
                                raw.r1,
                                raw.r2,
                                [raw.size[0], raw.size[1], raw.size[2]],
                                olo,
                                ohi,
                            ) {
                                self.cull_scratch.dyn_occ_boxes.push(ob);
                            }
                        }
                    }
                }
                let st_raw = &self.st.raw;
                self.occlusion.build(
                    vp_rel,
                    cam,
                    planes,
                    draw_distance,
                    &self.st.occluders,
                    &self.st.occluder_cells,
                    |slot| st_raw.get(slot as usize).is_some_and(raw_is_solid_occluder),
                    &self.cull_scratch.dyn_occ_boxes,
                );
            }
        } else {
            self.cull_scratch.occ_build_key = None;
            self.occlusion.build(vp_rel, cam, planes, draw_distance, &[], &[], |_| false, &[]);
        }
    }

    /// The static batches in view, as ranges of `static_buf`.
    pub(super) fn see_static(&mut self, shown: &Shown, stats: &mut RenderStats) -> Vec<StaticRange> {
        let &Shown { cam, ref planes, mesh_lod_view, lod_k, draw_distance, .. } = shown;
        let _scope = renge_core::bench::scope("r_static_cull");
        // Static batches: frustum + occlusion test per cell, then trim the smallest parts.
        // Pre-classify each spatial cell once so occluded or out-of-frustum
        // cells skip all their batches in O(1), and fully-visible cells skip
        // per-batch frustum/occlusion tests.
        let mut cell_cull = std::mem::take(&mut self.cull_scratch.cell_cull);
        cell_cull.clear();
        cell_cull.reserve(self.st.cells.list.len());
        let draw_dist_sq = draw_distance * draw_distance;
        for cell in &self.st.cells.list {
            let state = match cell.bounds {
                None => 0u8,
                Some((clo, chi)) => {
                    if !box_visible_rel(planes, cam, clo, chi) || box_distance(cam, clo, chi) > draw_distance {
                        0u8
                    } else {
                        let occ = self.occlusion.test_aabb(clo, chi);
                        if occ == crate::occlusion::Visibility::Occluded {
                            0u8
                        } else if occ == crate::occlusion::Visibility::Visible
                            && box_inside_rel(planes, cam, clo, chi)
                            && (!draw_distance.is_finite() || {
                                let far = (cam - clo).abs().max((cam - chi).abs());
                                far.length_squared() <= draw_dist_sq
                            })
                        {
                            1u8
                        } else {
                            2u8
                        }
                    }
                }
            };
            cell_cull.push(state);
        }
        let mut static_ranges = std::mem::take(&mut self.cull_scratch.static_ranges);
        static_ranges.clear();
        let mut push_range = |pass, key: (usize, usize), start, end, lo: Vec3, hi: Vec3| {
            let lod = self
                .meshes
                .get(key.0)
                .map_or(0, |mesh| mesh.scene_lod_box(mesh_lod_view, lo, hi, &self.st.raw[start as usize..end as usize]));
            match static_ranges.last_mut() {
                Some(last) if last.0 == pass && last.1 == key && last.3 == start && last.4 == lod => last.3 = end,
                _ => static_ranges.push((pass, key, start, end, lod)),
            }
        };
        for b in &self.st.batches {
            let cstate = cell_cull.get(b.cell as usize).copied().unwrap_or(2);
            if cstate == 0 {
                stats.culled_batches += 1;
                continue;
            }
            let (distance, occ_vis, straddles_frustum, straddles_dist) = if cstate == 1 {
                (box_distance(cam, b.lo, b.hi), crate::occlusion::Visibility::Visible, false, false)
            } else {
                if !box_visible_rel(planes, cam, b.lo, b.hi) {
                    stats.culled_batches += 1;
                    continue;
                }
                let distance = box_distance(cam, b.lo, b.hi);
                if distance > draw_distance {
                    stats.culled_batches += 1;
                    continue;
                }
                let occ_vis = self.occlusion.test_aabb(b.lo, b.hi);
                if occ_vis == crate::occlusion::Visibility::Occluded {
                    stats.culled_batches += 1;
                    continue;
                }
                let straddles_frustum = !box_inside_rel(planes, cam, b.lo, b.hi);
                let straddles_dist = draw_distance.is_finite() && {
                    let far = (cam - b.lo).abs().max((cam - b.hi).abs());
                    far.length_squared() > draw_dist_sq
                };
                (distance, occ_vis, straddles_frustum, straddles_dist)
            };
            let r_min = lod_k * distance;
            let radii = &self.st.radii[b.start as usize..(b.start + b.count) as usize];
            let n = radii.partition_point(|r| *r >= r_min) as u32;
            stats.lod_skipped += (b.count - n) as usize;
            if n == 0 {
                continue;
            }
            let tris_per_inst = self.meshes.get(b.key.0).map_or(0, |m| m.count / 3);
            let per_inst_occ = occ_vis == crate::occlusion::Visibility::Partial
                && (tris_per_inst >= 200 || n.saturating_mul(tris_per_inst) >= 600);
            let has_hidden = self.st.cells.list[b.cell as usize].hidden > 0;
            if straddles_frustum || straddles_dist || per_inst_occ || has_hidden {
                let mut run_start = u32::MAX;
                for slot in b.start..b.start + n {
                    let raw = &self.st.raw[slot as usize];
                    let mut keep = raw.size[0] > 0.0;
                    if keep && (straddles_frustum || straddles_dist) {
                        let centre = Vec3::new(raw.r0[3], raw.r1[3], raw.r2[3]);
                        let rad = self.st.radii[slot as usize];
                        if straddles_frustum && !sphere_visible_rel(planes, cam, centre, rad) {
                            keep = false;
                        } else if straddles_dist && mesh_lod_view.distance_squared(raw) > draw_dist_sq {
                            keep = false;
                            stats.lod_skipped += 1;
                        }
                    }
                    if keep && per_inst_occ {
                        let (ilo, ihi) = raw_aabb(raw);
                        if self.occlusion.is_occluded(ilo, ihi) {
                            keep = false;
                        }
                    }
                    if keep {
                        if run_start == u32::MAX {
                            run_start = slot;
                        }
                    } else if run_start != u32::MAX {
                        push_range(b.pass, b.key, run_start, slot, b.lo, b.hi);
                        run_start = u32::MAX;
                    }
                }
                if run_start != u32::MAX {
                    push_range(b.pass, b.key, run_start, b.start + n, b.lo, b.hi);
                }
                continue;
            }
            push_range(b.pass, b.key, b.start, b.start + n, b.lo, b.hi);
        }
        self.cull_scratch.cell_cull = cell_cull;
        static_ranges
    }

    /// This frame's own instances: what moves, is new or see-through, and
    /// what only a shadow shows.
    pub(super) fn see_moving(&mut self, shown: &Shown, static_ranges: Vec<StaticRange>, stats: &mut RenderStats) -> Listed {
        let &Shown { frame, ref sun_cascades, cam, ref planes, mesh_lod_view, lod_k, draw_distance, blend_axis, .. } = shown;
        let draw_dist_sq = draw_distance * draw_distance;
        let r_scope = renge_core::bench::scope("r_per_frame_cull");
        // Per-frame items: moving, new and see-through parts. Reuse persistent
        // scratch buffers to avoid per-frame heap allocations.
        let mut scratch = std::mem::take(&mut self.cull_scratch);
        scratch.dyn_opaque.clear();
        scratch.dyn_cutout.clear();
        scratch.dyn_decal.clear();
        scratch.blended.clear();
        scratch.surface_decals.clear();
        scratch.water.clear();
        scratch.raw.clear();
        scratch.shadow_opaque.clear();
        scratch.shadow_cutout.clear();
        let dyn_opaque = &mut scratch.dyn_opaque;
        let dyn_cutout = &mut scratch.dyn_cutout;
        let dyn_decal = &mut scratch.dyn_decal;
        let blended = &mut scratch.blended;
        let surface_decals = &mut scratch.surface_decals;
        let water = &mut scratch.water;
        // Moving casters the view leaves out (out of view, past the draw
        // distance or too small on screen) that can still cast into a sun
        // cascade or a shadowed light's range: drawn into those shadow maps
        // only. Studio culls casters by each shadow view's own volume, never
        // by the camera's [verified: Studio 0.748
        // ShadowCascadeDispatchView::cullJob queries the octree with the
        // cascade's light frustum (Frustum::expandCameraWithBorderAndExtendDepth),
        // ShadowFrustumDispatchView::cullJob a light's].
        let shadow_opaque = &mut scratch.shadow_opaque;
        let shadow_cutout = &mut scratch.shadow_cutout;
        let shadow_cull = frame.quality.unwrap_or(crate::quality::Profile::at(21)).shadow_cull_texels();
        // Each cascade's caster box (cascade-relative) and its smallest caster radius (studs).
        let cascade_reach: Vec<([glam::Vec4; 5], Vec3, f32)> = if frame.shadows {
            sun_cascades
                .iter()
                .map(|c| {
                    (
                        frustum(c.caster_view_proj_rel()),
                        c.centre,
                        shadow_cull * 2.0 * c.radius / c.tile.min(SHADOW_SIZE).max(1) as f32,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        // Each shadowed light's position and reach (its range around the
        // whole emitting rectangle, as its shadow pass below).
        let lit_reach: Vec<(Vec3, f32)> = if self.reduced || self.lshadow.disabled {
            Vec::new()
        } else {
            frame.lights[..frame.lights.len().min(renge_core::mech::MAX_LIGHTS)]
                .iter()
                .filter(|l| l.extra[3] >= 0.0 && (l.extra[3] as usize) < renge_core::mech::LSHADOW_MAX_LIGHTS)
                .map(|l| (Vec3::from_slice(&l.pos_range[..3]), l.pos_range[3] + l.extra[0].hypot(l.extra[1])))
                .collect()
        };
        let any_shadow = !cascade_reach.is_empty() || !lit_reach.is_empty();
        // A caster out of view casts into it only if its shadow, the
        // sphere swept SUN_SHADOW_SWEEP studs the way the light travels,
        // reaches the view [verified: Studio 0.748
        // ShadowCascadeDispatchView::shouldVisitNode tests the node swept
        // 2000 studs along the light against the camera's planes].
        let sweep = sun_cascades[0].travel * renge_core::mech::SUN_SHADOW_SWEEP;
        let shadow_in_view = |c: Vec3, r: f32| {
            let rel = c - cam;
            planes.iter().all(|p| {
                let n = p.truncate();
                n.dot(rel).max(n.dot(rel + sweep)) + p.w >= -r
            })
        };
        let casts_into = |c: Vec3, r: f32| {
            (shadow_in_view(c, r)
                && cascade_reach
                    .iter()
                    .any(|(p, centre, r_min)| r >= *r_min && sphere_visible_rel(p, *centre, c, r)))
                || lit_reach.iter().any(|(p, reach)| (c - *p).length() <= reach + r)
        };
        // Terrain water's whole box is in view (its pieces may all be culled):
        // the frame still takes the water path, as with the water drawn whole.
        let mut water_seen = false;
        let pf_key = (self.items_generation, self.static_gen, self.mesh_gen, self.per_frame.len());
        if scratch.per_frame_key != pf_key {
            scratch.per_frame_key = pf_key;
            scratch.per_frame_bounds.clear();
            scratch.per_frame_bounds.reserve(self.per_frame.len());
            for &r in &self.per_frame {
                let Some(item) = self.items.get(&r) else { continue };
                let hl_glass = self.highlighted_glass.contains(&r);
                let mut center = Vec3::ZERO;
                let mut radius = -1.0f32;
                let mut flags = 0u8;
                for d in &item.draws {
                    if !shows_for(d, hl_glass) {
                        continue;
                    }
                    let dr = radius_of(d);
                    if radius < 0.0 {
                        center = d.xf.pos;
                        radius = dr;
                    } else {
                        radius = radius.max((d.xf.pos - center).length() + dr);
                    }
                    if d.front {
                        flags |= 4;
                    }
                    let pass = pass_of(d);
                    if d.cast_shadow && matches!(pass, Some(Pass::Opaque | Pass::Cutout)) {
                        flags |= 1;
                        if self.meshes.get(mesh_slot(d)).is_some_and(|m| m.storage) {
                            flags |= 2;
                        }
                    }
                }
                if radius >= 0.0 {
                    scratch.per_frame_bounds.push((r, center, radius, flags));
                }
            }
        }
        let occ_active = self.occlusion.is_active();
        for &(r, b_center, b_rad, b_flags) in &scratch.per_frame_bounds {
            let in_view = sphere_visible_rel(planes, cam, b_center, b_rad);
            let dist = (b_center - cam).length();
            let occluded_whole = in_view
                && occ_active
                && (b_flags & (2 | 4)) == 0
                && self.occlusion.is_occluded(b_center - Vec3::splat(b_rad), b_center + Vec3::splat(b_rad));
            if !in_view || occluded_whole || dist - b_rad > draw_distance || b_rad < lod_k * (dist - b_rad).max(0.0) {
                if (b_flags & 2) == 0 && !(any_shadow && (b_flags & 1) != 0 && casts_into(b_center, b_rad)) {
                    stats.lod_skipped += usize::from(in_view && !occluded_whole);
                    continue;
                }
            }
            let Some(item) = self.items.get(&r) else {
                continue;
            };
            let hl_glass = self.highlighted_glass.contains(&r);
            let host_visible = item
                .draws
                .first()
                .is_some_and(|h| h.tex_mode != TexMode::Decal && shows_for(h, hl_glass));
            // Only decals hosted on a visible, opaque, non-ForceField part
            // (`Transparency == 0`) sit on geometry that wrote opaque depth and
            // belong in the pre-refraction `surface_decals` pass. Decals on
            // invisible (`Transparency >= 1`) or semi-transparent hosts sort in
            // `blended` after Glass/Water so foreground decals composite over
            // Glass behind them and behind-Glass decals are occluded by Glass depth.
            let solid_host = item.draws.first().is_some_and(|h| {
                h.tex_mode != TexMode::Decal
                    && shows_for(h, hl_glass)
                    && h.alpha >= 0.999
                    && h.material_id != 1584
                    && !custom::blends(h.shader)
            });
            for d in &item.draws {
                let rad = radius_of(d);
                if !shows_for(d, hl_glass) {
                    continue;
                }
                let in_view = !occluded_whole && sphere_visible_rel(planes, cam, d.xf.pos, rad);
                let dist = (d.xf.pos - cam).length();
                let occluded_draw = in_view
                    && occ_active
                    && (b_flags & (2 | 4)) == 0
                    && d.material != 5.0
                    && self.occlusion.is_occluded(d.xf.pos - Vec3::splat(rad), d.xf.pos + Vec3::splat(rad));
                // Match the static batch's nearest box distance at the draw
                // boundary, including broad, thin Parts that face the camera.
                let beyond_limit = dist > draw_distance && (dist - rad > draw_distance
                    || mesh_lod_view.distance_squared(&to_raw(d)) > draw_dist_sq);
                if !in_view || occluded_draw || beyond_limit || rad < lod_k * (dist - rad).max(0.0) {
                    stats.lod_skipped += usize::from(in_view && !occluded_draw);
                    let pass = pass_of(d);
                    if any_shadow && d.cast_shadow && matches!(pass, Some(Pass::Opaque | Pass::Cutout)) {
                        // (a skinned mesh's vertices can leave its box: kept)
                        if self.meshes.get(mesh_slot(d)).is_some_and(|m| m.storage) || casts_into(d.xf.pos, rad) {
                            let list = if pass == Some(Pass::Opaque) { &mut *shadow_opaque } else { &mut *shadow_cutout };
                            list.push((draw_key(d), to_raw(d), rad));
                        }
                    }
                    continue;
                }
                // A piece of terrain water: frustum-culled and occlusion-culled by its own box
                // (every piece has the whole water's box; game_view.rs).
                let piece_hidden = d.material == 5.0
                    && d.custom_mesh.is_some()
                    && self.meshes.get(mesh_slot(d)).and_then(|m| m.bounds).is_some_and(|(lo, hi)| {
                        let c = d.xf.pos + d.xf.rot * ((lo + hi) * 0.5 * d.size);
                        let half = (hi - lo) * 0.5 * d.size;
                        let rad_p = half.length();
                        if !sphere_visible_rel(planes, cam, c, rad_p) {
                            return true;
                        }
                        if self.occlusion.is_active() {
                            let r = d.xf.rot;
                            let ext = r.x_axis.abs() * half.x + r.y_axis.abs() * half.y + r.z_axis.abs() * half.z;
                            return self.occlusion.is_occluded(c - ext, c + ext);
                        }
                        false
                    });
                let raw = to_raw(d);
                match pass_of(d) {
                    Some(Pass::Opaque) => dyn_opaque.push((draw_key(d), raw, rad)),
                    Some(Pass::Cutout) => dyn_cutout.push((draw_key(d), raw, rad)),
                    Some(Pass::Decal) => dyn_decal.push((draw_key(d), raw)),
                    // A see-through union is drawn two-sided (its winding
                    // isn't trusted): from inside its box every face Studio
                    // would draw faces away, so nothing shows (Place B's
                    // camera inside a Neon union). File meshes have known
                    // sides: Studio draws a translucent sheet's front from
                    // inside its box and culls its back (both sides when
                    // DoubleSided; checks/translucent-inside), as the GPU
                    // does here. (Not terrain water, material 5, nor
                    // decals: their boxes span the map / the host.)
                    None if d.custom_mesh.is_some() && !self.culling_known(mesh_slot(d)) && d.material != 5.0 && d.tex_mode != TexMode::Decal && camera_inside(d, cam) => {}
                    // Terrain water: its own pass (water.rs).
                    None if d.custom_mesh.is_some() && d.material == 5.0 => {
                        water_seen = true;
                        if !piece_hidden {
                            water.push((draw_key(d), raw));
                        }
                    }
                    None if solid_host && d.tex_mode == TexMode::Decal && d.texture.is_some() => {
                        surface_decals.push((dist, draw_key(d), raw))
                    }
                    None => {
                        let sort_pos = if !host_visible && d.tex_mode == TexMode::Decal {
                            self.meshes
                                .get(mesh_slot(d))
                                .and_then(|m| m.bounds)
                                .map_or(d.xf.pos, |(lo, hi)| {
                                    d.xf.pos + d.xf.rot * ((lo + hi) * 0.5 * d.size)
                                })
                        } else {
                            d.xf.pos
                        };
                        let depth = (sort_pos - cam).dot(blend_axis);
                        blended.push((depth, draw_key(d), raw));
                    }
                }
            }
        }
        drop(r_scope);
        self.list_instances(shown, static_ranges, scratch, cascade_reach, shadow_cull, water_seen, stats)
    }

    /// Sorts what `see_moving` found and writes it to `instance_buf`.
    #[allow(clippy::too_many_arguments)]
    fn list_instances(
        &mut self,
        shown: &Shown,
        static_ranges: Vec<StaticRange>,
        mut scratch: CullScratch,
        cascade_reach: Vec<CascadeReach>,
        shadow_cull: f32,
        water_seen: bool,
        stats: &mut RenderStats,
    ) -> Listed {
        let &Shown { device, queue, frame, .. } = shown;
        let _scope = renge_core::bench::scope("r_sort_upload");
        let CullScratch { dyn_opaque, dyn_cutout, dyn_decal, blended, surface_decals, water, shadow_opaque, shadow_cutout, raw, .. } = &mut scratch;
        // (stable sorts of indices: the same order as sorting the 144-byte
        // instances in place, without moving them around)
        sort_stable_by(dyn_opaque, |a, b| a.0.cmp(&b.0));
        sort_stable_by(dyn_cutout, |a, b| a.0.cmp(&b.0));
        sort_stable_by(dyn_decal, |a, b| a.0.cmp(&b.0));
        sort_stable_by(shadow_opaque, |a, b| a.0.cmp(&b.0));
        sort_stable_by(shadow_cutout, |a, b| a.0.cmp(&b.0));
        // Refractive glass replaces the pixel from a snapshot. On devices
        // without that binding, glass uses ordinary alpha blending and must
        // share the depth order of other translucent parts and effects.
        let glass_count = if self.tight {
            sort_stable_by(blended, |a, b| b.0.total_cmp(&a.0));
            0
        } else {
            sort_stable_by(blended, |a, b| transparent_order(a.2.extra[0], a.0, b.2.extra[0], b.0));
            blended.partition_point(|e| (e.2.extra[0] as u32 & 7) == 3)
        };
        // Back to front; equal distances keep source order (stable sort).
        sort_stable_by(surface_decals, |a, b| b.0.total_cmp(&a.0));
        raw.reserve(
            dyn_opaque.len()
                + dyn_cutout.len()
                + dyn_decal.len()
                + surface_decals.len()
                + blended.len()
                + water.len()
                + shadow_opaque.len()
                + shadow_cutout.len(),
        );
        raw.extend(dyn_opaque.iter().map(|e| e.1));
        raw.extend(dyn_cutout.iter().map(|e| e.1));
        raw.extend(dyn_decal.iter().map(|e| e.1));
        raw.extend(surface_decals.iter().map(|e| e.2));
        raw.extend(blended.iter().map(|e| e.2));
        raw.extend(water.iter().map(|e| e.1));
        raw.extend(shadow_opaque.iter().map(|e| e.1));
        raw.extend(shadow_cutout.iter().map(|e| e.1));
        if raw.len() > self.instance_cap {
            self.instance_cap = raw.len().next_power_of_two();
            let old = std::mem::replace(
                &mut self.instance_buf,
                Self::make_buf(
                    device,
                    "instances",
                    self.instance_cap * std::mem::size_of::<InstanceRaw>(),
                ),
            );
            drop(old);
        }
        if !raw.is_empty() {
            queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(raw));
        }
        // Runs of equal keys in a per-frame list → (key, start, end) in `raw`.
        let runs = |keys: &mut dyn Iterator<Item = (usize, usize)>,
                    base: u32|
         -> Vec<((usize, usize), u32, u32)> {
            let mut out: Vec<((usize, usize), u32, u32)> = Vec::new();
            for (i, k) in keys.enumerate() {
                let at = base + i as u32;
                match out.last_mut() {
                    Some(l) if l.0 == k && l.2 == at => l.2 = at + 1,
                    _ => out.push((k, at, at + 1)),
                }
            }
            out
        };
        let mut base = 0u32;
        let opaque_runs = runs(&mut dyn_opaque.iter().map(|e| e.0), base);
        base += dyn_opaque.len() as u32;
        let cutout_runs = runs(&mut dyn_cutout.iter().map(|e| e.0), base);
        base += dyn_cutout.len() as u32;
        let decal_runs = runs(&mut dyn_decal.iter().map(|e| e.0), base);
        base += dyn_decal.len() as u32;
        let surface_decal_runs = runs(&mut surface_decals.iter().map(|e| e.1), base);
        base += surface_decals.len() as u32;
        let (blend_cast_runs, blend_cast_cutout_runs) = blend_casters(&blended, base);
        let glass_end = base + glass_count as u32;
        let mut blend_runs = runs(&mut blended[..glass_count].iter().map(|e| e.1), base);
        for (i, e) in blended[glass_count..].iter().enumerate() {
            let at = glass_end + i as u32;
            let is_decal = e.2.extra[3] == DECAL_TEX_MODE;
            match blend_runs.last_mut() {
                Some(l)
                    if l.1 >= glass_end
                        && l.0 == e.1
                        && l.2 == at
                        && (raw[l.1 as usize].extra[3] == DECAL_TEX_MODE) == is_decal =>
                {
                    l.2 = at + 1;
                }
                _ => blend_runs.push((e.1, at, at + 1)),
            }
        }
        base += blended.len() as u32;
        let water_runs = runs(&mut water.iter().map(|e| e.0), base);
        // (the shadow-only casters follow the water)
        let shadow_only_base = base + water.len() as u32;
        stats.shadow_only = shadow_opaque.len() + shadow_cutout.len();
        // See-through Neon blends against the opaque snapshot too
        // (shaders/scene neon_over_scene).
        let has_neon = blended[glass_count..].iter().any(|e| (e.2.extra[0] as u32 & 7) == 1);
        let raw_len = raw.len();
        stats.items = self.items.len();
        stats.static_instances = self.st.used - self.st.hidden;
        stats.batches = self.st.batches.len();
        stats.per_frame_items = self.per_frame.len();
        stats.drawn_instances = static_ranges
            .iter()
            .map(|r| (r.3 - r.2) as usize)
            .sum::<usize>()
            + raw_len
            - shadow_opaque.len()
            - shadow_cutout.len();
        if frame.lines.len() > self.line_cap {
            self.line_cap = frame.lines.len().next_power_of_two();
            let old = std::mem::replace(
                &mut self.line_buf,
                Self::make_buf(
                    device,
                    "lines",
                    self.line_cap * std::mem::size_of::<LineVertex>(),
                ),
            );
            drop(old);
        }
        if !frame.lines.is_empty() {
            queue.write_buffer(&self.line_buf, 0, bytemuck::cast_slice(frame.lines));
        }
        Listed {
            static_ranges, scratch, opaque_runs, cutout_runs, decal_runs, surface_decal_runs, blend_runs, water_runs,
            blend_cast_runs, blend_cast_cutout_runs, glass_count, glass_end, shadow_only_base, water_seen, has_neon,
            shadow_cull, cascade_reach,
        }
    }
}
