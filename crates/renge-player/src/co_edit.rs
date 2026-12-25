//! Editing a place together over Steam ("Edit Together").
//!
//! One editor hosts and the others join its lobby. Everyone holds the whole
//! document under the same refs, and each side turns its change journal into
//! messages.
//!
//! The host's order is the order: it applies edits as they arrive and passes
//! them on, so the last writer of a property wins. A guest sees its own edits
//! at once and numbers them. Until the host acknowledges one, what others did
//! to the same thing is older than it in the host's order, so the guest skips
//! it. A conflict that leaves a guest's tree different (a move the host had to
//! refuse) ends in the host sending the tree again.
use crate::asset_share::{Inbox, Outbox, Piece};
use crate::frame_codec::{decode_within, encode};
use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::{ustr, InstanceBuilder, Ustr, WeakDom};
use renge_core::doc::{Document, Mark, Marks, Reader, UNSAVED_SERVICES};
use renge_core::mech::{
    CO_EDIT_LOOK_MS, CO_EDIT_MAX_FRAME_BYTES, CO_EDIT_MESSAGE_BYTES, CO_EDIT_MESSAGE_CHANGES, CO_EDIT_RECEIVE_MS,
    CO_EDIT_SELECTION_MAX, CO_EDIT_SEND_MS, CO_EDIT_SNAPSHOT_AHEAD,
};
use renge_core::terrain::Voxels;
use renge_core::terrain_store;
use renge_steam::{Link, Listener, Mode, Status};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

type Chunk = [i32; 3];

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Change {
    Create { id: Ref, parent: Ref, class: String, name: String, props: Vec<(String, Variant)> },
    /// Everything an instance has; a property not listed is gone.
    Refresh { id: Ref, name: String, props: Vec<(String, Variant)> },
    Set { id: Ref, key: String, value: Option<Variant> },
    Parent { id: Ref, parent: Ref },
    /// Each of these with what is under it.
    Remove { ids: Vec<Ref> },
    /// These terrain chunks; one `bytes` doesn't have is empty.
    Terrain {
        id: Ref,
        keys: Vec<Chunk>,
        #[serde(serialize_with = "blob")]
        bytes: Vec<u8>,
    },
}

fn blob<S: serde::Serializer>(v: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bytes(v)
}

#[derive(Debug, Serialize, Deserialize)]
enum Msg {
    // Host to guest.
    /// The document follows as `Tree`s up to `TreeEnd`. `title` is None when
    /// the guest already has one, to be brought in line.
    TreeStart { title: Option<String> },
    Tree(Vec<Change>),
    TreeEnd,
    Edits(Vec<Change>),
    /// The guest's edits up to `seq` are in. `refused`: a move couldn't be
    /// made. `gone`: what else went with something the guest removed.
    Ack { seq: u64, refused: bool, gone: Vec<Ref> },
    Joined { who: u32, name: String },
    Left { who: u32 },
    // Guest to host.
    Push { seq: u64, edits: Vec<Change> },
    /// Send the document again.
    Again,
    // Both ways; the host fills in `who`.
    /// Imported files the next message uses, and a piece of one.
    Files(Vec<String>),
    File(Piece),
    Look { who: u32, view: [f32; 5] },
    Select { who: u32, items: Vec<Ref> },
    /// They run a team test, as this Steam user; None once it is over.
    Test { who: u32, host: Option<u64> },
}

/// Someone else in the session.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: u32,
    pub name: String,
    /// Camera position, yaw and pitch.
    pub view: Option<[f32; 5]>,
    pub selection: Vec<Ref>,
    /// The Steam ID to join the team test they run.
    pub testing: Option<u64>,
}

impl Person {
    fn new(id: u32, name: String) -> Self {
        Self { id, name, view: None, selection: Vec::new(), testing: None }
    }

    /// Their color, the same on every screen.
    pub fn color(&self) -> [f32; 3] {
        const COLORS: [[f32; 3]; 8] = [
            [0.95, 0.45, 0.25],
            [0.25, 0.70, 0.95],
            [0.45, 0.85, 0.35],
            [0.90, 0.40, 0.80],
            [0.98, 0.80, 0.25],
            [0.55, 0.50, 0.95],
            [0.25, 0.85, 0.70],
            [0.95, 0.35, 0.45],
        ];
        COLORS[self.id as usize % COLORS.len()]
    }
}

/// What a [`CoEdit::poll`] has to tell the editor.
pub enum Event {
    /// The lobby is open under this ID.
    Open(u64),
    /// The host's document. The editor shows it and passes it to `poll` from
    /// then on.
    Loaded(Box<Document>),
    Joined(String),
    Left(String),
    /// They started a team test, which can be joined.
    Testing(String),
    /// The session is over; the document stays as it is.
    Ended(String),
}

/// Whether the others have `r`: in the DataModel, outside this editor's own
/// services and its camera.
fn shared(d: &Document, r: Ref) -> bool {
    let root = d.dom.root_ref();
    if r == root {
        return true;
    }
    let mut cur = r;
    while let Some(i) = d.dom.get_by_ref(cur) {
        let parent = i.parent();
        if parent == root {
            return !UNSAVED_SERVICES.contains(&i.class.as_str());
        }
        if i.class == "Camera" && d.dom.get_by_ref(parent).is_some_and(|p| p.class == "Workspace") {
            return false;
        }
        cur = parent;
    }
    false
}

/// Properties each editor keeps to itself.
fn own_prop(class: &str, key: &str) -> bool {
    (class == "Workspace" && key == "CurrentCamera")
        || (key == "Transform" && matches!(class, "Motor6D" | "AnimationConstraint" | "Bone"))
}

/// The voxels a SmoothGrid value holds, a shared grid's stand-in included.
fn voxels(value: &Variant) -> Option<Voxels> {
    let Variant::BinaryString(raw) = value else { return None };
    match terrain_store::resolve(raw.as_ref()) {
        Some(shared) => Some(shared.ok()?.snapshot().0),
        None => Voxels::decode(raw.as_ref()).ok(),
    }
}

/// A property as it is sent. A terrain stand-in means nothing elsewhere.
fn wire_value(key: &str, value: &Variant) -> Variant {
    if key == "SmoothGrid" {
        if let Variant::BinaryString(raw) = value {
            if terrain_store::stand_in_of(raw.as_ref()).is_some() {
                let grid = voxels(value).unwrap_or_else(Voxels::empty);
                return Variant::BinaryString(grid.encode().into());
            }
        }
    }
    value.clone()
}

