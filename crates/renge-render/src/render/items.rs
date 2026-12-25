//! What is in the scene: each part's draws, and the static ones baked into cells that are only written again when they change.

use super::*;

/// Studs per side of the cells static parts are grouped into.
pub(super) const CELL: f32 = renge_core::mech::RENDER_CELL;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum ItemState {
    /// New: drawn per frame until its cell's static batches are rebuilt.
    Pending,
    /// In the static buffer: slot per draw (u32::MAX = not drawn).
    Static(Vec<u32>),
    /// Moves (or is see-through): drawn per frame.
    Dynamic,
}

/// One part's draws (the part itself plus its decals).
pub(super) struct Item {
    pub(super) draws: Vec<PartDraw>,
    pub(super) state: ItemState,
    /// Last time the part changed place or look (Dynamic parts quiet for
    /// DYNAMIC_SETTLE_S go back to the static batches).
    pub(super) moved: Instant,
    /// The static cell (`StaticLayout::cells`) a Pending or Static item
    /// belongs to; `NO_CELL` otherwise.
    pub(super) cell: u32,
}

/// `Item::cell` of an item in no static cell.
pub(super) const NO_CELL: u32 = u32::MAX;

/// Same place within float noise: a CFrame write of the same value comes
/// back through the scene's transform maths with its low bits changed.
pub(super) fn near_xf(a: &renge_core::math::Xform, b: &renge_core::math::Xform) -> bool {
    a.pos.abs_diff_eq(b.pos, 1e-4) && a.rot.abs_diff_eq(b.rot, 1e-5)
}

pub(super) struct Batch {
    pub(super) pass: Pass,
    pub(super) key: (usize, usize),
    pub(super) lo: Vec3,
    pub(super) hi: Vec3,
    pub(super) start: u32,
    pub(super) count: u32,
    /// The cell (`StaticLayout::cells`) whose region holds it.
    pub(super) cell: u32,
}

/// Anchored, opaque parts: uploaded once and kept per RENDER_CELL cell
/// (render/static_cells.rs). Each cell owns a region of the static buffer sorted
/// by (pass, mesh/texture, size), so each (pass, mesh/texture) of a cell is
/// one instanced draw that can be culled and trimmed of its smallest parts
/// with distance; the batches are drawn in (pass, mesh/texture, cell) order.
/// New and removed parts rebuild only their cell.
#[derive(Default)]
pub(super) struct StaticLayout {
    pub(super) raw: Vec<InstanceRaw>,
    /// Bounding radius per instance (descending within a batch).
    pub(super) radii: Vec<f32>,
    /// Every cell's batches, in (pass, mesh/texture, cell) order.
    pub(super) batches: Vec<Batch>,
    /// Conservative solid occluder boxes extracted from opaque static parts,
    /// grouped by cell, each cell's sorted by surface area descending.
    pub(super) occluders: Vec<crate::occlusion::OccluderBox>,
    pub(super) occluder_cells: Vec<crate::occlusion::OccluderCell>,
    /// Slots in batches whose part left (drawn as nothing until its cell
    /// is rebuilt).
    pub(super) hidden: usize,
    /// Slots in batches.
    pub(super) used: usize,
    /// Slots changed in place, uploaded next frame.
    pub(super) writes: Vec<u32>,
    /// One of `writes` changed what the depth-only shadow passes read
    /// (`casts_same`), not just how the part looks.
    pub(super) caster_writes: bool,
    /// Bounding spheres (before and after) of in-place caster changes since
    /// the last frame: SunCache drops only the cascades they reach.
    pub(super) caster_dirty: Vec<(Vec3, f32)>,
    /// The cells, their regions and builds (render/static_cells.rs).
    pub(super) cells: static_cells::Cells,
}

/// Whether the shadow passes (vs_shadow: depth only) draw two instances
/// the same: their transform, size and CastShadow bit. A script recolouring
/// a static part every frame (a game's lamps) leaves its shadow alone.
pub(super) fn casts_same(a: &InstanceRaw, b: &InstanceRaw) -> bool {
    a.r0 == b.r0
        && a.r1 == b.r1
        && a.r2 == b.r2
        && a.size[..3] == b.size[..3]
        && (a.extra[1] as u32 & NO_SHADOW_BIT) == (b.extra[1] as u32 & NO_SHADOW_BIT)
}

