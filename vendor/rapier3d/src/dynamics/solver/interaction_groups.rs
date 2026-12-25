use crate::alloc_prelude::*;
use crate::dynamics::JointGraphEdge;
use crate::dynamics::solver::manifold_store::ManifoldStore;
use crate::dynamics::solver::solver_contact_graph::ContactRef;


use crate::dynamics::RigidBodyHandle;

pub(crate) struct ParallelInteractionGroups {
    bodies_color: Vec<u128>,         // Workspace.
    interaction_indices: Vec<usize>, // Workspace.
    interaction_colors: Vec<usize>,  // Workspace.
    sorted_interactions: Vec<usize>,
    groups: Vec<usize>,
    group_colors: Vec<u8>,
}

impl ParallelInteractionGroups {
    pub fn new() -> Self {
        Self {
            bodies_color: Vec::new(),
            interaction_indices: Vec::new(),
            interaction_colors: Vec::new(),
            sorted_interactions: Vec::new(),
            groups: Vec::new(),
            group_colors: Vec::new(),
        }
    }

    pub fn group(&self, i: usize) -> &[usize] {
        let range = self.groups[i]..self.groups[i + 1];
        &self.sorted_interactions[range]
    }

    /// The color id assigned to the `i`-th group.
    pub fn group_color(&self, i: usize) -> u8 {
        self.group_colors[i]
    }

    pub fn num_groups(&self) -> usize {
        self.groups.len().saturating_sub(1)
    }

    /// Greedy per-color grouping over the joints' stamped solver-body ids (`solver_body_ids`:
    /// `active_set_id` per side, or `u32::MAX` for a world-attached side — fixed, sleeping, or
    /// no body). Never dereferences the rigid-body set. NOTE: multibody-linked interactions
    /// must not be passed here (categorization routes them to the serial generic path): the
    /// coloring would need to remap a multibody's links to one representative body to keep
    /// same-color interactions truly independent.
    /// (renge) The colors follow from the order of `interaction_indices` alone. Upstream let a
    /// joint keep the color it had, which tells the history of the world.
    pub fn group_interactions(
        &mut self,
        num_island_bodies: usize,
        interactions: &mut [JointGraphEdge],
        interaction_indices: &[usize],
        // Per-body masks (indexed by rigid-body arena index) of colors already used by another
        // constraint kind (e.g. the contacts' persistent solver colors): colors assigned here
        // avoid them, so same-id groups of both colorings never share a body. Empty = disabled.
        external_color_masks: &[u128],
    ) {
        self.bodies_color.clear();
        self.interaction_indices.clear();
        self.groups.clear();
        self.sorted_interactions.clear();
        self.interaction_colors.clear();
        self.group_colors.clear();

        let external_mask = |handle: RigidBodyHandle| {
            external_color_masks
                .get(handle.into_raw_parts().0 as usize)
                .copied()
                .unwrap_or(0)
        };

        // Color 128 is the "couldn't color" overflow bucket (used when a body's
        // 128-bit color mask is exhausted); consumers must solve it serially.
        let mut color_len = [0; 129];
        self.bodies_color.resize(num_island_bodies, 0u128);
        self.interaction_indices
            .extend_from_slice(interaction_indices);
        self.interaction_colors.resize(interaction_indices.len(), 0);
        let bcolors = &mut self.bodies_color;

        for (interaction_id, color) in self
            .interaction_indices
            .iter()
            .zip(self.interaction_colors.iter_mut())
        {
            // Solver-body ids stamped by the selection pass; `u32::MAX` is a
            // world-attached side (fixed, sleeping, or no body): it doesn't
            // conflict with anything.
            let joint = &interactions[*interaction_id].weight;
            let [id1, id2] = joint.solver_body_ids;
            let is_fixed1 = id1 == u32::MAX;
            let is_fixed2 = id2 == u32::MAX;
            // Colors used by the external coloring on the pair's bodies (indexed
            // by rigid-body arena index — no arena read); the color chosen below
            // must avoid them.
            let ext_mask = external_mask(joint.body1) | external_mask(joint.body2);

            // Grow the masks to cover appended (frontier) solver-body slots.
            let max_id = if is_fixed1 { 0 } else { id1 as usize }.max(if is_fixed2 {
                0
            } else {
                id2 as usize
            });
            if max_id >= bcolors.len() {
                bcolors.resize(max_id + 1, 0u128);
            }

            match (is_fixed1, is_fixed2) {
                (false, false) => {
                    // Reserve the top colors for dynamic-vs-fixed contacts so those are solved
                    // last (see `SOLVER_DYNAMIC_COLOR_COUNT`); dyn-vs-dyn overflows instead of
                    // encroaching on that band.
                    let color_mask = bcolors[id1 as usize] | bcolors[id2 as usize] | ext_mask;
                    let dynamic_free =
                        !color_mask & ((1u128 << crate::geometry::SOLVER_DYNAMIC_COLOR_COUNT) - 1);
                    *color = dynamic_free.trailing_zeros() as usize;
                    color_len[*color] += 1;
                    if *color < 128 {
                        bcolors[id1 as usize] |= 1 << *color;
                        bcolors[id2 as usize] |= 1 << *color;
                    }
                }
                (true, false) | (false, true) => {
                    let id = if is_fixed1 { id2 } else { id1 } as usize;
                    let color_mask = bcolors[id] | ext_mask;
                    let free = !color_mask;
                    *color = if free == 0 {
                        128
                    } else {
                        127 - free.leading_zeros() as usize
                    };
                    color_len[*color] += 1;
                    if *color < 128 {
                        bcolors[id] |= 1 << *color;
                    }
                }
                (true, true) => unreachable!(),
            }
        }

        // Persist the assignment: the next rebuild starts from these colors, so a cold
        // assembly reproduces the layout a warm one is holding.
        for (interaction_id, color) in self
            .interaction_indices
            .iter()
            .zip(self.interaction_colors.iter())
        {
            interactions[*interaction_id].weight.solver_color = *color as u8;
        }

        let mut sort_offsets = [0; 129];
        let mut last_offset = 0;

        for i in 0..129 {
            if color_len[i] != 0 {
                self.groups.push(last_offset);
                self.group_colors.push(i as u8);
                sort_offsets[i] = last_offset;
                last_offset += color_len[i];
            }
        }

        self.sorted_interactions
            .resize(interaction_indices.len(), 0);

        for (interaction_id, color) in interaction_indices
            .iter()
            .zip(self.interaction_colors.iter())
        {
            self.sorted_interactions[sort_offsets[*color]] = *interaction_id;
            sort_offsets[*color] += 1;
        }

        self.groups.push(self.sorted_interactions.len());
    }
}

