//! Animation graphs as a place keeps them (docs/ANIMATION-GRAPH.md): what the
//! graph window (src/anim_graph) shows and changes. renge-engine's
//! domains/anim_graph.rs plays them.
//!
//! An AnimationGraphDefinition holds its nodes side by side, also those inside
//! a state. An ObjectValue in a node is one of its pins, pointing at the node
//! that goes into it. In a state machine each of those is a state. What only
//! the window needs is in attributes: `Pos`, and `In`, the `Id` of the state a
//! node is inside.

use rbx_dom_weak::types::{Attributes, Enum, Ref, Variant, Vector2};
use rbx_dom_weak::{ustr, InstanceBuilder, WeakDom};

use crate::doc::{self, Document};
use crate::{character, default_scripts};

pub const CLASS: &str = "AnimationGraphDefinition";
/// The attribute with a graph's address.
pub const ID: &str = "GraphId";
/// Where the window has a machine's "Any State".
pub const ANY: &str = "AnyPos";
const NODE: &str = "AnimationNodeDefinition";
const TRANSITION: &str = "StateMachineTransitionDefinition";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Output,
    Clip,
    /// Poses on a line, and on a plane.
    Line,
    Plane,
    /// One pose over another, on some bones.
    Layer,
    /// One of two poses, and one of several.
    YesNo,
    Number,
    Machine,
    Speed,
    Add,
    Over,
    Subtract,
    Other,
}

/// What can be added, as the window calls it.
pub const KINDS: &[(Kind, &str, &str)] = &[
    (Kind::Clip, "Animation", "Plays one animation"),
    (Kind::Machine, "State Machine", "States such as standing, jumping and climbing, and when to go from one to another"),
    (Kind::Line, "Blend Line", "Mixes animations by one number, such as standing, walking and running by speed"),
    (Kind::Plane, "Blend Plane", "Mixes animations by two numbers, such as walking in any direction"),
    (Kind::Layer, "Body Layer", "Plays one pose on part of the body, over another"),
    (Kind::YesNo, "Switch: Yes or No", "One of two poses"),
    (Kind::Number, "Switch: Number", "One of several poses, by a number"),
    (Kind::Speed, "Speed", "Makes everything before it faster or slower"),
    (Kind::Add, "Add", "Adds an animation's movement on top of a pose"),
];

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Output => "Result",
            Kind::Over => "Over",
            Kind::Subtract => "Subtract",
            Kind::Other => "Unknown",
            _ => KINDS.iter().find(|k| k.0 == self).map_or("", |k| k.1),
        }
    }

    fn node_type(self) -> &'static str {
        match self {
            Kind::Output => "GraphOutput",
            Kind::Clip => "ClipNode",
            Kind::Line => "Blend1DNode",
            Kind::Plane => "Blend2DNode",
            Kind::Layer => "MaskNode",
            Kind::YesNo | Kind::Number => "SelectNode",
            Kind::Machine => "StateMachineNode",
            Kind::Speed => "SpeedNode",
            Kind::Add => "AddNode",
            Kind::Over => "OverNode",
            Kind::Subtract => "SubtractNode",
            Kind::Other => "InvalidNode",
        }
    }

    /// The pins it always has; others get one for each pose.
    pub fn pins(self) -> &'static [&'static str] {
        match self {
            Kind::Output | Kind::Speed => &["Pose"],
            Kind::Layer => &["Base", "Layer"],
            Kind::YesNo => &["True", "False"],
            Kind::Add => &["Base", "Additive"],
            Kind::Over => &["Base", "Over"],
            Kind::Subtract => &["A", "B"],
            _ => &[],
        }
    }

    /// Takes as many poses as are given to it.
    pub fn grows(self) -> bool {
        matches!(self, Kind::Line | Kind::Plane | Kind::Number)
    }
}

/// What the window shows: the graph itself, the states of a machine, or what
/// is inside one state (by its wire).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Graph(Ref),
    Machine(Ref),
    State(Ref),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub name: String,
    pub wire: Option<Ref>,
    pub from: Option<Ref>,
}

/// An arrow between two states, by their wires (`from` None: from any).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub r: Ref,
    pub from: Option<Ref>,
    pub to: Ref,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Param {
    Number(f64),
    Bool(bool),
}

impl Param {
    pub fn variant(self) -> Variant {
        match self {
            Param::Number(n) => Variant::Float64(n),
            Param::Bool(b) => Variant::Bool(b),
        }
    }
}

/// What the player's Animate tells a graph by name (player_animate.luau).
pub const PLAYER_FACTS: &[(&str, Param, &str)] = &[
    ("Speed", Param::Number(0.0), "How fast they go over the ground, in studs a second"),
    ("Forward", Param::Number(0.0), "The same ahead (backwards is below zero)"),
    ("Right", Param::Number(0.0), "The same to their right (left is below zero)"),
    ("Up", Param::Number(0.0), "How fast they rise (falling is below zero)"),
    ("InAir", Param::Bool(false), "Jumping or falling"),
    ("Jumping", Param::Bool(false), "Just jumped"),
    ("Falling", Param::Bool(false), "Falling"),
    ("Climbing", Param::Bool(false), "On a ladder"),
    ("Swimming", Param::Bool(false), "In water"),
    ("Sitting", Param::Bool(false), "In a seat"),
    ("HasTool", Param::Bool(false), "Holding a tool"),
    ("Health", Param::Number(100.0), "Their health"),
    ("Dead", Param::Bool(false), "Died. Without it, the usual death is played"),
];

// ------------------------------------------------------------------ reading

pub fn attribute(d: &Document, r: Ref, name: &str) -> Option<Variant> {
    match d.prop(r, "Attributes")? {
        Variant::Attributes(a) => a.get(name).cloned(),
        _ => None,
    }
}

/// (attributes out of a file have their text as bytes)
pub fn string(v: &Variant) -> Option<String> {
    match v {
        Variant::String(s) => Some(s.clone()),
        Variant::BinaryString(b) => String::from_utf8(AsRef::<[u8]>::as_ref(b).to_vec()).ok(),
        _ => None,
    }
}

pub fn text(d: &Document, r: Ref, name: &str) -> Option<String> {
    string(&attribute(d, r, name)?)
}