fn wire_props(i: &rbx_dom_weak::Instance) -> Vec<(String, Variant)> {
    i.properties
        .iter()
        .filter(|(k, _)| !own_prop(i.class.as_str(), k.as_str()))
        .map(|(k, v)| (k.to_string(), wire_value(k.as_str(), v)))
        .collect()
}

fn value_bytes(v: &Variant) -> usize {
    match v {
        Variant::String(s) => s.len(),
        Variant::BinaryString(b) => AsRef::<[u8]>::as_ref(b).len(),
        Variant::SharedString(s) => s.data().len(),
        Variant::NetAssetRef(n) => n.data().len(),
        Variant::Attributes(a) => a.iter().map(|(k, v)| k.len() + value_bytes(v)).sum(),
        _ => 32,
    }
}

fn change_bytes(c: &Change) -> usize {
    let props = |p: &[(String, Variant)]| p.iter().map(|(k, v)| k.len() + 8 + value_bytes(v)).sum::<usize>();
    48 + match c {
        Change::Create { class, name, props: p, .. } => class.len() + name.len() + props(p),
        Change::Refresh { name, props: p, .. } => name.len() + props(p),
        Change::Set { key, value, .. } => key.len() + value.as_ref().map_or(0, value_bytes),
        Change::Parent { .. } => 0,
        Change::Remove { ids } => ids.len() * 18,
        Change::Terrain { keys, bytes, .. } => keys.len() * 12 + bytes.len(),
    }
}

/// `changes` as messages of a reasonable size, in order.
fn split(changes: impl IntoIterator<Item = Change>, mut each: impl FnMut(Vec<Change>) -> bool) {
    let (mut part, mut bytes) = (Vec::new(), 0);
    for c in changes {
        let n = change_bytes(&c);
        if !part.is_empty() && (bytes + n > CO_EDIT_MESSAGE_BYTES || part.len() >= CO_EDIT_MESSAGE_CHANGES) {
            bytes = 0;
            if !each(std::mem::take(&mut part)) {
                return;
            }
        }
        bytes += n;
        part.push(c);
    }
    if !part.is_empty() {
        each(part);
    }
}

/// What this side has told the others and heard from them.
#[derive(Default)]
struct Tree {
    parents: HashMap<Ref, Ref>,
    children: HashMap<Ref, HashSet<Ref>>,
    /// Each Terrain as everyone has it.
    terrain: HashMap<Ref, Voxels>,
    /// What went from here with edits of this guest's still on their way. If
    /// it comes back before they arrive, the host has them and this doesn't.
    dropped: HashSet<Ref>,
}

impl Tree {
    fn of(d: &Document) -> Self {
        let mut t = Self::default();
        t.walk(d, d.dom.root_ref(), &mut |t, r, parent| {
            t.link(r, parent);
            t.note_terrain(d, r);
        });
        t
    }

    /// Visits what the others have at and under `r`, parents first.
    fn walk(&mut self, d: &Document, r: Ref, visit: &mut dyn FnMut(&mut Self, Ref, Ref)) {
        let mut queue = VecDeque::from([r]);
        while let Some(r) = queue.pop_front() {
            let Some(i) = d.dom.get_by_ref(r) else { continue };
            let class = i.class.as_str();
            let own = if i.parent() == d.dom.root_ref() {
                UNSAVED_SERVICES.contains(&class)
            } else {
                class == "Camera" && d.dom.get_by_ref(i.parent()).is_some_and(|p| p.class == "Workspace")
            };
            if own {
                continue;
            }
            visit(self, r, i.parent());
            queue.extend(i.children());
        }
    }

    fn link(&mut self, r: Ref, parent: Ref) {
        if let Some(old) = self.parents.insert(r, parent) {
            if let Some(c) = self.children.get_mut(&old) {
                c.remove(&r);
            }
        }
        self.children.entry(parent).or_default().insert(r);
    }

    /// Forgets `r` and what is under it; those are returned, `r` first.
    fn unlink(&mut self, r: Ref) -> Vec<Ref> {
        let Some(parent) = self.parents.get(&r) else { return Vec::new() };
        if let Some(c) = self.children.get_mut(parent) {
            c.remove(&r);
        }
        let mut out = vec![r];
        let mut at = 0;
        while at < out.len() {
            let r = out[at];
            at += 1;
            self.parents.remove(&r);
            self.terrain.remove(&r);
            out.extend(self.children.remove(&r).unwrap_or_default());
        }
        out
    }

    fn note_terrain(&mut self, d: &Document, r: Ref) {
        let grid = d
            .dom
            .get_by_ref(r)
            .filter(|i| i.class == "Terrain")
            .and_then(|i| i.properties.get(&ustr("SmoothGrid")))
            .and_then(voxels);
        match grid {
            Some(g) => drop(self.terrain.insert(r, g)),
            None => drop(self.terrain.remove(&r)),
        }
    }