/// A stable sort of `v` by `cmp` that moves only indices while comparing,
/// then gathers once: the order `v.sort_by(cmp)` gives.
pub(super) fn sort_stable_by<T: Copy>(v: &mut Vec<T>, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
    if v.len() < 2 {
        return;
    }
    let mut order: Vec<u32> = (0..v.len() as u32).collect();
    order.sort_by(|a, b| cmp(&v[*a as usize], &v[*b as usize]));
    if order.iter().enumerate().all(|(i, o)| *o as usize == i) {
        return;
    }
    *v = order.iter().map(|i| v[*i as usize]).collect();
}

/// An instance's bounding sphere (centre from its transform).
pub(super) fn raw_sphere(raw: &InstanceRaw, radius: f32) -> (Vec3, f32) {
    (Vec3::new(raw.r0[3], raw.r1[3], raw.r2[3]), radius.max(Vec3::from_slice(&raw.size[..3]).length() * 0.5))
}

/// A hasher for Refs (random 128-bit ids, so a multiply-xor mix spreads
/// them): the renderer looks parts up by Ref every frame, and SipHash was
/// a measurable share of that.
#[derive(Default, Clone, Copy)]
pub struct RefHasher(u64);

impl std::hash::Hasher for RefHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(b));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(26) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_u128(&mut self, v: u128) {
        self.write_u64(v as u64);
        self.write_u64((v >> 64) as u64);
    }
    fn write_isize(&mut self, v: isize) {
        self.write_u64(v as u64);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
}

pub type RefMap<V> = HashMap<Ref, V, std::hash::BuildHasherDefault<RefHasher>>;

pub type RefSet = HashSet<Ref, std::hash::BuildHasherDefault<RefHasher>>;

/// `f32::total_cmp`'s order as unsigned integers.
pub(super) fn total_order_bits(r: f32) -> u32 {
    let b = r.to_bits() as i32;
    (b ^ ((((b >> 31) as u32) >> 1) as i32)) as u32 ^ 0x8000_0000
}

#[test]
pub(super) fn total_order_bits_sort_as_total_cmp() {
    let v = [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0, 1.5, -1.5, 1e-40, -1e-40, 3.0e38, 0.25, 7.0];
    for a in v {
        for b in v {
            assert_eq!(a.total_cmp(&b), total_order_bits(a).cmp(&total_order_bits(b)), "{a} {b}");
        }
    }
}

pub(super) fn spread(v: u64) -> u64 {
    let mut x = v & 0x1f_ffff;
    x = (x | x << 32) & 0x1f_0000_0000_ffff;
    x = (x | x << 16) & 0x1f_0000_ff00_00ff;
    x = (x | x << 8) & 0x100f_00f0_0f00_f00f;
    x = (x | x << 4) & 0x10c3_0c30_c30c_30c3;
    (x | x << 2) & 0x1249_2492_4924_9249
}

/// Z-order of a cell, so neighbouring cells sit next to each other.
pub(super) fn morton(c: [i32; 3]) -> u64 {
    let o = |v: i32| (v + (1 << 20)) as u64;
    spread(o(c[0])) | spread(o(c[1])) << 1 | spread(o(c[2])) << 2
}

pub(super) const HIDDEN: InstanceRaw = InstanceRaw {
    r0: [0.0; 4],
    r1: [0.0; 4],
    r2: [0.0; 4],
    size: [0.0; 4],
    color: [0.0; 4],
    extra: [0.0; 4],
    uvt: [0.0; 4],
    emissive: [0.0; 4],
    tint: [0.0; 4],
};