pub fn number(d: &Document, r: Ref, name: &str) -> Option<f64> {
    match attribute(d, r, name)? {
        Variant::Float64(n) => Some(n),
        Variant::Float32(n) => Some(n as f64),
        Variant::Int32(n) => Some(n as f64),
        _ => None,
    }
}

pub fn flag(d: &Document, r: Ref, name: &str) -> Option<bool> {
    match attribute(d, r, name)? {
        Variant::Bool(b) => Some(b),
        _ => None,
    }
}

/// A number or a formula, as it is typed: "2", "Speed / 16".
pub fn formula(d: &Document, r: Ref, name: &str) -> Option<String> {
    let v = attribute(d, r, name)?;
    if let Some(s) = string(&v) {
        return Some(s.strip_prefix("param::").map(str::to_string).unwrap_or(s));
    }
    match v {
        Variant::Bool(b) => Some(b.to_string()),
        _ => number(d, r, name).map(|n| n.to_string()),
    }
}

pub fn name(d: &Document, r: Ref) -> String {
    d.dom.get_by_ref(r).map(|i| i.name.clone()).unwrap_or_default()
}

fn children(d: &Document, r: Ref) -> Vec<Ref> {
    d.dom.get_by_ref(r).map(|i| i.children().to_vec()).unwrap_or_default()
}

fn is(d: &Document, r: Ref, class: &str) -> bool {
    d.class_of(r).is_some_and(|c| c == class)
}

fn points_at(d: &Document, r: Ref, prop: &str) -> Option<Ref> {
    match d.prop(r, prop)? {
        Variant::Ref(to) => Some(to).filter(|to| to.is_some() && d.exists(*to)),
        _ => None,
    }
}

/// All graphs of the place, by name.
pub fn graphs(d: &Document) -> Vec<Ref> {
    let mut all: Vec<(String, Ref)> =
        d.dom.descendants().filter(|i| i.class == CLASS).map(|i| (i.name.to_lowercase(), i.referent())).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter().map(|(_, r)| r).collect()
}

pub fn nodes(d: &Document, graph: Ref) -> Vec<Ref> {
    children(d, graph).into_iter().filter(|r| is(d, *r, NODE)).collect()
}

/// The graph `r` is in or is.
pub fn graph_of(d: &Document, r: Ref) -> Option<Ref> {
    let mut at = r;
    loop {
        let i = d.dom.get_by_ref(at)?;
        if i.class == CLASS {
            return Some(at);
        }
        at = i.parent();
    }
}

pub fn kind(d: &Document, node: Ref) -> Kind {
    let kind = doc::enum_u32(d.prop(node, "NodeType")).and_then(|n| doc::enum_item_name("AnimationNodeType", n));
    match kind.as_deref().unwrap_or("") {
        "GraphOutput" => Kind::Output,
        "ClipNode" => Kind::Clip,
        "Blend1DNode" => Kind::Line,
        "Blend2DNode" => Kind::Plane,
        "MaskNode" => Kind::Layer,
        "SelectNode" => {
            let yes_no = flag(d, node, "YesNo")
                .unwrap_or_else(|| wires(d, node).iter().any(|w| matches!(name(d, *w).as_str(), "True" | "False")));
            if yes_no { Kind::YesNo } else { Kind::Number }
        }
        "StateMachineNode" => Kind::Machine,
        "SpeedNode" => Kind::Speed,
        "AddNode" => Kind::Add,
        "OverNode" => Kind::Over,
        "SubtractNode" => Kind::Subtract,
        _ => Kind::Other,
    }
}

/// The ObjectValues in a node: its pins that have something.
fn wires(d: &Document, node: Ref) -> Vec<Ref> {
    children(d, node).into_iter().filter(|r| is(d, *r, "ObjectValue") && name(d, *r) != "Entry").collect()
}

pub fn source(d: &Document, wire: Ref) -> Option<Ref> {
    points_at(d, wire, "Value").filter(|r| is(d, *r, NODE))
}

/// The pins of a node, those with nothing in them too.
pub fn pins(d: &Document, node: Ref) -> Vec<Pin> {
    let kind = kind(d, node);
    let wires = wires(d, node);
    if kind.pins().is_empty() {
        let mut out: Vec<Pin> =
            wires.iter().map(|w| Pin { name: name(d, *w), wire: Some(*w), from: source(d, *w) }).collect();
        // (as the player of it puts them in order)
        out.sort_by(|a, b| {
            let n = |p: &Pin| p.name.parse::<f64>().unwrap_or(f64::INFINITY);
            n(a).total_cmp(&n(b)).then_with(|| a.name.cmp(&b.name))
        });
        return out;
    }
    kind.pins()
        .iter()
        .map(|p| {
            let wire = wires.iter().copied().find(|w| name(d, *w) == *p);
            Pin { name: p.to_string(), wire, from: wire.and_then(|w| source(d, w)) }
        })
        .collect()
}

pub fn states(d: &Document, machine: Ref) -> Vec<Ref> {
    wires(d, machine)
}

/// The state a machine starts in.
pub fn first_state(d: &Document, machine: Ref) -> Option<Ref> {
    let states = states(d, machine);
    let asked = text(d, machine, "DefaultState");
    states.iter().copied().find(|s| Some(name(d, *s)) == asked).or_else(|| {
        let mut named: Vec<(String, Ref)> = states.iter().map(|s| (name(d, *s), *s)).collect();
        named.sort_by(|a, b| a.0.cmp(&b.0));
        named.first().map(|s| s.1)
    })
}

pub fn ways(d: &Document, machine: Ref) -> Vec<Way> {
    let states = states(d, machine);
    // (graphs made by a script can name the pose instead of its state)
    let state = |r: Ref| states.iter().copied().find(|s| *s == r || source(d, *s) == Some(r));
    children(d, machine)
        .into_iter()
        .filter(|r| is(d, *r, TRANSITION))
        .filter_map(|r| {
            let from = points_at(d, r, "From");
            Some(Way { r, from: from.and_then(state), to: points_at(d, r, "To").and_then(state)? })
                .filter(|w| w.from.is_some() == from.is_some())
        })
        .collect()
}