    /// What changed here since the last call.
    fn collect(&mut self, d: &mut Document) -> Vec<Change> {
        let marks = match d.marks_for(Reader::TeamCreate) {
            Marks::Some(m) if m.is_empty() => return Vec::new(),
            Marks::Some(m) => Some(m),
            Marks::All => None,
        };
        let d = &*d;
        let root = d.dom.root_ref();
        // Instances to compare with what the others have, and those gone.
        let mut check: HashSet<Ref> = HashSet::new();
        let mut gone = Vec::new();
        if let Some(marks) = &marks {
            for m in marks {
                let Mark::Tree(r) = *m else { continue };
                if r == root || check.contains(&r) {
                    continue;
                }
                if !shared(d, r) {
                    gone.push(r);
                    continue;
                }
                // The topmost ancestor they don't have goes first.
                let mut top = r;
                while let Some(p) = d.dom.get_by_ref(top).map(|i| i.parent()) {
                    if p == root || self.parents.contains_key(&p) {
                        break;
                    }
                    top = p;
                }
                self.walk(d, top, &mut |_, r, _| {
                check.insert(r);
            });
            }
        } else {
            self.walk(d, root, &mut |_, r, _| {
                check.insert(r);
            });
            gone.extend(self.parents.keys().filter(|r| !check.contains(r)));
            check.remove(&root);
        }
        // Shallow ones first: a parent is where it belongs before anything
        // moves into it, so no move passes through a loop.
        let mut moved: Vec<(usize, Ref)> = check
            .iter()
            .filter(|&&r| d.dom.get_by_ref(r).is_some_and(|i| self.parents.get(&r) != Some(&i.parent())))
            .map(|&r| {
                let mut depth = 0;
                let mut cur = r;
                while let Some(i) = d.dom.get_by_ref(cur) {
                    depth += 1;
                    cur = i.parent();
                }
                (depth, r)
            })
            .collect();
        moved.sort_by_key(|&(depth, _)| depth);
        let mut out = Vec::new();
        let mut made = HashSet::new();
        for (_, r) in moved {
            let Some(i) = d.dom.get_by_ref(r) else { continue };
            if self.parents.contains_key(&r) {
                out.push(Change::Parent { id: r, parent: i.parent() });
            } else {
                made.insert(r);
                self.note_terrain(d, r);
                out.push(Change::Create {
                    id: r,
                    parent: i.parent(),
                    class: i.class.to_string(),
                    name: i.name.clone(),
                    props: wire_props(i),
                });
            }
            self.link(r, i.parent());
        }
        for r in gone {
            let ids = self.unlink(r);
            if !ids.is_empty() {
                out.push(Change::Remove { ids });
            }
        }
        match marks {
            Some(marks) => {
                let mut seen = HashSet::new();
                for m in marks {
                    let Mark::Prop(r, key) = m else { continue };
                    if (r == root || self.parents.contains_key(&r)) && !made.contains(&r) && seen.insert((r, key)) {
                        out.extend(self.property(d, r, key));
                    }
                }
            }
            None => {
                for r in std::iter::once(root).chain(check) {
                    let Some(i) = d.dom.get_by_ref(r).filter(|_| !made.contains(&r)) else { continue };
                    if i.class == "Terrain" {
                        out.extend(self.property(d, r, ustr("SmoothGrid")));
                    }
                    let mut props = wire_props(i);
                    props.retain(|(k, _)| k != "SmoothGrid");
                    out.push(Change::Refresh { id: r, name: i.name.clone(), props });
                }
            }
        }
        out
    }

    fn property(&mut self, d: &Document, id: Ref, key: Ustr) -> Option<Change> {
        let i = d.dom.get_by_ref(id)?;
        if own_prop(i.class.as_str(), key.as_str()) {
            return None;
        }
        if key == "Name" {
            return Some(Change::Set { id, key: key.to_string(), value: Some(Variant::String(i.name.clone())) });
        }
        let value = i.properties.get(&key);
        if key == "SmoothGrid" {
            let base = self.terrain.remove(&id);
            if let Some(grid) = value.and_then(voxels) {
                let patch = base.map(|base| {
                    let mut keys: Vec<Chunk> = base.chunk_keys().chain(grid.chunk_keys()).collect();
                    keys.sort_unstable();
                    keys.dedup();
                    keys.retain(|&k| !grid.chunk_same_raw(&base, k));
                    keys
                });
                let change = match patch {
                    Some(keys) if keys.is_empty() => None,
                    Some(keys) => {
                        let bytes = grid.encode_where(|k| keys.binary_search(&k).is_ok());
                        Some(Change::Terrain { id, keys, bytes })
                    }
                    None => value.map(|v| Change::Set { id, key: key.to_string(), value: Some(wire_value(key.as_str(), v)) }),
                };
                self.terrain.insert(id, grid);
                return change;
            }
        }
        Some(Change::Set { id, key: key.to_string(), value: value.map(|v| wire_value(key.as_str(), v)) })
    }
}

/// A guest's edits the host hasn't acknowledged: the number of the last one
/// for each thing.
#[derive(Default)]
struct Pending {
    props: HashMap<(Ref, Ustr), u64>,
    /// Every property.
    whole: HashMap<Ref, u64>,
    parents: HashMap<Ref, u64>,
    made: HashMap<Ref, u64>,
    removed: HashMap<Ref, u64>,
    chunks: HashMap<(Ref, Chunk), u64>,
}

impl Pending {
    fn add(&mut self, seq: u64, changes: &[Change]) {
        for c in changes {
            match c {
                Change::Create { id, .. } => {
                    self.made.insert(*id, seq);
                    self.removed.remove(id);
                }
                Change::Refresh { id, .. } => drop(self.whole.insert(*id, seq)),
                Change::Set { id, key, .. } => drop(self.props.insert((*id, ustr(key)), seq)),
                Change::Parent { id, .. } => drop(self.parents.insert(*id, seq)),
                Change::Remove { ids } => {
                    for id in ids {
                        self.removed.insert(*id, seq);
                        self.made.remove(id);
                    }
                }
                Change::Terrain { id, keys, .. } => self.chunks.extend(keys.iter().map(|k| ((*id, *k), seq))),
            }
        }
    }

    fn done(&mut self, seq: u64) {
        fn keep<K: Eq + Hash>(m: &mut HashMap<K, u64>, seq: u64) {
            m.retain(|_, s| *s > seq);
        }
        keep(&mut self.props, seq);
        keep(&mut self.whole, seq);
        keep(&mut self.parents, seq);
        keep(&mut self.made, seq);
        keep(&mut self.removed, seq);
        keep(&mut self.chunks, seq);
    }

    fn touches(&self, id: Ref) -> bool {
        self.whole.contains_key(&id)
            || self.made.contains_key(&id)
            || self.parents.contains_key(&id)
            || self.props.keys().any(|(r, _)| *r == id)
            || self.chunks.keys().any(|(r, _)| *r == id)
    }

    fn prop(&self, id: Ref, key: Ustr) -> bool {
        self.whole.contains_key(&id) || self.made.contains_key(&id) || self.props.contains_key(&(id, key))
    }
}

/// How applying others' changes went.
#[derive(Default)]
struct Applied {
    /// The changes as they were made, for the other guests.
    made: Vec<Change>,
    /// A move wasn't possible here.
    refused: bool,
    /// Removed beyond what the changes named.
    also_gone: Vec<Ref>,
}

fn write(d: &mut Document, id: Ref, key: Ustr, value: Option<Variant>) {
    let Some(i) = d.dom.get_by_ref_mut(id) else { return };
    if key == "Name" {
        let Some(Variant::String(name)) = value else { return };
        if i.name == name {
            return;
        }
        i.name = name;
    } else {
        if i.properties.get(&key) == value.as_ref() {
            return;
        }
        match value {
            Some(v) => drop(i.properties.insert(key, v)),
            None => drop(i.properties.remove(&key)),
        }
    }
    d.mark_prop(id, key);
}