/// Keep the static slots and the moving list in step with an item's draws.
pub(super) fn update_item_slots(
    r: Ref,
    item: &mut Item,
    st: &mut StaticLayout,
    per_frame: &mut RefSet,
    same_place: bool,
    same_bounds: bool,
    static_ok: bool,
) {
    match &item.state {
        ItemState::Static(slots) if same_place && static_ok => {
            for (d, &s) in item.draws.iter().zip(slots) {
                if s != u32::MAX {
                    let raw = to_raw(d);
                    if !casts_same(&st.raw[s as usize], &raw) {
                        st.caster_writes = true;
                        st.caster_dirty.push(raw_sphere(&st.raw[s as usize], st.radii[s as usize]));
                        st.caster_dirty.push(raw_sphere(&raw, radius_of(d)));
                    }
                    st.raw[s as usize] = raw;
                    st.writes.push(s);
                }
            }
        }
        // Mesh/texture/material finished loading on a stationary part: re-join
        // its static cell as Pending rather than demoting to Dynamic for DYNAMIC_SETTLE_S.
        ItemState::Static(_) if same_bounds && static_ok => {
            st.hide(item);
            st.leave(r, item);
            item.state = ItemState::Pending;
            st.join(r, item);
            per_frame.insert(r);
        }
        ItemState::Static(_) => {
            st.hide(item);
            st.leave(r, item);
            item.state = ItemState::Dynamic;
            per_frame.insert(r);
        }
        ItemState::Pending if !same_bounds || !static_ok => {
            st.leave(r, item);
            item.state = ItemState::Dynamic;
        }
        ItemState::Pending if !same_place => st.invalidate_pending_draws(item),
        _ => {}
    }
    if !same_bounds {
        item.moved = Instant::now();
    }
}

impl Renderer {
    /// Bumps whenever the static scene is rebuilt: the scene environment
    /// probe's world revision (env_probe.rs).
    pub fn static_gen(&self) -> u64 {
        self.static_gen
    }

    /// Adds or updates one part's draws. Parts that keep changing place move
    /// to the per-frame list; colour-only changes update the static slot.
    pub fn set_item(&mut self, r: Ref, mut draws: Vec<PartDraw>) {
        self.items_generation = self.items_generation.wrapping_add(1);
        // Studio seeds material offsets from an allocation address. A DOM
        // referent supplies the equivalent stable per-instance identity here.
        let mut identity: Option<u64> = None;
        for d in &mut draws {
            // Union UVs are either regenerated in studs (-1) or authored (-3).
            // MeshPart projection (-2) and explicit textures have separate UVs.
            let union = d.custom_mesh.is_some() && matches!(d.uvt[3], -1.0 | -3.0);
            if d.mat_layer >= 0 && (d.custom_mesh.is_none() || union) && d.tex_mode == TexMode::None {
                // Studio returns no offset for a MaterialVariant.
                let variant = self.materials.cpu.get(d.mat_layer as usize)
                    .is_some_and(|m| renge_core::texture_pack::is_variant_pack(m.pack)
                        || renge_core::builtin_materials::of_pack(m.pack).is_some_and(|b| b.set == renge_core::builtin_materials::Set::Extra));
                let off = if variant {
                    [0.0; 2]
                } else {
                    let id = *identity.get_or_insert_with(|| {
                        u64::from_str_radix(&r.to_string()[16..], 16).unwrap_or(0)
                    });
                    crate::matpack::uv_offset(d.size, d.material_id, id)
                };
                d.uvt = material_transform(d.uvt, union, off);
            }
        }
        if let Some(layer) = self.vf.layer_of.get(&r).copied() {
            // A ViewportFrame's part: drawn by its frame's pass only, which
            // has no games' shaders.
            draws.iter_mut().for_each(|d| d.shader = 0);
            self.vf.touch(layer);
            self.vf.prepare(layer, r, &draws);
            self.items.insert(r, Item { draws, state: ItemState::Dynamic, moved: Instant::now(), cell: NO_CELL });
            return;
        }
        let Renderer {
            items,
            st,
            per_frame,
            dyn_occluders,
            highlighted_glass,
            dynamic_caster_dirty,
            motion,
            ..
        } = self;
        let hl_glass = highlighted_glass.contains(&r);
        let push_caster_spheres = |dst: &mut Vec<(Vec3, f32)>, list: &[PartDraw]| {
            for d in list {
                if d.cast_shadow && shows(d) && pass_of(d).is_some() {
                    dst.push((d.xf.pos, radius_of(d)));
                }
            }
        };
        let has_dyn_occ = draws.iter().any(|d| {
            shows(d)
                && pass_of(d) == Some(Pass::Opaque)
                && d.alpha >= 0.999
                && d.size.max_element() >= 5.0
                && d.size.min_element() >= 0.4
        });
        let static_ok = draws.iter().all(|d| !shows_for(d, hl_glass) || static_draw(d));
        let Some(item) = items.get_mut(&r) else {
            push_caster_spheres(dynamic_caster_dirty, &draws);
            let item = items.entry(r).or_insert(Item {
                draws,
                state: ItemState::Pending,
                moved: Instant::now(),
                cell: NO_CELL,
            });
            // (its cell settles from its first waiting part: a game that
            // spawns something every few frames would otherwise never settle)
            st.join(r, item);
            per_frame.insert(r);
            if has_dyn_occ {
                dyn_occluders.insert(r);
            }
            return;
        };
        let same_bounds = item.draws.len() == draws.len()
            && item.draws.iter().zip(&draws).all(|(a, b)| near_xf(&a.xf, &b.xf) && a.size == b.size);
        let same_place = same_bounds
            && item.draws.iter().zip(&draws).all(|(a, b)| {
                pass_of(a) == pass_of(b)
                    && draw_key(a) == draw_key(b)
                    && shows_for(a, hl_glass) == shows_for(b, hl_glass)
            });
        if !same_place {
            push_caster_spheres(dynamic_caster_dirty, &item.draws);
            push_caster_spheres(dynamic_caster_dirty, &draws);
        }
        motion.before(r, item.draws.iter().map(|d| (d.xf, d.size)));
        item.draws = draws;
        update_item_slots(r, item, st, per_frame, same_place, same_bounds, static_ok);
        if matches!(item.state, ItemState::Static(_)) || !has_dyn_occ {
            dyn_occluders.remove(&r);
        } else {
            dyn_occluders.insert(r);
        }
    }