/// The state a node is inside.
pub fn inside(d: &Document, node: Ref) -> Option<Ref> {
    let graph = graph_of(d, node)?;
    if let Some(id) = text(d, node, "In") {
        let found = nodes(d, graph).into_iter().flat_map(|n| wires(d, n)).find(|w| text(d, *w, "Id").as_deref() == Some(&id));
        if found.is_some() {
            return found;
        }
    }
    // Made by a script: where it leads.
    let mut at = node;
    for _ in 0..64 {
        let (to, wire) = nodes(d, graph)
            .into_iter()
            .find_map(|n| wires(d, n).into_iter().find(|w| source(d, *w) == Some(at)).map(|w| (n, w)))?;
        if kind(d, to) == Kind::Machine {
            return Some(wire);
        }
        at = to;
    }
    None
}

/// The nodes of a level (a machine's are its states: `states`).
pub fn shown(d: &Document, level: Level) -> Vec<Ref> {
    match level {
        Level::Graph(g) => nodes(d, g).into_iter().filter(|n| inside(d, *n).is_none()).collect(),
        Level::State(s) => {
            let Some(g) = graph_of(d, s) else { return Vec::new() };
            nodes(d, g).into_iter().filter(|n| inside(d, *n) == Some(s)).collect()
        }
        Level::Machine(_) => Vec::new(),
    }
}

/// The way to a level from the graph: each level above it, then itself.
pub fn path(d: &Document, level: Level) -> Vec<Level> {
    let mut out = vec![level];
    loop {
        let up = match *out.last().expect("a level") {
            Level::Graph(_) => break,
            Level::State(s) => match d.dom.get_by_ref(s) {
                Some(i) => Level::Machine(i.parent()),
                None => break,
            },
            Level::Machine(m) => match (inside(d, m), graph_of(d, m)) {
                (Some(s), _) => Level::State(s),
                (None, Some(g)) => Level::Graph(g),
                _ => break,
            },
        };
        if out.contains(&up) {
            break;
        }
        out.push(up);
    }
    out.reverse();
    out
}

pub fn level_exists(d: &Document, level: Level) -> bool {
    match level {
        Level::Graph(r) => is(d, r, CLASS),
        Level::Machine(r) => is(d, r, NODE) && kind(d, r) == Kind::Machine,
        Level::State(r) => is(d, r, "ObjectValue"),
    }
}

pub fn place(d: &Document, r: Ref, key: &str) -> Option<[f32; 2]> {
    match attribute(d, r, key)? {
        Variant::Vector2(v) => Some([v.x, v.y]),
        _ => None,
    }
}

pub fn params(d: &Document, graph: Ref) -> Vec<(String, Param)> {
    let Some(Variant::Attributes(a)) = d.prop(graph, "Attributes") else { return Vec::new() };
    a.iter()
        .filter(|(k, _)| !k.starts_with("RBX"))
        .filter_map(|(k, v)| {
            let v = match v {
                Variant::Float64(n) => Param::Number(*n),
                Variant::Float32(n) => Param::Number(*n as f64),
                Variant::Bool(b) => Param::Bool(*b),
                _ => return None,
            };
            Some((k.clone(), v))
        })
        .collect()
}

/// The address an animation of a node has.
pub fn animation(d: &Document, node: Ref) -> Option<String> {
    text(d, node, "AnimationId").filter(|a| !a.is_empty())
}

// ----------------------------------------------------------------- changing

/// Several changes as one step to undo.
fn once<T>(d: &mut Document, label: &str, change: impl FnOnce(&mut Document) -> T) -> T {
    let before = d.undo_len();
    let out = change(d);
    d.squash_undo_since(before, label);
    out
}

/// Sets attributes, or takes them away (None). Those of one `merge` in a row
/// are one step to undo.
pub fn set(d: &mut Document, label: &str, r: Ref, values: &[(&str, Option<Variant>)], merge: Option<&str>) {
    let mut a = match d.prop(r, "Attributes") {
        Some(Variant::Attributes(a)) => a,
        _ => Attributes::new(),
    };
    for (name, value) in values {
        match value {
            Some(v) => drop(a.insert((*name).into(), v.clone())),
            None => drop(a.remove(*name)),
        }
    }
    let merge = merge.map(|m| format!("graph.{m}.{r}"));
    d.set_props(label, vec![(r, ustr("Attributes"), Variant::Attributes(a))], merge);
}

/// Moves nodes or states. One drag is one step.
/// (under `Pos`, or the attribute of a box that is nothing of its own)
pub fn move_to(d: &mut Document, places: &[(Ref, &str, [f32; 2])], drag: u64) {
    let edits = places
        .iter()
        .map(|(r, key, at)| {
            let mut a = match d.prop(*r, "Attributes") {
                Some(Variant::Attributes(a)) => a,
                _ => Attributes::new(),
            };
            a.insert((*key).into(), pos(*at));
            (*r, ustr("Attributes"), Variant::Attributes(a))
        })
        .collect();
    d.set_props("Move in Graph", edits, Some(format!("graph.move.{drag}")));
}

fn attributes(values: &[(&str, Variant)]) -> Variant {
    let mut a = Attributes::new();
    for (k, v) in values {
        a.insert((*k).into(), v.clone());
    }
    Variant::Attributes(a)
}

fn pos([x, y]: [f32; 2]) -> Variant {
    Variant::Vector2(Vector2::new(x.round(), y.round()))
}

fn insert_node(d: &mut Document, graph: Ref, kind: Kind, state: Option<Ref>, at: [f32; 2]) -> Ref {
    let mut values = vec![("Pos", pos(at))];
    if let Some(id) = state.and_then(|s| text(d, s, "Id")) {
        values.push(("In", Variant::String(id)));
    }
    match kind {
        Kind::Line | Kind::Plane => values.push(("Smoothing", Variant::Float64(0.1))),
        Kind::YesNo => values.extend([("YesNo", Variant::Bool(true)), ("Duration", Variant::Float64(0.2))]),
        Kind::Number => values.push(("Duration", Variant::Float64(0.2))),
        Kind::Layer => values.push(("Bones", Variant::String("spine_02".into()))),
        _ => {}
    }
    let kind_value = doc::enum_item_value("AnimationNodeType", kind.node_type()).unwrap_or(0);
    d.insert(
        graph,
        InstanceBuilder::new(NODE)
            .with_name(kind.title())
            .with_property("NodeType", Enum::from_u32(kind_value))
            .with_property("Attributes", attributes(&values)),
    )
}