/// A value nobody could have meant: a stand-in for a grid of the sender's.
fn bad_value(key: &str, value: Option<&Variant>) -> bool {
    key == "SmoothGrid"
        && matches!(value, Some(Variant::BinaryString(b)) if terrain_store::stand_in_of(b.as_ref()).is_some())
}

impl Tree {
    /// Makes others' changes in the document. `pending`: this guest's own
    /// edits on their way to the host, which come after these.
    fn apply(&mut self, d: &mut Document, changes: Vec<Change>, pending: Option<&Pending>) -> Applied {
        let mut out = Applied::default();
        let root = d.dom.root_ref();
        for c in changes {
            match c {
                Change::Create { id, parent, class, name, mut props } => {
                    if pending.is_some_and(|p| p.removed.contains_key(&id)) || id.is_none() {
                        continue;
                    }
                    props.retain(|(k, v)| !own_prop(&class, k) && !bad_value(k, Some(v)));
                    if id == root || (d.exists(id) && self.parents.contains_key(&id)) {
                        // (the document again: what is here is brought in line)
                        self.refresh(d, id, name.clone(), props.clone(), pending);
                        if id != root && !pending.is_some_and(|p| p.parents.contains_key(&id) || p.made.contains_key(&id)) {
                            out.refused |= !self.move_to(d, id, parent);
                        }
                    } else {
                        if !d.exists(parent) || !shared(d, parent) {
                            // (the host tells who made it, who may have moved
                            // it out of there since)
                            if pending.is_none() {
                                out.also_gone.push(id);
                            }
                            continue;
                        }
                        let service = parent == root;
                        if service && (UNSAVED_SERVICES.contains(&class.as_str()) || d.find_child(root, &class).is_some()) {
                            continue;
                        }
                        // Undo holds what was removed under its old ref; the
                        // new one takes its place.
                        if d.unlimbo(id) || d.exists(id) {
                            d.dom.destroy(id);
                        }
                        let new = InstanceBuilder::new(class.as_str())
                            .with_referent(id)
                            .with_name(name.clone())
                            .with_properties(props.clone());
                        d.dom.insert(parent, new);
                        out.refused |= self.dropped.contains(&id);
                        d.mark_tree(id);
                        self.link(id, parent);
                        self.note_terrain(d, id);
                    }
                    out.made.push(Change::Create { id, parent, class, name, props });
                }
                Change::Refresh { id, name, mut props } => {
                    let Some(class) = self.class_here(d, id) else { continue };
                    props.retain(|(k, v)| !own_prop(&class, k) && !bad_value(k, Some(v)));
                    self.refresh(d, id, name.clone(), props.clone(), pending);
                    out.made.push(Change::Refresh { id, name, props });
                }
                Change::Set { id, key, value } => {
                    let Some(class) = self.class_here(d, id) else { continue };
                    let prop = ustr(&key);
                    if own_prop(&class, &key)
                        || bad_value(&key, value.as_ref())
                        || pending.is_some_and(|p| p.prop(id, prop))
                    {
                        continue;
                    }
                    write(d, id, prop, value.clone());
                    if key == "SmoothGrid" {
                        self.note_terrain(d, id);
                    }
                    out.made.push(Change::Set { id, key, value });
                }
                Change::Parent { id, parent } => {
                    if !self.parents.contains_key(&id) || !d.exists(id) {
                        // (left out here with what it was in, and now moved
                        // out of there)
                        match pending {
                            Some(p) => out.refused |= !p.removed.contains_key(&id),
                            None => out.also_gone.push(id),
                        }
                        continue;
                    }
                    // (first of all: where this guest moved it since is where it stays,
                    // also when it deleted the place the other move names)
                    if pending.is_some_and(|p| p.parents.contains_key(&id) || p.made.contains_key(&id)) {
                        continue;
                    }
                    if !d.exists(parent) || !shared(d, parent) {
                        if let Some(p) = pending {
                            // This guest removed where it went, and the host
                            // will too, with this in it.
                            let all = self.remove(d, id);
                            if all.iter().any(|r| p.touches(*r)) {
                                self.dropped.extend(all);
                            }
                        } else {
                            out.refused = true;
                        }
                        continue;
                    }
                    if self.move_to(d, id, parent) {
                        out.made.push(Change::Parent { id, parent });
                    } else {
                        out.refused = true;
                    }
                }
                Change::Remove { ids } => {
                    let named: HashSet<Ref> = ids.iter().copied().collect();
                    let mut all = Vec::new();
                    for id in ids {
                        if !pending.is_some_and(|p| p.made.contains_key(&id)) {
                            all.extend(self.remove(d, id));
                        }
                    }
                    if pending.is_some_and(|p| all.iter().any(|r| p.touches(*r))) {
                        self.dropped.extend(&all);
                    }
                    out.also_gone.extend(all.iter().filter(|r| !named.contains(r)));
                    if !all.is_empty() {
                        out.made.push(Change::Remove { ids: all });
                    }
                }
                Change::Terrain { id, keys, bytes } => {
                    if self.class_here(d, id).as_deref() != Some("Terrain") {
                        continue;
                    }
                    let Ok(patch) = Voxels::decode(&bytes) else { continue };
                    let grid = self.terrain.entry(id).or_insert_with(Voxels::empty);
                    let mut changed = false;
                    for &k in &keys {
                        if !pending.is_some_and(|p| p.chunks.contains_key(&(id, k)) || p.prop(id, ustr("SmoothGrid"))) {
                            grid.copy_chunk_from(&patch, k);
                            changed = true;
                        }
                    }
                    if changed {
                        let blob = grid.encode();
                        write(d, id, ustr("SmoothGrid"), Some(Variant::BinaryString(blob.into())));
                    }
                    out.made.push(Change::Terrain { id, keys, bytes });
                }
            }
        }
        if out.made.iter().any(|c| matches!(c, Change::Remove { .. })) || pending.is_some() {
            let dom = &d.dom;
            d.selection.retain(|&r| dom.get_by_ref(r).is_some());
        }
        out
    }

    /// The class of an instance the others have too.
    fn class_here(&self, d: &Document, id: Ref) -> Option<String> {
        let known = id == d.dom.root_ref() || self.parents.contains_key(&id);
        d.dom.get_by_ref(id).filter(|_| known).map(|i| i.class.to_string())
    }