    /// Apply the host transform to draws whose geometry and materials are
    /// already resolved.
    pub fn move_item(&mut self, r: Ref, old: Xform, new: Xform) -> bool {
        self.items_generation = self.items_generation.wrapping_add(1);
        let inv = old.rot.transpose();
        let transform = |xf: Xform| Xform {
            pos: new.pos + new.rot * (inv * (xf.pos - old.pos)),
            rot: new.rot * (inv * xf.rot),
        };
        if self.vf.layer_of.contains_key(&r) {
            let Some(draws) = self.item_draws(r) else {
                return false;
            };
            let draws = draws
                .iter()
                .map(|d| PartDraw { xf: transform(d.xf), ..*d })
                .collect();
            self.set_item(r, draws);
            return true;
        }

        let Some(item) = self.items.get_mut(&r) else {
            return false;
        };
        self.motion.before(r, item.draws.iter().map(|d| (d.xf, d.size)));
        let mut same_place = true;
        for draw in &mut item.draws {
            let xf = transform(draw.xf);
            let moved_draw = !near_xf(&draw.xf, &xf);
            if moved_draw && draw.cast_shadow && shows(draw) && pass_of(draw).is_some() {
                let rad = radius_of(draw);
                self.dynamic_caster_dirty.push((draw.xf.pos, rad));
                self.dynamic_caster_dirty.push((xf.pos, rad));
            }
            same_place &= !moved_draw;
            draw.xf = xf;
        }
        update_item_slots(r, item, &mut self.st, &mut self.per_frame, same_place, same_place, true);
        if !matches!(item.state, ItemState::Static(_))
            && item.draws.iter().any(|d| {
                shows(d)
                    && pass_of(d) == Some(Pass::Opaque)
                    && d.alpha >= 0.999
                    && d.size.max_element() >= 5.0
                    && d.size.min_element() >= 0.4
            })
        {
            self.dyn_occluders.insert(r);
        }
        true
    }

    /// Parts whose game's shader draws in another way since they were set
    /// (it was compiled, or its code changed).
    pub(super) fn retag(&mut self, device: &wgpu::Device) {
        if self.shader_rev == self.shaders.rev {
            return;
        }
        self.shader_rev = self.shaders.rev;
        if self.fine_meshes.is_empty() && self.shaders.any_moves() {
            self.fine_meshes = fine_meshes(device);
        }
        self.items_generation = self.items_generation.wrapping_add(1);
        for r in &self.per_frame {
            let Some(item) = self.items.get_mut(r) else { continue };
            for d in item.draws.iter_mut().filter(|d| d.shader != 0) {
                self.dynamic_caster_dirty.push((d.xf.pos, radius_of(d)));
                d.shader = self.shaders.fresh(d.shader);
            }
        }
    }