pub fn add_node(d: &mut Document, level: Level, kind: Kind, at: [f32; 2]) -> Option<Ref> {
    let (graph, state) = match level {
        Level::Graph(g) => (g, None),
        Level::State(s) => {
            identify(d, s);
            (graph_of(d, s)?, Some(s))
        }
        Level::Machine(_) => return None,
    };
    Some(once(d, "Add to Graph", |d| {
        let node = insert_node(d, graph, kind, state, at);
        if kind == Kind::Machine {
            insert_state(d, node, "Start", [0.0, 0.0]);
        }
        node
    }))
}

fn new_id(d: &Document, graph: Ref) -> String {
    let used = nodes(d, graph).into_iter().flat_map(|n| wires(d, n)).filter_map(|w| text(d, w, "Id"));
    let last = used.filter_map(|id| id.strip_prefix('s')?.parse::<u32>().ok()).max().unwrap_or(0);
    format!("s{}", last + 1)
}

/// Gives a state a script made an Id, so that nodes can be put in it.
fn identify(d: &mut Document, state: Ref) {
    if text(d, state, "Id").is_none() {
        if let Some(g) = graph_of(d, state) {
            let id = new_id(d, g);
            set(d, "Graph State", state, &[("Id", Some(Variant::String(id)))], None);
        }
    }
}

fn free_name(taken: &[String], wanted: &str) -> String {
    let mut out = wanted.to_string();
    let mut n = 2;
    while taken.contains(&out) {
        out = format!("{wanted} {n}");
        n += 1;
    }
    out
}

fn state_names(d: &Document, machine: Ref) -> Vec<String> {
    states(d, machine).iter().map(|s| name(d, *s)).collect()
}

fn insert_state(d: &mut Document, machine: Ref, wanted: &str, at: [f32; 2]) -> Ref {
    let graph = graph_of(d, machine).expect("a machine is in a graph");
    let id = new_id(d, graph);
    let name = free_name(&state_names(d, machine), wanted);
    let first = states(d, machine).is_empty();
    let state = d.insert(
        machine,
        InstanceBuilder::new("ObjectValue")
            .with_name(name.clone())
            .with_property("Attributes", attributes(&[("Id", Variant::String(id)), ("Pos", pos(at))])),
    );
    let clip = insert_node(d, graph, Kind::Clip, Some(state), [0.0, 0.0]);
    d.set_props("Add State", vec![(state, ustr("Value"), Variant::Ref(clip))], None);
    if first {
        set(d, "Add State", machine, &[("DefaultState", Some(Variant::String(name)))], None);
    }
    state
}

/// A new state with an animation in it still to be picked.
pub fn add_state(d: &mut Document, machine: Ref, wanted: &str, at: [f32; 2]) -> Ref {
    once(d, "Add State", |d| insert_state(d, machine, wanted, at))
}

pub fn rename_state(d: &mut Document, state: Ref, wanted: &str) {
    let wanted = wanted.trim();
    let (Some(machine), old) = (d.dom.get_by_ref(state).map(|i| i.parent()), name(d, state)) else { return };
    if wanted.is_empty() || wanted == old {
        return;
    }
    let others: Vec<String> = state_names(d, machine).into_iter().filter(|n| *n != old).collect();
    let new = free_name(&others, wanted);
    let was_first = first_state(d, machine) == Some(state);
    once(d, "Rename State", |d| {
        d.rename(state, &new);
        if was_first {
            set(d, "Rename State", machine, &[("DefaultState", Some(Variant::String(new)))], None);
        }
    });
}

pub fn start_with(d: &mut Document, state: Ref) {
    let Some(machine) = d.dom.get_by_ref(state).map(|i| i.parent()) else { return };
    let name = Variant::String(name(d, state));
    set(d, "First State", machine, &[("DefaultState", Some(name))], None);
}

/// An arrow from a state (None: any) to another.
pub fn add_way(d: &mut Document, machine: Ref, from: Option<Ref>, to: Ref) -> Option<Ref> {
    if from == Some(to) {
        return None;
    }
    if let Some(had) = ways(d, machine).iter().find(|w| w.from == from && w.to == to) {
        return Some(had.r);
    }
    Some(once(d, "Add Transition", |d| insert_way(d, machine, from, to)))
}

fn insert_way(d: &mut Document, machine: Ref, from: Option<Ref>, to: Ref) -> Ref {
    let mut made = InstanceBuilder::new(TRANSITION)
        .with_name("Transition")
        .with_property("To", Variant::Ref(to))
        .with_property("Attributes", attributes(&[("Duration", Variant::Float64(0.2))]));
    if let Some(from) = from {
        made.add_property("From", Variant::Ref(from));
    }
    d.insert(machine, made)
}

/// Whether `node` gets its pose from `from` somewhere along the way.
fn feeds(d: &Document, from: Ref, node: Ref) -> bool {
    let (mut open, mut seen) = (vec![node], Vec::new());
    while let Some(n) = open.pop() {
        if n == from {
            return true;
        }
        if !seen.contains(&n) {
            seen.push(n);
            open.extend(wires(d, n).into_iter().filter_map(|w| source(d, w)));
        }
    }
    false
}

/// Takes a pose off where it goes: each goes to one place.
fn release(d: &mut Document, from: Ref) {
    let Some(graph) = graph_of(d, from) else { return };
    let used: Vec<Ref> =
        nodes(d, graph).into_iter().flat_map(|n| wires(d, n)).filter(|w| source(d, *w) == Some(from)).collect();
    for wire in used {
        cut_wire(d, wire);
    }
}

fn cut_wire(d: &mut Document, wire: Ref) {
    let machine = d.dom.get_by_ref(wire).is_some_and(|i| kind(d, i.parent()) == Kind::Machine);
    if machine {
        // (a state stays, with nothing in it)
        d.set_props("Disconnect", vec![(wire, ustr("Value"), Variant::Ref(Ref::none()))], None);
    } else {
        d.remove(&[wire]);
    }
}