/// (renge) Splits the overflow manifolds, which may share bodies, into levels: a manifold goes
/// one level after the last one before it that shares a body with it. A level's manifolds are
/// body-disjoint, so it is solved [`SIMD_WIDTH`](crate::math::SIMD_WIDTH) at a time, and two that
/// share a body keep their order whatever else is on the list. (Upstream filled the first
/// bucket with room, where a manifold somewhere else could swap them.)
#[derive(Default)]
pub(crate) struct InteractionGroups {
    body_levels: Vec<u32>,
    levels: Vec<(u32, ContactRef)>,
    /// The manifolds, level by level.
    pub refs: Vec<ContactRef>,
    /// Where each level is in `refs`.
    pub level_ranges: Vec<core::ops::Range<usize>>,
}

impl InteractionGroups {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn group_manifold_refs(&mut self, store: &ManifoldStore, refs: &[ContactRef]) {
        self.body_levels.clear();
        self.levels.clear();
        self.refs.clear();
        self.level_ranges.clear();
        for r in refs {
            let data = &store.get(*r).data;
            let ids = data.solver_body_ids;
            // (Fixed bodies have no id and transmit no forces.)
            if ids == [u32::MAX; 2] || data.num_active_contacts() == 0 {
                continue;
            }
            let bodies = || ids.into_iter().filter(|id| *id != u32::MAX).map(|id| id as usize);
            let level = bodies().filter_map(|id| self.body_levels.get(id)).copied().max().unwrap_or(0);
            for id in bodies() {
                if id >= self.body_levels.len() {
                    self.body_levels.resize(id + 1, 0);
                }
                self.body_levels[id] = level + 1;
            }
            self.levels.push((level, *r));
        }
        self.levels.sort_by_key(|(level, _)| *level);
        for run in self.levels.chunk_by(|a, b| a.0 == b.0) {
            let start = self.refs.len();
            self.refs.extend(run.iter().map(|(_, r)| *r));
            self.level_ranges.push(start..self.refs.len());
        }
    }
}