    fn refresh(&mut self, d: &mut Document, id: Ref, name: String, props: Vec<(String, Variant)>, pending: Option<&Pending>) {
        let Some(i) = d.dom.get_by_ref(id) else { return };
        let class = i.class;
        let listed: HashSet<Ustr> = props.iter().map(|(k, _)| ustr(k)).collect();
        // (terrain is only ever listed with a whole document)
        let dropped: Vec<Ustr> = i
            .properties
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| !listed.contains(k) && *k != "SmoothGrid" && !own_prop(class.as_str(), k.as_str()))
            .collect();
        let sets = props
            .into_iter()
            .map(|(k, v)| (ustr(&k), Some(v)))
            .chain(dropped.into_iter().map(|k| (k, None)))
            .chain([(ustr("Name"), Some(Variant::String(name)))]);
        for (key, value) in sets {
            if pending.is_some_and(|p| p.prop(id, key) || (key == "SmoothGrid" && p.chunks.keys().any(|(r, _)| *r == id))) {
                continue;
            }
            write(d, id, key, value);
            if key == "SmoothGrid" {
                self.note_terrain(d, id);
            }
        }
    }

    fn move_to(&mut self, d: &mut Document, id: Ref, parent: Ref) -> bool {
        if d.dom.get_by_ref(id).is_some_and(|i| i.parent() == parent) {
            return true;
        }
        let mut cur = parent;
        while let Some(i) = d.dom.get_by_ref(cur) {
            if cur == id {
                return false;
            }
            cur = i.parent();
        }
        // (services stay where they are)
        let root = d.dom.root_ref();
        if !d.exists(parent) || parent == root || d.dom.get_by_ref(id).is_none_or(|i| i.parent() == root) {
            return false;
        }
        d.dom.transfer_within(id, parent);
        d.mark_tree(id);
        self.link(id, parent);
        true
    }

    /// Removes `id` and what is under it here; those are returned.
    fn remove(&mut self, d: &mut Document, id: Ref) -> Vec<Ref> {
        let root = d.dom.root_ref();
        self.unlink(id);
        if id == root || d.dom.get_by_ref(id).is_none_or(|i| i.parent() == root) {
            return Vec::new();
        }
        let all: Vec<Ref> = d.dom.descendants_of(id).map(|i| i.referent()).collect();
        for r in &all {
            self.unlink(*r);
        }
        d.dom.destroy(id);
        d.mark_tree(id);
        all
    }
}

enum Out {
    Bytes(Vec<u8>),
    /// Messages a thread is still making.
    Stream(Receiver<Vec<u8>>),
}

/// A link and what waits for room on it.
struct Pipe {
    link: Link,
    out: VecDeque<Out>,
    files: Outbox,
    coming: Inbox,
}

impl Pipe {
    fn new(link: Link) -> Self {
        Self { link, out: VecDeque::new(), files: Outbox::default(), coming: Inbox::default() }
    }

    fn send(&mut self, msg: &Msg) -> Result<(), String> {
        self.out.push_back(Out::Bytes(encode(msg)?));
        Ok(())
    }

    /// Tells the other side of the imported files it is about to hear of.
    fn announce<'a>(&mut self, values: impl Iterator<Item = &'a Variant>) -> Result<(), String> {
        let new = self.files.announce(values);
        if new.is_empty() { Ok(()) } else { self.send(&Msg::Files(new)) }
    }

    fn expect(&mut self, files: Vec<String>) -> Result<(), String> {
        files.iter().for_each(|uri| self.files.has(uri));
        self.coming.expect(files)
    }

    fn pump(&mut self) -> Result<(), String> {
        loop {
            let (slots, room) = self.link.reliable_headroom();
            if slots == 0 {
                return Ok(());
            }
            match self.out.front() {
                None => {
                    let link = &self.link;
                    return self.files.pump(None, || link.reliable_headroom(), |p| link.send(encode(&Msg::File(p))?, false));
                }
                Some(Out::Bytes(b)) => {
                    // (one that never fits is refused by the link)
                    if b.len() > room && b.len() <= renge_core::mech::STEAM_RELIABLE_MAX_BYTES {
                        return Ok(());
                    }
                    if let Some(Out::Bytes(b)) = self.out.pop_front() {
                        self.link.send(b, false)?;
                    }
                }
                Some(Out::Stream(rx)) => match rx.try_recv() {
                    Ok(b) => self.out.push_front(Out::Bytes(b)),
                    Err(TryRecvError::Empty) => return Ok(()),
                    Err(TryRecvError::Disconnected) => drop(self.out.pop_front()),
                },
            }
        }
    }

    fn recv(&mut self) -> Result<Option<Msg>, String> {
        match self.link.recv()? {
            Some(bytes) => decode_within(&bytes, CO_EDIT_MAX_FRAME_BYTES).map(Some),
            None => Ok(None),
        }
    }
}

/// The values `changes` carry.
fn values(changes: &[Change]) -> impl Iterator<Item = &Variant> {
    changes.iter().flat_map(|c| {
        let (listed, one) = match c {
            Change::Create { props, .. } | Change::Refresh { props, .. } => (props.as_slice(), None),
            Change::Set { value, .. } => (&[][..], value.as_ref()),
            _ => (&[][..], None),
        };
        listed.iter().map(|(_, value)| value).chain(one)
    })
}

/// The document as messages, made on a thread from a copy.
fn snapshot(d: &Document, title: Option<String>) -> Receiver<Vec<u8>> {
    let (tx, rx) = sync_channel(CO_EDIT_SNAPSHOT_AHEAD);
    let mut dom = d.dom.clone();
    // (a shared grid moves on while the thread works)
    let grids = terrain_store::snapshot_stand_ins(&dom, &[dom.root_ref()]);
    let first = title.is_some();
    std::thread::spawn(move || {
        terrain_store::materialize_snapshots(&mut dom, grids);
        let send = |m: &Msg| encode(m).is_ok_and(|b| tx.send(b).is_ok());
        if !send(&Msg::TreeStart { title }) {
            return;
        }
        let root = dom.root_ref();
        let mut queue = VecDeque::from([root]);
        let all = std::iter::from_fn(|| loop {
            let i = dom.get_by_ref(queue.pop_front()?)?;
            let class = i.class.as_str();
            let own = if i.parent() == root {
                UNSAVED_SERVICES.contains(&class)
            } else {
                // (a new document starts where the host looks)
                !first && class == "Camera" && dom.get_by_ref(i.parent()).is_some_and(|p| p.class == "Workspace")
            };
            if own {
                continue;
            }
            queue.extend(i.children());
            let mut props = wire_props(i);
            if first && class == "Workspace" {
                props.extend(i.properties.get(&ustr("CurrentCamera")).map(|v| ("CurrentCamera".to_string(), v.clone())));
            }
            return Some(Change::Create {
                id: i.referent(),
                parent: i.parent(),
                class: class.to_string(),
                name: i.name.clone(),
                props,
            });
        });
        let mut open = true;
        split(all, |part| {
            open = send(&Msg::Tree(part));
            open
        });
        if open {
            send(&Msg::TreeEnd);
        }
    });
    rx
}