pub fn disconnect(d: &mut Document, wire: Ref) {
    once(d, "Disconnect", |d| cut_wire(d, wire));
}

/// Where a pose can go: a pin of a node, a new one of those that grow, or out
/// of a state.
#[derive(Clone, Debug, PartialEq)]
pub enum Into {
    Pin(Ref, String),
    New(Ref),
    State(Ref),
}

pub fn connect(d: &mut Document, from: Ref, to: &Into) -> bool {
    let node = match to {
        Into::Pin(n, _) | Into::New(n) => *n,
        Into::State(s) => match d.dom.get_by_ref(*s) {
            Some(i) => i.parent(),
            None => return false,
        },
    };
    if feeds(d, node, from) || kind(d, from) == Kind::Output {
        return false;
    }
    once(d, "Connect", |d| {
        release(d, from);
        match to {
            Into::State(state) => d.set_props("Connect", vec![(*state, ustr("Value"), Variant::Ref(from))], None),
            Into::Pin(node, pin) => {
                let had = pins(d, *node).into_iter().find(|p| p.name == *pin).and_then(|p| p.wire);
                match had {
                    Some(wire) => d.set_props("Connect", vec![(wire, ustr("Value"), Variant::Ref(from))], None),
                    None => drop(d.insert(*node, wire(pin, from))),
                }
            }
            Into::New(node) => {
                let had = pins(d, *node);
                let next = had.iter().filter_map(|p| p.name.parse::<u32>().ok()).max().unwrap_or(0) + 1;
                let mut made = wire(&next.to_string(), from);
                // The next one along the line, a little way on.
                match kind(d, *node) {
                    Kind::Line => {
                        let far = had.iter().filter_map(|p| number(d, p.wire?, "Position")).fold(f64::NEG_INFINITY, f64::max);
                        let at = if far.is_finite() { far + 8.0 } else { 0.0 };
                        made.add_property("Attributes", attributes(&[("Position", Variant::Float64(at))]));
                    }
                    Kind::Plane => {
                        const AROUND: [[f32; 2]; 5] = [[0.0, 0.0], [0.0, 16.0], [0.0, -16.0], [16.0, 0.0], [-16.0, 0.0]];
                        let at = AROUND.get(had.len()).copied().unwrap_or([8.0 * had.len() as f32, 16.0]);
                        made.add_property("Attributes", attributes(&[("Position", pos(at))]));
                    }
                    _ => {}
                }
                d.insert(*node, made);
            }
        }
    });
    true
}

fn wire(pin: &str, from: Ref) -> InstanceBuilder {
    InstanceBuilder::new("ObjectValue").with_name(pin).with_property("Value", Variant::Ref(from))
}

/// All that goes when `r` does: a node with what is inside its states, a state
/// with its arrows, an arrow.
pub fn remove(d: &mut Document, what: &[Ref]) {
    let mut gone: Vec<Ref> = Vec::new();
    let mut open = what.to_vec();
    while let Some(r) = open.pop() {
        if gone.contains(&r) || !d.exists(r) || (is(d, r, NODE) && kind(d, r) == Kind::Output) {
            continue;
        }
        gone.push(r);
        if is(d, r, NODE) {
            if kind(d, r) == Kind::Machine {
                open.extend(states(d, r));
            }
            if let Some(g) = graph_of(d, r) {
                // (the wires from it, not the states they may be)
                let used = nodes(d, g).into_iter().flat_map(|n| wires(d, n).into_iter().map(move |w| (n, w)));
                gone.extend(used.filter(|(n, w)| source(d, *w) == Some(r) && kind(d, *n) != Kind::Machine).map(|u| u.1));
            }
        } else if is(d, r, "ObjectValue") {
            open.extend(shown(d, Level::State(r)));
            if let Some(machine) = d.dom.get_by_ref(r).map(|i| i.parent()) {
                gone.extend(ways(d, machine).iter().filter(|w| w.from == Some(r) || w.to == r).map(|w| w.r));
            }
        }
    }
    let mut once_each = std::collections::HashSet::new();
    gone.retain(|r| once_each.insert(*r));
    let gone = d.top_level(&gone);
    if !gone.is_empty() {
        once(d, "Delete from Graph", |d| d.remove(&gone));
    }
}

/// Copies nodes, with what is inside their states and the wires between them.
pub fn duplicate(d: &mut Document, what: &[Ref]) -> Vec<Ref> {
    let copied = |d: &Document, r: Ref| is(d, r, NODE) && kind(d, r) != Kind::Output;
    let top: Vec<Ref> = what.iter().copied().filter(|r| copied(d, *r)).collect();
    let Some(graph) = top.first().and_then(|r| graph_of(d, *r)) else { return Vec::new() };
    let mut all = top.clone();
    let mut at = 0;
    while at < all.len() {
        if kind(d, all[at]) == Kind::Machine {
            for s in states(d, all[at]) {
                let inner = shown(d, Level::State(s));
                all.extend(inner.into_iter().filter(|n| !top.contains(n)));
            }
        }
        at += 1;
    }
    let Ok(bytes) = d.encode_local(&all, false) else { return Vec::new() };
    once(d, "Duplicate in Graph", |d| {
        let made = d.try_paste(&bytes, graph, "Duplicate in Graph").unwrap_or_default();
        // New Ids for the copied states, and their nodes into them.
        let mut ids = std::collections::HashMap::new();
        for state in made.iter().flat_map(|n| wires(d, *n)).collect::<Vec<_>>() {
            if let Some(old) = text(d, state, "Id") {
                let new = new_id(d, graph);
                set(d, "", state, &[("Id", Some(Variant::String(new.clone())))], None);
                ids.insert(old, new);
            }
        }
        for (n, node) in made.iter().enumerate() {
            if let Some(new) = text(d, *node, "In").and_then(|old| ids.get(&old).cloned()).filter(|_| n >= top.len()) {
                set(d, "", *node, &[("In", Some(Variant::String(new)))], None);
            }
            if let Some([x, y]) = place(d, *node, "Pos").filter(|_| n < top.len()) {
                set(d, "", *node, &[("Pos", Some(pos([x + 30.0, y + 30.0])))], None);
            }
            // (a pose goes to one place: the original's)
            for w in wires(d, *node) {
                if source(d, w).is_some_and(|from| !made.contains(&from)) {
                    cut_wire(d, w);
                }
            }
        }
        made[..top.len().min(made.len())].to_vec()
    })
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `text` with the name `old` replaced, where it stands on its own.
fn renamed(text: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().map(Some).chain([None]) {
        match c {
            Some(c) if is_word(c) => word.push(c),
            c => {
                out.push_str(if word == old { new } else { &word });
                word.clear();
                out.extend(c);
            }
        }
    }
    out
}

/// A name a formula can use.
pub fn param_name(d: &Document, graph: Ref, wanted: &str) -> Option<String> {
    let mut name: String = wanted.trim().chars().map(|c| if is_word(c) { c } else { '_' }).collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, 'P');
    }
    let taken: Vec<String> = params(d, graph).into_iter().map(|p| p.0).collect();
    let mut out = name.clone();
    let mut n = 2;
    while taken.contains(&out) {
        out = format!("{name}{n}");
        n += 1;
    }
    (out.len() < 60).then_some(out)
}