    /// Dynamic parts that stopped changing go back to Pending, so their
    /// cell's next build batches them again (a part moved once by a script,
    /// or whose mesh finished loading, is not per-frame for the session).
    pub(super) fn requeue_quiet(&mut self) {
        if self.last_quiet_scan.elapsed().as_secs_f32() < 1.0 {
            return;
        }
        self.last_quiet_scan = Instant::now();
        if env_items_diag() {
            let (mut dynamic, mut pending, mut recent, mut blend) = (0, 0, 0, 0);
            for r in &self.per_frame {
                let Some(item) = self.items.get(r) else { continue };
                match item.state {
                    ItemState::Dynamic => dynamic += 1,
                    ItemState::Pending => pending += 1,
                    _ => {}
                }
                if item.moved.elapsed().as_secs_f32() < renge_core::mech::DYNAMIC_SETTLE_S {
                    recent += 1;
                }
                if !item.draws.iter().all(|d| !shows(d) || pass_of(d).is_some()) {
                    blend += 1;
                }
            }
            eprintln!("ITEMS per_frame={} dynamic={dynamic} pending={pending} moved_recently={recent} not_static_ok={blend} draws={}", self.per_frame.len(),
                self.per_frame.iter().filter_map(|r| self.items.get(r)).map(|i| i.draws.len()).sum::<usize>());
        }
        for r in &self.per_frame {
            let Some(item) = self.items.get_mut(r) else { continue };
            let hl_glass = self.highlighted_glass.contains(r);
            if item.state == ItemState::Dynamic
                && item.moved.elapsed().as_secs_f32() >= renge_core::mech::DYNAMIC_SETTLE_S
                && item.draws.iter().all(|d| !shows_for(d, hl_glass) || static_draw(d))
            {
                item.state = ItemState::Pending;
                self.st.join(*r, item);
            }
        }
    }

    /// Updates the set of invisible (`Transparency >= 1`) Glass parts kept alive
    /// in the refractive Glass pass because an enabled `Highlight` targets them.
    pub fn set_highlighted_glass(&mut self, next: impl IntoIterator<Item = Ref>) {
        let next: RefSet = next.into_iter().collect();
        if next == self.highlighted_glass {
            return;
        }
        let changed: Vec<Ref> = self
            .highlighted_glass
            .symmetric_difference(&next)
            .copied()
            .collect();
        self.highlighted_glass = next;
        self.items_generation = self.items_generation.wrapping_add(1);
        for r in changed {
            let Some(item) = self.items.get_mut(&r) else { continue };
            let hl_glass = self.highlighted_glass.contains(&r);
            let static_ok = item.draws.iter().all(|d| !shows_for(d, hl_glass) || static_draw(d));
            update_item_slots(r, item, &mut self.st, &mut self.per_frame, false, true, static_ok);
        }
    }

    pub fn remove_item(&mut self, r: Ref) {
        self.items_generation = self.items_generation.wrapping_add(1);
        if self.vf.layer_of.contains_key(&r) {
            self.set_layer(r, None);
            return;
        }
        let Some(mut item) = self.items.remove(&r) else {
            return;
        };
        self.st.hide(&item);
        self.st.leave(r, &mut item);
        match item.state {
            ItemState::Static(_) => {}
            ItemState::Pending => {
                for d in &item.draws {
                    if d.cast_shadow && shows(d) && pass_of(d).is_some() {
                        self.dynamic_caster_dirty.push((d.xf.pos, radius_of(d)));
                    }
                }
            }
            ItemState::Dynamic => {
                for d in &item.draws {
                    if d.cast_shadow && shows(d) && pass_of(d).is_some() {
                        self.dynamic_caster_dirty.push((d.xf.pos, radius_of(d)));
                    }
                }
            }
        }
        self.per_frame.remove(&r);
        self.dyn_occluders.remove(&r);
        self.highlighted_glass.remove(&r);
    }

    /// Moves an existing world draw item (e.g. Terrain water) from `old` to `new`
    /// without rebuilding its GPU meshes.
    pub fn rekey_item(&mut self, old: Ref, new: Ref) -> bool {
        if old == new {
            return self.items.contains_key(&old);
        }
        let Some(item) = self.items.remove(&old) else {
            return false;
        };
        if self.items.contains_key(&new) {
            self.remove_item(new);
        }
        self.st.rename(old, new, &item);
        self.items.insert(new, item);
        if self.per_frame.remove(&old) {
            self.per_frame.insert(new);
        }
        if self.dyn_occluders.remove(&old) {
            self.dyn_occluders.insert(new);
        }
        if self.highlighted_glass.remove(&old) {
            self.highlighted_glass.insert(new);
        }
        self.items_generation = self.items_generation.wrapping_add(1);
        true
    }