/// A guest, as the host has it.
struct Seat {
    id: u32,
    pipe: Pipe,
    /// It was sent the document.
    joined: bool,
}

struct Hosting {
    door: Listener,
    lobby: Option<u64>,
    seats: Vec<Seat>,
    next_id: u32,
}

impl Hosting {
    /// Edits, with word of the files they use.
    fn relay_edits(&mut self, from: Option<usize>, edits: Vec<Change>) -> Result<(), String> {
        for (at, seat) in self.seats.iter_mut().enumerate() {
            if Some(at) != from && seat.joined {
                seat.pipe.announce(values(&edits))?;
            }
        }
        self.relay(from, &Msg::Edits(edits))
    }

    /// Sends `msg` to everyone who has the document, but not back to `from`.
    fn relay(&mut self, from: Option<usize>, msg: &Msg) -> Result<(), String> {
        if !self.seats.iter().enumerate().any(|(at, s)| Some(at) != from && s.joined) {
            return Ok(());
        }
        let bytes = encode(msg)?;
        for (at, seat) in self.seats.iter_mut().enumerate() {
            if Some(at) != from && seat.joined {
                seat.pipe.out.push_back(Out::Bytes(bytes.clone()));
            }
        }
        Ok(())
    }
}

/// The document as it arrives.
struct Loading {
    title: String,
    dom: Option<WeakDom>,
}

impl Loading {
    fn add(&mut self, changes: Vec<Change>) -> Result<(), String> {
        for c in changes {
            let Change::Create { id, parent, class, name, props } = c else { return Err("Invalid document".into()) };
            let new = InstanceBuilder::new(class.as_str()).with_referent(id).with_name(name).with_properties(props);
            match &mut self.dom {
                None if parent.is_none() && class == "DataModel" => self.dom = Some(WeakDom::new(new)),
                Some(dom) if id.is_some() && dom.get_by_ref(id).is_none() && dom.get_by_ref(parent).is_some() => {
                    dom.insert(parent, new);
                }
                _ => return Err("Invalid document".into()),
            }
        }
        Ok(())
    }
}

struct Joining {
    pipe: Pipe,
    seq: u64,
    pending: Pending,
    loading: Option<Loading>,
    /// The instances listed so far while the document comes again.
    again: Option<HashSet<Ref>>,
    /// Something couldn't be applied: ask for the document once every edit
    /// is acknowledged.
    astray: bool,
    asked: bool,
}

enum Role {
    Host(Hosting),
    Guest(Box<Joining>),
}

/// An editing session, hosted or joined.
pub struct CoEdit {
    role: Role,
    /// The document being shared, once there is one.
    doc_id: Option<u64>,
    tree: Option<Tree>,
    people: Vec<Person>,
    name: String,
    last_collect: Option<Instant>,
    last_look: Option<Instant>,
    look: Option<[f32; 5]>,
    sent_look: Option<[f32; 5]>,
    selection: Vec<Ref>,
    sent_selection: Vec<Ref>,
    /// The team test this editor runs.
    testing: Option<u64>,
    sent_testing: Option<u64>,
    /// The session's lobby, for a guest.
    joined: Option<u64>,
    ended: bool,
}

impl CoEdit {
    fn new(role: Role, doc_id: Option<u64>) -> Self {
        Self {
            role,
            doc_id,
            tree: None,
            people: Vec::new(),
            name: String::new(),
            last_collect: None,
            last_look: None,
            look: None,
            sent_look: None,
            selection: Vec::new(),
            sent_selection: Vec::new(),
            testing: None,
            sent_testing: None,
            joined: None,
            ended: false,
        }
    }

    /// Opens a lobby for `d`.
    pub fn host(d: &Document) -> Self {
        Self::host_on(Listener::host(Mode::Edit, &d.title), d)
    }

    fn host_on(door: Listener, d: &Document) -> Self {
        Self::new(Role::Host(Hosting { door, lobby: None, seats: Vec::new(), next_id: 1 }), Some(d.id))
    }

    /// Joins someone's lobby.
    pub fn join(lobby: u64) -> Self {
        Self { joined: Some(lobby), ..Self::join_on(renge_steam::join(lobby, Mode::Edit)) }
    }

    fn join_on(link: Link) -> Self {
        let joining = Joining {
            pipe: Pipe::new(link),
            seq: 0,
            pending: Pending::default(),
            loading: None,
            again: None,
            astray: false,
            asked: false,
        };
        Self::new(Role::Guest(Box::new(joining)), None)
    }

    pub fn hosting(&self) -> bool {
        matches!(self.role, Role::Host(_))
    }

    /// The lobby to invite people to, once it is open.
    pub fn lobby(&self) -> Option<u64> {
        match &self.role {
            Role::Host(h) => h.lobby,
            Role::Guest(_) => None,
        }
    }

    /// The lobby everyone in the session is in.
    pub fn session(&self) -> Option<u64> {
        self.lobby().or(self.joined)
    }

    /// Tells the others about the team test this editor runs, as `host`.
    pub fn set_testing(&mut self, host: Option<u64>) {
        self.testing = host;
    }

    pub fn doc_id(&self) -> Option<u64> {
        self.doc_id
    }

    /// The others in the session.
    pub fn people(&self) -> &[Person] {
        &self.people
    }

    /// Where this editor looks and what it has selected, for the others.
    pub fn show(&mut self, view: [f32; 5], selection: &[Ref]) {
        self.look = Some(view);
        let selection = &selection[..selection.len().min(CO_EDIT_SELECTION_MAX)];
        if self.selection != selection {
            self.selection = selection.to_vec();
        }
    }

    /// Moves edits both ways. `d` is the shared document; without it (before
    /// a guest has one) only the connection moves.
    pub fn poll(&mut self, d: Option<&mut Document>) -> Vec<Event> {
        let mut events = Vec::new();
        if self.ended {
            return events;
        }
        let result = match &self.role {
            Role::Host(_) => match d {
                Some(d) => self.poll_host(d, &mut events),
                None => Ok(()),
            },
            Role::Guest(_) => self.poll_guest(d, &mut events),
        };
        if let Err(why) = result {
            self.ended = true;
            self.people.clear();
            events.push(Event::Ended(why));
        }
        events
    }