pub fn add_param(d: &mut Document, graph: Ref, wanted: &str, value: Param) -> Option<String> {
    let name = param_name(d, graph, wanted)?;
    set(d, "Add Parameter", graph, &[(&name, Some(value.variant()))], None);
    Some(name)
}

pub fn set_param(d: &mut Document, graph: Ref, name: &str, value: Param) {
    set(d, "Parameter", graph, &[(name, Some(value.variant()))], Some(&format!("param.{name}")));
}

/// Renames a parameter and what the graph's formulas call it.
pub fn rename_param(d: &mut Document, graph: Ref, old: &str, wanted: &str) -> Option<String> {
    if wanted.trim() == old {
        return None;
    }
    let value = params(d, graph).into_iter().find(|p| p.0 == old)?.1;
    let new = param_name(d, graph, wanted)?;
    once(d, "Rename Parameter", |d| {
        set(d, "Rename Parameter", graph, &[(old, None), (&new, Some(value.variant()))], None);
        for r in d.subtree(graph) {
            let Some(Variant::Attributes(a)) = d.prop(r, "Attributes").filter(|_| r != graph) else { continue };
            let changed: Vec<(String, Option<Variant>)> = a
                .iter()
                .filter(|(k, _)| matches!(k.as_str(), "Speed" | "Weight" | "X" | "Y" | "Selected" | "Condition" | "Duration"))
                .filter_map(|(k, v)| {
                    let s = string(v)?;
                    Some((k.clone(), renamed(&s, old, &new))).filter(|(_, to)| *to != s)
                })
                .map(|(k, to)| (k, Some(Variant::String(to))))
                .collect();
            if !changed.is_empty() {
                let values: Vec<(&str, Option<Variant>)> = changed.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                set(d, "Rename Parameter", r, &values, None);
            }
        }
    });
    Some(new)
}

pub fn remove_param(d: &mut Document, graph: Ref, name: &str) {
    set(d, "Delete Parameter", graph, &[(name, None)], None);
}

// --------------------------------------------------------------- new graphs

/// The graph that moves the players, or None for the usual animations.
pub fn use_for_players(d: &mut Document, graph: Option<Ref>) {
    let Some(starter) = d.find_child(d.dom.root_ref(), "StarterPlayer") else { return };
    once(d, "Player Animation Graph", |d| {
        let folder = default_scripts::character_settings(d).unwrap_or_else(|| {
            d.insert(starter, InstanceBuilder::new("Folder").with_name(default_scripts::CHARACTER_SETTINGS))
        });
        if let Some(old) = d.child_named(folder, default_scripts::CHARACTER_GRAPH) {
            d.remove(&[old]);
        }
        if let Some(graph) = graph {
            d.insert(folder, wire(default_scripts::CHARACTER_GRAPH, graph));
        }
    });
}

/// What a graph's address ends with.
pub fn new_guid() -> Option<String> {
    let mut guid = [0u8; 16];
    getrandom::getrandom(&mut guid).ok()?;
    Some(format!("{:032x}", u128::from_le_bytes(guid)))
}

/// Gives every graph an address of its own.
pub fn ensure_ids(dom: &mut WeakDom) {
    let mut used = std::collections::HashSet::new();
    let all: Vec<Ref> = dom.descendants().filter(|i| i.class == CLASS).map(|i| i.referent()).collect();
    for r in all {
        let Some(graph) = dom.get_by_ref_mut(r) else { continue };
        let mut a = match graph.properties.get(&ustr("Attributes")) {
            Some(Variant::Attributes(a)) => a.clone(),
            _ => Attributes::new(),
        };
        if a.get(ID).and_then(string).is_some_and(|id| !id.is_empty() && used.insert(id)) {
            continue;
        }
        let Some(id) = new_guid() else { continue };
        used.insert(id.clone());
        a.insert(ID.into(), Variant::String(id));
        graph.properties.insert(ustr("Attributes"), Variant::Attributes(a));
    }
}

fn insert_graph(d: &mut Document, wanted: &str) -> Option<(Ref, Ref)> {
    let storage = d.find_child(d.dom.root_ref(), "ReplicatedStorage")?;
    let folder = match d.child_named(storage, "Animations") {
        Some(f) => f,
        None => d.insert(storage, InstanceBuilder::new("Folder").with_name("Animations")),
    };
    let taken: Vec<String> = children(d, folder).into_iter().map(|c| name(d, c)).collect();
    let wanted = free_name(&taken, wanted);
    // (so that it plays by the same address wherever it goes)
    let guid = new_guid()?;
    let graph = d.insert(folder, InstanceBuilder::new(CLASS).with_name(wanted).with_property("Loop", true).with_property("Attributes", attributes(&[(ID, Variant::String(guid))])));
    let output = insert_node(d, graph, Kind::Output, None, [320.0, 0.0]);
    Some((graph, output))
}

/// A graph with nothing in it but its result.
pub fn new_empty(d: &mut Document) -> Option<Ref> {
    once(d, "New Animation Graph", |d| insert_graph(d, "Graph").map(|g| g.0))
}