    /// Bulk-remaps surviving world items from old document `Ref`s to new
    /// document `Ref`s (`surviving: old_ref -> new_ref`) in place, preserving
    /// all GPU static spatial cells, instance buffers, occluders, and shadow
    /// caches. World items not present in `surviving` are cleanly removed.
    pub fn rekey_items(&mut self, surviving: &rustc_hash::FxHashMap<Ref, Ref>) {
        self.items_generation = self.items_generation.wrapping_add(1);
        let layered = &self.vf.layer_of;
        let to_remove: Vec<Ref> = self
            .items
            .keys()
            .copied()
            .filter(|r| !layered.contains_key(r) && !surviving.contains_key(r))
            .collect();
        for r in to_remove {
            self.remove_item(r);
            for slot in crate::skin::forget_part(r) {
                self.free_skin_slot(slot);
            }
        }
        self.motion.forget();
        // Check if identity mapping (no keys need renaming).
        let any_renamed = surviving.iter().any(|(o, n)| o != n);
        if !any_renamed {
            return;
        }
        let old_items = std::mem::take(&mut self.items);
        self.items.reserve(old_items.len());
        for (r, item) in old_items {
            if self.vf.layer_of.contains_key(&r) {
                self.items.insert(r, item);
            } else if let Some(&nr) = surviving.get(&r) {
                self.items.insert(nr, item);
            }
        }
        let old_pf = std::mem::take(&mut self.per_frame);
        self.per_frame.reserve(old_pf.len());
        for r in old_pf {
            if let Some(&nr) = surviving.get(&r) {
                self.per_frame.insert(nr);
            }
        }
        let old_occ = std::mem::take(&mut self.dyn_occluders);
        self.dyn_occluders.reserve(old_occ.len());
        for r in old_occ {
            if let Some(&nr) = surviving.get(&r) {
                self.dyn_occluders.insert(nr);
            }
        }
        let old_hl = std::mem::take(&mut self.highlighted_glass);
        self.highlighted_glass.reserve(old_hl.len());
        for r in old_hl {
            if let Some(&nr) = surviving.get(&r) {
                self.highlighted_glass.insert(nr);
            }
        }
        self.st.rekey_members(surviving);
    }

    pub fn clear_items(&mut self) {
        self.items_generation = self.items_generation.wrapping_add(1);
        self.motion.forget();
        let layered = &self.vf.layer_of;
        let mut removed = Vec::new();
        self.items.retain(|r, _| {
            let keep = layered.contains_key(r);
            if !keep {
                removed.push(*r);
            }
            keep
        });
        for r in removed {
            for slot in crate::skin::forget_part(r) {
                self.free_skin_slot(slot);
            }
        }
        self.per_frame.clear();
        self.dyn_occluders.clear();
        self.highlighted_glass.clear();
        self.st = StaticLayout::default();
        self.static_gen += 1;
        self.caster_gen += 1;
    }

    /// See `items_generation`.
    pub fn items_generation(&self) -> u64 {
        self.items_generation
    }

    pub fn item_draws(&self, r: Ref) -> Option<&[PartDraw]> {
        self.items.get(&r).map(|i| i.draws.as_slice())
    }

    /// Uploads static slots changed in place (merged into contiguous runs).
    pub(super) fn flush_static_writes(&mut self, queue: &wgpu::Queue) {
        if self.st.writes.is_empty() {
            return;
        }
        self.static_gen += 1;
        if std::mem::take(&mut self.st.caster_writes) {
            self.caster_gen += 1;
            self.caster_flushes += 1;
        }
        let mut w = std::mem::take(&mut self.st.writes);
        w.sort_unstable();
        w.dedup();
        let size = std::mem::size_of::<InstanceRaw>() as u64;
        let mut i = 0;
        while i < w.len() {
            let start = w[i];
            let mut end = start + 1;
            i += 1;
            while i < w.len() && w[i] == end {
                end += 1;
                i += 1;
            }
            if (end as usize) <= self.st.raw.len() {
                queue.write_buffer(
                    &self.static_buf,
                    start as u64 * size,
                    bytemuck::cast_slice(&self.st.raw[start as usize..end as usize]),
                );
            }
        }
    }
}