    /// Whether edits made since the last send should leave now.
    fn send_due(&self) -> bool {
        self.last_collect.is_none_or(|t| t.elapsed() >= Duration::from_millis(CO_EDIT_SEND_MS))
    }

    /// This editor's camera and selection, when the others should hear.
    fn presence(&mut self, who: u32) -> Vec<Msg> {
        let mut out = Vec::new();
        if self.look != self.sent_look
            && self.last_look.is_none_or(|t| t.elapsed() >= Duration::from_millis(CO_EDIT_LOOK_MS))
        {
            self.last_look = Some(Instant::now());
            self.sent_look = self.look;
            out.extend(self.look.map(|view| Msg::Look { who, view }));
        }
        if self.selection != self.sent_selection {
            self.sent_selection = self.selection.clone();
            out.push(Msg::Select { who, items: self.selection.clone() });
        }
        if self.testing != self.sent_testing {
            self.sent_testing = self.testing;
            out.push(Msg::Test { who, host: self.testing });
        }
        out
    }

    fn poll_host(&mut self, d: &mut Document, events: &mut Vec<Event>) -> Result<(), String> {
        const HOST: u32 = 0;
        let presence = self.presence(HOST);
        let due = self.send_due();
        let Role::Host(h) = &mut self.role else { return Ok(()) };
        match h.door.status() {
            Status::Failed(why) => return Err(why),
            Status::Open(lobby) if h.lobby.is_none() => {
                h.lobby = Some(lobby);
                self.name = renge_steam::me().map(|m| m.name).unwrap_or_else(|| "Host".into());
                events.push(Event::Open(lobby));
            }
            _ => {}
        }
        while let Some(link) = h.door.accept() {
            h.seats.push(Seat { id: h.next_id, pipe: Pipe::new(link), joined: false });
            h.next_id += 1;
        }
        let tree = self.tree.get_or_insert_with(|| {
            d.marks_for(Reader::TeamCreate);
            Tree::of(d)
        });
        // This editor's edits go in before anyone else's.
        let mut incoming: Vec<(usize, Msg)> = Vec::new();
        let mut lost: Vec<(u32, String)> = Vec::new();
        for (at, seat) in h.seats.iter_mut().enumerate() {
            loop {
                match seat.pipe.recv() {
                    Ok(Some(m)) => incoming.push((at, m)),
                    Ok(None) => break,
                    Err(why) => {
                        lost.push((seat.id, why));
                        break;
                    }
                }
            }
        }
        let entering = h.seats.iter().any(|s| !s.joined && s.pipe.link.connected());
        if due || !incoming.is_empty() || entering {
            self.last_collect = Some(Instant::now());
            let mut failed = None;
            split(tree.collect(d), |part| {
                failed = h.relay_edits(None, part).err();
                failed.is_none()
            });
            if let Some(e) = failed {
                return Err(e);
            }
        }
        for at in 0..h.seats.len() {
            if h.seats[at].joined || !h.seats[at].pipe.link.connected() {
                continue;
            }
            let id = h.seats[at].id;
            let name = Some(h.seats[at].pipe.link.peer().name).filter(|n| !n.is_empty()).unwrap_or(format!("Guest {id}"));
            let stream = snapshot(d, Some(d.title.clone()));
            let seat = &mut h.seats[at];
            seat.joined = true;
            seat.pipe.announce(d.dom.descendants().flat_map(|i| i.properties.values()))?;
            seat.pipe.out.push_back(Out::Stream(stream));
            // Who is here, with what they look at.
            let me = Person {
                view: self.look,
                selection: self.selection.clone(),
                testing: self.testing,
                ..Person::new(HOST, self.name.clone())
            };
            for p in std::iter::once(&me).chain(&self.people) {
                seat.pipe.send(&Msg::Joined { who: p.id, name: p.name.clone() })?;
                if let Some(view) = p.view {
                    seat.pipe.send(&Msg::Look { who: p.id, view })?;
                }
                seat.pipe.send(&Msg::Select { who: p.id, items: p.selection.clone() })?;
                if p.testing.is_some() {
                    seat.pipe.send(&Msg::Test { who: p.id, host: p.testing })?;
                }
            }
            h.relay(Some(at), &Msg::Joined { who: id, name: name.clone() })?;
            self.people.push(Person::new(id, name.clone()));
            events.push(Event::Joined(name));
        }
        for m in &presence {
            h.relay(None, m)?;
        }
        let mut applied_any = false;
        for (at, msg) in incoming {
            let who = h.seats[at].id;
            match msg {
                Msg::Push { seq, edits } => {
                    applied_any = true;
                    let done = tree.apply(d, edits, None);
                    if !done.made.is_empty() {
                        h.relay_edits(Some(at), done.made)?;
                    }
                    h.seats[at].pipe.send(&Msg::Ack { seq, refused: done.refused, gone: done.also_gone })?;
                }
                Msg::Again => {
                    let stream = snapshot(d, None);
                    h.seats[at].pipe.out.push_back(Out::Stream(stream));
                }
                Msg::Files(files) => {
                    if let Err(why) = h.seats[at].pipe.expect(files) {
                        lost.push((who, why));
                    }
                }
                // (a bad file costs its sender the seat, not everyone the session)
                Msg::File(piece) => {
                    if let Err(why) = h.seats[at].pipe.coming.take(piece) {
                        lost.push((who, why));
                    }
                }
                Msg::Look { view, .. } => {
                    if view.iter().all(|v| v.is_finite()) {
                        if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                            p.view = Some(view);
                        }
                        h.relay(Some(at), &Msg::Look { who, view })?;
                    }
                }
                Msg::Select { mut items, .. } => {
                    items.truncate(CO_EDIT_SELECTION_MAX);
                    if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                        p.selection = items.clone();
                    }
                    h.relay(Some(at), &Msg::Select { who, items })?;
                }
                Msg::Test { host, .. } => {
                    // (as themselves: nobody sends the others to someone else)
                    let own = h.seats[at].pipe.link.peer().steam_id;
                    let host = host.map(|_| own);
                    if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                        p.testing = host;
                        events.extend(host.map(|_| Event::Testing(p.name.clone())));
                    }
                    h.relay(Some(at), &Msg::Test { who, host })?;
                }
                _ => lost.push((who, "sent something unexpected".into())),
            }
        }
        if applied_any {
            // What others did isn't this editor's edit.
            d.marks_for(Reader::TeamCreate);
        }
        for seat in &mut h.seats {
            if let Err(why) = seat.pipe.pump() {
                lost.push((seat.id, why));
            }
        }
        for (who, why) in lost {
            let Some(at) = h.seats.iter().position(|s| s.id == who) else { continue };
            h.seats.remove(at);
            if let Some(at) = self.people.iter().position(|p| p.id == who) {
                events.push(Event::Left(format!("{} ({why})", self.people.remove(at).name)));
                h.relay(None, &Msg::Left { who })?;
            }
        }
        Ok(())
    }

    fn poll_guest(&mut self, mut d: Option<&mut Document>, events: &mut Vec<Event>) -> Result<(), String> {
        let presence = if d.is_some() { self.presence(0) } else { Vec::new() };
        let due = self.send_due();
        let started = Instant::now();
        // (received edits are applied only over collected ones: applying
        // empties the journal)
        let mut receive = true;
        let Role::Guest(g) = &mut self.role else { return Ok(()) };
        if let Some(d) = d.as_deref_mut() {
            // (the editor's own setup of the document isn't an edit)
            let tree = self.tree.get_or_insert_with(|| {
                d.marks_for(Reader::TeamCreate);
                Tree::of(d)
            });
            receive = due || g.pipe.link.has_message();
            if receive {
                self.last_collect = Some(started);
                let mut failed = None;
                split(tree.collect(d), |edits| {
                    g.seq += 1;
                    g.pending.add(g.seq, &edits);
                    failed = g
                        .pipe
                        .announce(values(&edits))
                        .and_then(|()| g.pipe.send(&Msg::Push { seq: g.seq, edits }))
                        .err();
                    failed.is_none()
                });
                if let Some(e) = failed {
                    return Err(e);
                }
            }
            for m in &presence {
                g.pipe.send(m)?;
            }
        } else if self.doc_id.is_some() {
            // The document isn't at hand: its edits wait in the link.
            return g.pipe.pump();
        }
        let mut applied = false;
        while receive && started.elapsed() < Duration::from_millis(CO_EDIT_RECEIVE_MS) {
            let Some(msg) = g.pipe.recv()? else { break };
            match msg {
                Msg::Files(files) => g.pipe.expect(files)?,
                Msg::File(piece) => g.pipe.coming.take(piece)?,
                Msg::TreeStart { title: Some(title) } if self.doc_id.is_none() => {
                    g.loading = Some(Loading { title, dom: None });
                }
                Msg::TreeStart { .. } => g.again = Some(HashSet::new()),
                Msg::Tree(changes) => {
                    if let Some(l) = &mut g.loading {
                        l.add(changes)?;
                    } else if let (Some(d), Some(tree), Some(seen)) = (d.as_deref_mut(), &mut self.tree, &mut g.again) {
                        seen.extend(changes.iter().filter_map(|c| match c {
                            Change::Create { id, .. } => Some(*id),
                            _ => None,
                        }));
                        applied = true;
                        g.astray |= tree.apply(d, changes, Some(&g.pending)).refused;
                    }
                }
                Msg::TreeEnd => {
                    if let Some(l) = g.loading.take() {
                        let dom = l.dom.ok_or("The host sent no document")?;
                        let doc = Document::from_play_dom(dom, l.title);
                        self.doc_id = Some(doc.id);
                        events.push(Event::Loaded(Box::new(doc)));
                        // The rest is for the document in the editor.
                        break;
                    }
                    if let (Some(d), Some(tree), Some(seen)) = (d.as_deref_mut(), &mut self.tree, g.again.take()) {
                        let extra: Vec<Ref> = tree
                            .parents
                            .keys()
                            .filter(|r| **r != d.dom.root_ref() && !seen.contains(r))
                            .copied()
                            .collect();
                        applied = true;
                        tree.apply(d, vec![Change::Remove { ids: extra }], Some(&g.pending));
                        g.asked = false;
                        g.astray &= !g.pending.is_empty();
                    }
                }
                Msg::Edits(changes) => {
                    if let (Some(d), Some(tree)) = (d.as_deref_mut(), &mut self.tree) {
                        applied = true;
                        g.astray |= tree.apply(d, changes, Some(&g.pending)).refused;
                    }
                }
                Msg::Ack { seq, refused, gone } => {
                    g.pending.done(seq);
                    g.astray |= refused;
                    if let (Some(d), Some(tree), false) = (d.as_deref_mut(), &mut self.tree, gone.is_empty()) {
                        applied = true;
                        tree.apply(d, vec![Change::Remove { ids: gone }], Some(&g.pending));
                    }
                }
                Msg::Joined { who, name } => {
                    if self.people.iter().all(|p| p.id != who) {
                        self.people.push(Person::new(who, name.clone()));
                        events.push(Event::Joined(name));
                    }
                }
                Msg::Left { who } => {
                    if let Some(at) = self.people.iter().position(|p| p.id == who) {
                        events.push(Event::Left(self.people.remove(at).name));
                    }
                }
                Msg::Look { who, view } => {
                    if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                        p.view = Some(view).filter(|v| v.iter().all(|x| x.is_finite()));
                    }
                }
                Msg::Select { who, items } => {
                    if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                        p.selection = items;
                    }
                }
                Msg::Test { who, host } => {
                    if let Some(p) = self.people.iter_mut().find(|p| p.id == who) {
                        p.testing = host;
                        events.extend(host.map(|_| Event::Testing(p.name.clone())));
                    }
                }
                Msg::Push { .. } | Msg::Again => return Err("The host sent something unexpected".into()),
            }
        }
        if let Some(d) = d.filter(|_| applied) {
            d.marks_for(Reader::TeamCreate);
        }
        if let Some(tree) = self.tree.as_mut().filter(|_| g.pending.is_empty()) {
            tree.dropped.clear();
        }
        if g.astray && !g.asked && g.pending.is_empty() {
            g.astray = false;
            g.asked = true;
            g.pipe.send(&Msg::Again)?;
        }
        g.pipe.pump()
    }
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.props.is_empty()
            && self.whole.is_empty()
            && self.parents.is_empty()
            && self.made.is_empty()
            && self.removed.is_empty()
            && self.chunks.is_empty()
    }
}

#[cfg(test)]
#[path = "co_edit_tests.rs"]
mod tests;