fn clip_in(d: &mut Document, graph: Ref, state: Option<Ref>, clip: &str, at: [f32; 2]) -> Ref {
    let node = insert_node(d, graph, Kind::Clip, state, at);
    let once = character::clip(clip).is_some_and(|c| !c.loops);
    let mut values = vec![("AnimationId", Some(Variant::String(format!("{}{clip}", character::ANIMATIONS))))];
    if once {
        values.push(("PlayMode", Some(Variant::Float64(2.0))));
    }
    set(d, "", node, &values, None);
    d.rename(node, clip);
    node
}

/// Standing, walking, running, jumping, climbing, swimming, sitting and dying,
/// from the built-in animations: something to change into one's own.
pub fn new_player(d: &mut Document) -> Option<Ref> {
    once(d, "New Animation Graph", |d| {
        let (graph, output) = insert_graph(d, "Player Movement")?;
        for (name, value, _) in PLAYER_FACTS {
            if matches!(*name, "Speed" | "InAir" | "Up" | "Climbing" | "Swimming" | "Sitting" | "Dead") {
                set(d, "", graph, &[(name, Some(value.variant()))], None);
            }
        }
        let machine = insert_node(d, graph, Kind::Machine, None, [40.0, 0.0]);
        d.rename(machine, "Movement");
        connect(d, machine, &Into::Pin(output, "Pose".into()));

        let ground = insert_state(d, machine, "Ground", [0.0, 0.0]);
        remove(d, &shown(d, Level::State(ground)));
        let line = insert_node(d, graph, Kind::Line, Some(ground), [60.0, 0.0]);
        set(d, "", line, &[("X", Some(Variant::String("Speed".into())))], None);
        connect(d, line, &Into::State(ground));
        for (i, clip) in ["idle", "walk", "jog", "sprint"].into_iter().enumerate() {
            let node = clip_in(d, graph, Some(ground), clip, [-220.0, -150.0 + 100.0 * i as f32]);
            connect(d, node, &Into::New(line));
            let speed = character::clip(clip).map_or(0.0, |c| c.speed as f64);
            let wire = pins(d, line).into_iter().find(|p| p.from == Some(node)).and_then(|p| p.wire)?;
            set(d, "", wire, &[("Position", Some(Variant::Float64((speed * 10.0).round() / 10.0)))], None);
        }

        let state = |d: &mut Document, name: &str, clip: &str, at: [f32; 2]| {
            let state = insert_state(d, machine, name, at);
            remove(d, &shown(d, Level::State(state)));
            let node = clip_in(d, graph, Some(state), clip, [0.0, 0.0]);
            connect(d, node, &Into::State(state));
            state
        };
        let jump = state(d, "Jump", "jump-start", [190.0, -130.0]);
        let air = state(d, "Air", "jump-loop", [340.0, 0.0]);
        let land = state(d, "Land", "jump-land", [190.0, 130.0]);
        let climb = state(d, "Climb", "climb", [-190.0, -150.0]);
        for node in shown(d, Level::State(climb)) {
            set(d, "", node, &[("Speed", Some(Variant::String("Up / 5".into())))], None);
        }
        let swim = state(d, "Swim", "swim", [-190.0, -50.0]);
        let sit = state(d, "Sit", "sit", [-190.0, 50.0]);
        let dead = state(d, "Dead", "death", [-190.0, 150.0]);

        set(d, "", machine, &[(ANY, Some(pos([-360.0, 8.0])))], None);
        let way = |d: &mut Document, from: Option<Ref>, to: Ref, when: &str, fade: f64, more: &[(&str, Variant)]| {
            let r = insert_way(d, machine, from, to);
            let mut values = vec![("Duration", Some(Variant::Float64(fade)))];
            if !when.is_empty() {
                values.push(("Condition", Some(Variant::String(when.into()))));
            }
            values.extend(more.iter().map(|(k, v)| (*k, Some(v.clone()))));
            set(d, "", r, &values, None);
            r
        };
        let end = [("AtEnd", Variant::Bool(true))];
        way(d, Some(ground), jump, "InAir", 0.1, &[]);
        way(d, Some(jump), air, "", 0.15, &end);
        way(d, Some(jump), land, "not InAir", 0.08, &[]);
        way(d, Some(air), land, "not InAir", 0.08, &[]);
        way(d, Some(land), ground, "Speed > 1", 0.15, &[]);
        way(d, Some(land), ground, "", 0.15, &end);
        way(d, Some(land), jump, "InAir", 0.1, &[]);
        for (state, on) in [(climb, "Climbing"), (swim, "Swimming"), (sit, "Sitting")] {
            way(d, None, state, &format!("{on} and not Dead"), 0.2, &[]);
            way(d, Some(state), ground, &format!("not {on}"), 0.2, &[]);
        }
        let first = way(d, None, dead, "Dead", 0.1, &[]);
        d.set_props("", vec![(first, ustr("Priority"), Variant::Int32(10))], None);
        Some(graph)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place_with_graph() -> (Document, Ref) {
        let mut d = Document::new_place();
        d.ensure_services();
        let g = new_empty(&mut d).unwrap();
        (d, g)
    }

    #[test]
    fn nodes_connect_once_and_never_in_a_ring() {
        let (mut d, g) = place_with_graph();
        let level = Level::Graph(g);
        let output = nodes(&d, g)[0];
        let line = add_node(&mut d, level, Kind::Line, [0.0, 0.0]).unwrap();
        let a = add_node(&mut d, level, Kind::Clip, [0.0, 0.0]).unwrap();
        let b = add_node(&mut d, level, Kind::Speed, [0.0, 0.0]).unwrap();
        assert!(connect(&mut d, line, &Into::Pin(output, "Pose".into())));
        assert!(connect(&mut d, a, &Into::New(line)));
        assert!(connect(&mut d, b, &Into::New(line)));
        assert_eq!(pins(&d, line).iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(number(&d, pins(&d, line)[1].wire.unwrap(), "Position"), Some(8.0));
        assert!(!connect(&mut d, line, &Into::Pin(b, "Pose".into())), "a ring");
        // To another place: it leaves the one it was at.
        assert!(connect(&mut d, a, &Into::Pin(b, "Pose".into())));
        assert_eq!(pins(&d, line).len(), 1);
        let steps = d.undo_len();
        remove(&mut d, &[line]);
        assert_eq!(d.undo_len(), steps + 1);
        assert_eq!(pins(&d, output)[0].from, None);
        remove(&mut d, &[output]);
        assert!(d.exists(output), "the result stays");
        d.undo();
        assert_eq!(pins(&d, output)[0].from, Some(line));
    }

    #[test]
    fn states_hold_their_own_nodes_and_go_with_them() {
        let (mut d, g) = place_with_graph();
        let m = add_node(&mut d, Level::Graph(g), Kind::Machine, [0.0, 0.0]).unwrap();
        let start = states(&d, m)[0];
        let run = add_state(&mut d, m, "Start", [0.0, 0.0]);
        assert_eq!(name(&d, run), "Start 2");
        rename_state(&mut d, start, "Stand");
        assert_eq!(first_state(&d, m), Some(start));
        let inner = add_node(&mut d, Level::State(run), Kind::Machine, [0.0, 0.0]).unwrap();
        let deep = states(&d, inner)[0];
        assert_eq!(path(&d, Level::State(deep)), [Level::Graph(g), Level::Machine(m), Level::State(run), Level::Machine(inner), Level::State(deep)]);
        assert_eq!(shown(&d, Level::Graph(g)).len(), 2);
        assert_eq!(shown(&d, Level::State(run)).len(), 2);
        let there = add_way(&mut d, m, Some(start), run).unwrap();
        assert_eq!(add_way(&mut d, m, Some(start), run), Some(there));
        assert_eq!(add_way(&mut d, m, Some(run), run), None);
        assert_eq!(ways(&d, m), [Way { r: there, from: Some(start), to: run }]);
        remove(&mut d, &[run]);
        assert!(ways(&d, m).is_empty() && !d.exists(inner));
        assert_eq!(nodes(&d, g).len(), 3, "the result, the machine and what is in Stand");
        d.undo();
        assert_eq!(ways(&d, m).len(), 1);
        assert_eq!(shown(&d, Level::State(deep)).len(), 1);
    }

    #[test]
    fn a_copy_has_its_own_states_and_leaves_the_wires() {
        let (mut d, _) = place_with_graph();
        let g = new_player(&mut d).unwrap();
        let machine = shown(&d, Level::Graph(g)).into_iter().find(|n| kind(&d, *n) == Kind::Machine).unwrap();
        let (count, steps) = (nodes(&d, g).len(), d.undo_len());
        let copy = duplicate(&mut d, &[machine]);
        assert_eq!((copy.len(), d.undo_len()), (1, steps + 1));
        let copy = copy[0];
        assert_eq!(nodes(&d, g).len(), 2 * count - 1);
        assert_eq!((states(&d, copy).len(), ways(&d, copy).len()), (8, 14));
        for s in states(&d, copy) {
            assert!(inside(&d, source(&d, s).unwrap()) == Some(s) && !shown(&d, Level::State(s)).is_empty());
        }
        for s in states(&d, machine) {
            assert_eq!(inside(&d, source(&d, s).unwrap()), Some(s));
        }
        assert_eq!(shown(&d, Level::Graph(g)).len(), 3);
        let output = shown(&d, Level::Graph(g)).into_iter().find(|n| kind(&d, *n) == Kind::Output).unwrap();
        assert_eq!(pins(&d, output)[0].from, Some(machine));
    }

    #[test]
    fn renaming_a_parameter_renames_it_in_formulas() {
        let (mut d, g) = place_with_graph();
        assert_eq!(add_param(&mut d, g, "Run speed", Param::Number(2.0)).as_deref(), Some("Run_speed"));
        assert_eq!(add_param(&mut d, g, "Run speed", Param::Bool(true)).as_deref(), Some("Run_speed2"));
        let line = add_node(&mut d, Level::Graph(g), Kind::Line, [0.0, 0.0]).unwrap();
        set(&mut d, "", line, &[("X", Some(Variant::String("Run_speed / 2 + Run_speed2".into())))], None);
        rename_param(&mut d, g, "Run_speed", "Pace");
        assert_eq!(formula(&d, line, "X").unwrap(), "Pace / 2 + Run_speed2");
        assert_eq!(params(&d, g), [("Pace".to_string(), Param::Number(2.0)), ("Run_speed2".into(), Param::Bool(true))]);
        d.undo();
        assert_eq!(formula(&d, line, "X").unwrap(), "Run_speed / 2 + Run_speed2");
    }

    #[test]
    fn the_player_graph_is_whole_and_one_step_to_undo() {
        let mut d = Document::new_place();
        d.ensure_services();
        let steps = d.undo_len();
        let g = new_player(&mut d).unwrap();
        assert_eq!(d.undo_len(), steps + 1);
        let machine = shown(&d, Level::Graph(g)).into_iter().find(|n| kind(&d, *n) == Kind::Machine).unwrap();
        assert_eq!(states(&d, machine).len(), 8);
        assert_eq!(ways(&d, machine).len(), 14);
        for s in states(&d, machine) {
            assert!(source(&d, s).is_some(), "{}", name(&d, s));
        }
        use_for_players(&mut d, Some(g));
        assert_eq!(default_scripts::character_graph(&d), Some(g));
        use_for_players(&mut d, None);
        assert_eq!(default_scripts::character_graph(&d), None);
        // It comes back the same from a file.
        let bytes = d.encode_all(false).unwrap();
        let again = Document::from_place_bytes(&bytes, "again".into()).unwrap();
        let g = graphs(&again)[0];
        let machine = shown(&again, Level::Graph(g)).into_iter().find(|n| kind(&again, *n) == Kind::Machine).unwrap();
        assert_eq!((states(&again, machine).len(), ways(&again, machine).len()), (8, 14));
        assert!(text(&again, g, ID).is_some_and(|s| s.len() == 32));
        // Two of one address, or none: each its own when a game starts.
        let copy = d.encode_local(&[graphs(&d)[0]], false).unwrap();
        let storage = d.find_child(d.dom.root_ref(), "ReplicatedStorage").unwrap();
        d.try_paste(&copy, storage, "Paste").unwrap();
        let play = d.clone_for_play("play".into());
        let ids: Vec<_> = graphs(&play).into_iter().map(|g| text(&play, g, ID).unwrap()).collect();
        assert!(ids.len() == 2 && ids[0] != ids[1]);
    }
}
