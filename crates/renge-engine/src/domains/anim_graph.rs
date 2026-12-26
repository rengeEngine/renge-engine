//! ClipNode playback through SpeedNodes, binary compositors, blend spaces,
//! layers on part of the body, expressions, and state machines. The graph is a zero-length AnimationClip with its own
//! priority. Its input uses the normal sequence cache and pose sampler, with a
//! separate clock per input per track.

#[path = "anim_expr.rs"]
mod anim_expr;

use std::ops::Range;
use std::sync::Arc;

use anim_expr::{CompiledExpr, ExprType, ExprVal, ParamTable};
use super::{LEnumItem, Lua, Mat3, Quat, Rc, Seq, Table, Ustr, Value, Xform, me_ref, tracks, ustr};
use crate::anim_replicate::{GraphUpdates, MachineState, Parameter};
use renge_core::anim_graph as anim_graph_file;
use renge_core::mech::{GRAPH_FADES_MAX, GRAPH_FOLLOW_FADE, GRAPH_STATES_LIMIT};

const MAX_DEPTH: usize = 16;

enum NumericBinding {
    Const,
    Param(usize),
    Expr(CompiledExpr),
}

impl NumericBinding {
    fn eval(&self, params: &ParamTable) -> Option<f64> {
        match self {
            Self::Const => None,
            Self::Param(slot) => match params.get(*slot)? {
                ExprVal::Number(n) if n.is_finite() => Some(n),
                _ => None,
            },
            Self::Expr(expr) => expr.eval_number(params),
        }
    }
}

enum BoolBinding {
    Const,
    Param(usize),
    Expr(CompiledExpr),
}

impl BoolBinding {
    fn eval(&self, params: &ParamTable) -> Option<bool> {
        match self {
            Self::Const => None,
            Self::Param(slot) => match params.get(*slot)? {
                ExprVal::Bool(b) => Some(b),
                _ => None,
            },
            Self::Expr(expr) => expr.eval_bool(params),
        }
    }
}

fn parse_numeric(
    table: &Table,
    key: &str,
    default: f64,
    params: &ParamTable,
) -> (f64, NumericBinding) {
    let authored = table
        .raw_get::<Value>(key)
        .ok()
        .and_then(|v| number(&v))
        .unwrap_or(default);
    let authored_binding = table
        .raw_get::<String>(format!("{key}Binding"))
        .ok()
        .and_then(|name| {
            let (slot, ty) = params.slot(&name)?;
            (ty == ExprType::Number).then_some(NumericBinding::Param(slot))
        })
        .unwrap_or(NumericBinding::Const);
    if let Ok(expr_text) = table.raw_get::<String>(format!("{key}Expr")) {
        if let Some(compiled) = CompiledExpr::parse(&expr_text, params, ExprType::Number) {
            let val = compiled.eval_number(params).unwrap_or(authored);
            return (val, NumericBinding::Expr(compiled));
        }
    }
    (authored, authored_binding)
}

fn parse_bool(
    table: &Table,
    key: &str,
    default: bool,
    params: &ParamTable,
) -> (bool, BoolBinding) {
    let authored = match table.raw_get::<Value>(key) {
        Ok(Value::Boolean(b)) => b,
        _ => default,
    };
    let authored_binding = table
        .raw_get::<String>(format!("{key}Binding"))
        .ok()
        .and_then(|name| {
            let (slot, ty) = params.slot(&name)?;
            (ty == ExprType::Bool).then_some(BoolBinding::Param(slot))
        })
        .unwrap_or(BoolBinding::Const);
    if let Ok(expr_text) = table.raw_get::<String>(format!("{key}Expr")) {
        if let Some(compiled) = CompiledExpr::parse(&expr_text, params, ExprType::Bool) {
            let val = compiled.eval_bool(params).unwrap_or(authored);
            return (val, BoolBinding::Expr(compiled));
        }
    }
    (authored, authored_binding)
}

fn enum_or_int(value: &Value, default: i32) -> i32 {
    match value {
        Value::UserData(u) => u.borrow::<LEnumItem>().map(|e| e.value as i32).unwrap_or(default),
        v => number(v).map(|n| n as i32).unwrap_or(default),
    }
}

struct SpeedNode {
    binding: NumericBinding,
    scale: f32,
}

pub(super) struct GraphPlayback {
    pub graph_id: String,
    pub updates: GraphUpdates,
    params: ParamTable,
    root: Input,
    clips: Vec<ClipNode>,
    pending: usize,
    samples: Vec<Sample>,
    /// Has state machines or blend spaces: more than its clips' clocks moves.
    dynamic: bool,
    /// Another computer decides which states are on (`follow`).
    following: bool,
}

enum Input {
    Empty,
    Clip(usize),
    Mix(Box<Mix>),
    Blend(Box<Blend>),
    StateMachine(Box<StateMachine>),
}

struct Mix {
    first: Input,
    second: Input,
    second_first: bool,
    composition: Composition,
    binding: NumericBinding,
}

/// A blend space: poses at places on a line or a plane, and a point between
/// them that says how much of each there is.
struct Blend {
    inputs: Vec<BlendInput>,
    /// Where the point should be, and where it is on the way there.
    target: [f32; 2],
    at: [f32; 2],
    bindings: [NumericBinding; 2],
    /// Seconds the point takes to get most of the way.
    smoothing: f32,
    /// Looping clips take their steps together, however long each is.
    in_step: bool,
}

struct BlendInput {
    input: Input,
    place: [f32; 2],
    weight: f32,
    clip_range: Range<usize>,
}

struct StateMachine {
    entry: usize,
    states: Vec<SmState>,
    transitions: Vec<SmTransition>,
    active: usize,
    /// States still fading out, the oldest first: each fades into the next,
    /// and the last into `active`.
    fades: Vec<Fade>,
    /// Seconds in `active`.
    time: f32,
    /// Counts entered states, so that others see one entered again.
    entered: u8,
    /// A pose switch: starts at the pose its condition says, not at `entry`.
    settles: bool,
}

struct SmState {
    name: String,
    /// What the graph window knows it by.
    id: String,
    input: Input,
    clip_range: Range<usize>,
}

enum TransitionCondition {
    Const(bool),
    Param(usize),
    Expr(CompiledExpr),
}

impl TransitionCondition {
    fn eval(&self, params: &ParamTable) -> bool {
        match self {
            Self::Const(b) => *b,
            Self::Param(slot) => matches!(params.get(*slot), Some(ExprVal::Bool(true))),
            Self::Expr(expr) => expr.eval_bool(params).unwrap_or(false),
        }
    }
}

struct SmTransition {
    from: Option<usize>,
    to: usize,
    priority: i32,
    condition: Option<TransitionCondition>,
    duration: f32,
    duration_binding: NumericBinding,
    wait_finished: bool,
    /// Goes when what is left of the state's clips is as long as the fade.
    at_end: bool,
    /// Seconds the state has to have been on.
    after: f32,
    interruptible: i32,
    can_transition_to_self: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: usize,
    elapsed: f32,
    duration: f32,
    interruptible: i32,
}

impl Fade {
    fn share(&self) -> f32 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }
}

/// What a state machine or a blend space goes back to in a replay.
#[derive(Clone, Debug, PartialEq)]
enum NodeClock {
    Machine { active: usize, fades: Box<[Fade]>, time: f32, entered: u8 },
    Blend([f32; 2]),
}

/// A state that is on: what it is called, the share it has while it fades in,
/// and the state it comes from meanwhile.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveState {
    pub name: String,
    pub id: String,
    pub share: f32,
    pub from: Option<String>,
}

type Sample = (Option<usize>, Option<Composition>);

#[derive(Clone, Debug)]
pub(super) struct GraphClock {
    clips: Box<[ClipClock]>,
    nodes: Box<[NodeClock]>,
}

#[derive(Clone, Copy, Debug, Default)]
struct ClipClock {
    elapsed: f32,
    duration: f32,
    previous: f32,
    time: f32,
    reversed: bool,
    returning: bool,
    finished: bool,
}

struct ClipNode {
    pending: Option<String>,
    source: Option<Rc<Seq>>,
    clock: ClipClock,
    speed: f64,
    speed_binding: NumericBinding,
    speeds: Vec<SpeedNode>,
    reverse: bool,
    reverse_binding: BoolBinding,
    has_markers: bool,
    forward_markers: bool,
    play_mode: i32,
    trim: bool,
    trim_binding: BoolBinding,
    trim_start: f64,
    trim_start_binding: NumericBinding,
    trim_end: f64,
    trim_end_binding: NumericBinding,
}

// Keep the clip alive through callbacks that can replace or restart its track.
type MarkerFrames = Vec<(Rc<Seq>, usize)>;

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(i) => Some(*i as f64),
        Value::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

impl GraphPlayback {
    pub fn new(seq: &Seq, graph_id: &str) -> Option<Box<Self>> {
        let graph_table = seq.graph.as_ref()?;
        let params = graph_table
            .raw_get::<Table>("defaults")
            .map(|t| ParamTable::from_defaults(&t))
            .unwrap_or_default();
        let mut clips = Vec::new();
        let mut dynamic = false;
        let root = Input::parse(
            graph_table,
            &params,
            &mut clips,
            &mut dynamic,
            MAX_DEPTH,
        )?;
        if clips.is_empty() {
            return None;
        }
        let mut node = Box::new(Self {
            graph_id: graph_id.to_owned(),
            updates: GraphUpdates::default(),
            params,
            root,
            pending: clips.len(),
            samples: Vec::with_capacity(clips.len()),
            clips,
            dynamic,
            following: false,
        });
        node.compile();
        Some(node)
    }

    // Only weights and state machine transitions can change the sample program
    // or marker routing.
    fn compile(&mut self) {
        self.samples.clear();
        self.root.emit(&mut self.samples);
        self.root
            .route_markers(&mut self.clips, &mut [1.0; MAX_DEPTH], 0);
    }

    pub fn primary(&self) -> Option<(&Rc<Seq>, f64, f64)> {
        let mut input = &self.root;
        loop {
            match input {
                Input::Mix(mix) => input = &mix.first,
                Input::Blend(blend) => input = &blend.inputs[blend.leader()].input,
                Input::StateMachine(sm) => input = &sm.states.get(sm.active)?.input,
                Input::Clip(i) => {
                    let clip = &self.clips[*i];
                    return Some((
                        clip.source.as_ref()?,
                        clip.clock.previous as f64,
                        clip.clock.time as f64,
                    ));
                }
                Input::Empty => return None,
            }
        }
    }

    pub fn pending_inputs(&self) -> Option<Vec<(usize, String)>> {
        (self.pending != 0).then(|| {
            self.clips
                .iter()
                .enumerate()
                .filter_map(|(index, clip)| Some((index, clip.pending.clone()?)))
                .collect()
        })
    }

    pub fn attach(&mut self, index: usize, id: &str, source: Option<Rc<Seq>>, time: f64) {
        let Some(input) = self.clips.get_mut(index) else { return };
        if input.pending.as_deref() == Some(id) {
            self.pending -= 1;
            input.pending = None;
            input.attach(source.filter(|s| s.graph.is_none()), time);
        }
    }

    pub fn seek(&mut self, time: f64) {
        if self.dynamic {
            self.root.seek(time, &self.params, &mut self.clips, self.following);
            self.compile();
        } else {
            for clip in &mut self.clips {
                clip.seek(time);
            }
        }
    }

    // Studio dispatches the same dt to both connected inputs.
    pub fn advance(&mut self, dt: f64, mut markers: Option<&mut MarkerFrames>) {
        if self.dynamic {
            let dirty = self
                .root
                .advance(dt, &self.params, &mut self.clips, true, self.following, &mut markers);
            if dirty {
                self.compile();
            }
        } else {
            for clip in &mut self.clips {
                let events = markers.as_deref_mut().filter(|_| clip.forward_markers);
                clip.advance(dt, events);
            }
        }
    }

    pub fn clock(&self) -> GraphClock {
        let mut nodes = Vec::new();
        if self.dynamic {
            self.root.save_nodes(&mut nodes);
        }
        GraphClock {
            clips: self.clips.iter().map(|clip| clip.clock).collect(),
            nodes: nodes.into_boxed_slice(),
        }
    }

    pub fn rewind(&mut self, clock: &GraphClock) {
        for (clip, saved) in self.clips.iter_mut().zip(&clock.clips) {
            clip.clock = *saved;
        }
        if self.dynamic && !clock.nodes.is_empty() {
            self.root.restore_nodes(&mut clock.nodes.iter());
            self.compile();
        }
    }

    /// Which state each machine is in, for other players.
    pub fn machine_states(&self) -> Vec<MachineState> {
        let mut out = Vec::new();
        if self.dynamic {
            self.root.machine_states(&mut out);
        }
        out.truncate(GRAPH_STATES_LIMIT);
        out
    }

    /// Goes to the states another computer is in, and leaves changing them to
    /// it from here on.
    pub fn follow(&mut self, states: &[MachineState]) {
        let first = !std::mem::replace(&mut self.following, true);
        self.root.follow(&mut states.iter(), first, &self.params, &mut self.clips);
        self.compile();
    }

    /// The states that are on, outermost machine first.
    pub fn active_states(&self) -> Vec<ActiveState> {
        let mut out = Vec::new();
        self.root.active_states(&mut out);
        out
    }

    pub fn samples(
        &self,
        empty: &Rc<Seq>,
        mut push: impl FnMut(&Rc<Seq>, f64, Option<Composition>),
    ) {
        for (index, op) in &self.samples {
            let op = op.clone();
            let input = index.map(|i| &self.clips[i]);
            if let Some(ClipNode {
                source: Some(seq),
                clock,
                ..
            }) = input
            {
                push(seq, clock.time as f64, op);
            } else {
                // A missing clip or an operator has no channels of its
                // own. Reuse the enclosing graph's empty channel maps.
                push(empty, 0.0, op);
            }
        }
    }

    fn set_parameter(&mut self, name: &str, value: &Value) {
        if !self.params.set(name, value) {
            return;
        }
        if self
            .root
            .refresh_parameters(&self.params, &mut self.clips)
        {
            self.compile();
        }
    }
}

impl Input {
    // The Luau loader validates the connected tree before publishing
    // its immutable paths. Flatten its clocks in update order.
    fn parse(
        path: &Table,
        params: &ParamTable,
        clips: &mut Vec<ClipNode>,
        dynamic: &mut bool,
        remaining: usize,
    ) -> Option<Self> {
        if let Ok(kind) = path.raw_get::<String>("kind") {
            let remaining = remaining.checked_sub(1)?;
            if kind == "StateMachineNode" {
                *dynamic = true;
                return StateMachine::parse(path, params, clips, dynamic, remaining)
                    .map(|sm| Self::StateMachine(Box::new(sm)));
            }
            if kind == "BlendNode" {
                *dynamic = true;
                return Blend::parse(path, params, clips, dynamic, remaining)
                    .map(|blend| Self::Blend(Box::new(blend)));
            }
            let kind = match kind.as_str() {
                "OverNode" => Operation::Over,
                "AddNode" => Operation::Add,
                "SubtractNode" => Operation::Subtract,
                _ => return None,
            };
            // Visit in connection order for marker dispatch. Pose
            // collection still reads the two operands by pin name.
            let second_first = path.raw_get::<bool>("secondFirst").unwrap_or(false);
            let (first, second) = if second_first {
                let second_tbl: Table = path.raw_get("second").ok()?;
                let first_tbl: Table = path.raw_get("first").ok()?;
                let second =
                    Self::parse(&second_tbl, params, clips, dynamic, remaining)?;
                let first =
                    Self::parse(&first_tbl, params, clips, dynamic, remaining)?;
                (first, second)
            } else {
                let first_tbl: Table = path.raw_get("first").ok()?;
                let second_tbl: Table = path.raw_get("second").ok()?;
                let first =
                    Self::parse(&first_tbl, params, clips, dynamic, remaining)?;
                let second =
                    Self::parse(&second_tbl, params, clips, dynamic, remaining)?;
                (first, second)
            };
            let nested = !matches!(first, Input::Clip(_) | Input::Empty)
                || !matches!(second, Input::Clip(_) | Input::Empty);
            let (weight_val, binding) = parse_numeric(path, "Weight", 1.0, params);
            let weight = finite_f32(weight_val).unwrap_or(1.0);
            return Some(Self::Mix(Box::new(Mix {
                first,
                second,
                second_first,
                composition: Composition { kind, weight, nested, bones: bones_of(path) },
                binding,
            })));
        }
        let Some(clip) = ClipNode::new(path, params) else {
            return Some(Self::Empty);
        };
        let index = clips.len();
        clips.push(clip);
        Some(Self::Clip(index))
    }

    fn clip(&self) -> Option<usize> {
        match self {
            Self::Clip(index) => Some(*index),
            _ => None,
        }
    }

    // Compile prefix operations. A pair of leaves stores its operation
    // on the first leaf, keeping the common case at two scratch slots.
    fn emit(&self, out: &mut Vec<Sample>) {
        match self {
            Self::Empty | Self::Clip(_) => {
                out.push((self.clip(), None));
            }
            Self::Mix(mix) => {
                let op = mix.composition.clone();
                if op.weight == 0.0 || matches!(mix.second, Self::Empty) {
                    mix.first.emit(out);
                } else if op.nested {
                    out.push((None, Some(op)));
                    mix.first.emit(out);
                    mix.second.emit(out);
                } else {
                    out.push((mix.first.clip(), Some(op)));
                    out.push((mix.second.clip(), None));
                }
            }
            Self::Blend(blend) => blend.emit(out),
            Self::StateMachine(sm) => sm.emit(out),
        }
    }

    // Studio applies each parent's event transform from the child
    // up. Only the second input of Over scales the event.
    fn route_markers(
        &self,
        clips: &mut [ClipNode],
        weights: &mut [f32; MAX_DEPTH],
        count: usize,
    ) {
        match self {
            Self::Empty => {}
            Self::Clip(i) => {
                let mut weight = 1.0;
                for scale in weights[..count].iter().rev() {
                    weight *= scale;
                    if weight <= 0.0 {
                        break;
                    }
                }
                clips[*i].forward_markers = weight > 0.0;
            }
            Self::Mix(mix) => {
                mix.first.route_markers(clips, weights, count);
                let over = matches!(mix.composition.kind, Operation::Over);
                if over && count < MAX_DEPTH {
                    weights[count] = mix.composition.weight;
                }
                mix.second
                    .route_markers(clips, weights, count + usize::from(over && count < MAX_DEPTH));
            }
            // Footsteps come from the clip there is most of.
            Self::Blend(blend) => {
                let leader = blend.leader();
                for (i, input) in blend.inputs.iter().enumerate() {
                    if i == leader {
                        input.input.route_markers(clips, weights, count);
                    } else {
                        for c in input.clip_range.clone() {
                            clips[c].forward_markers = false;
                        }
                    }
                }
            }
            Self::StateMachine(sm) => {
                for (idx, state) in sm.states.iter().enumerate() {
                    if sm.is_on(idx) {
                        state.input.route_markers(clips, weights, count);
                    } else {
                        for c in state.clip_range.clone() {
                            clips[c].forward_markers = false;
                        }
                    }
                }
            }
        }
    }

    fn refresh_parameters(&mut self, params: &ParamTable, clips: &mut [ClipNode]) -> bool {
        match self {
            Self::Empty => false,
            Self::Clip(i) => {
                clips[*i].refresh_parameters(params);
                false
            }
            Self::Mix(mix) => {
                let mut changed = false;
                if let Some(w) = mix.binding.eval(params).and_then(finite_f32) {
                    changed = w != mix.composition.weight;
                    mix.composition.weight = w;
                }
                changed |= mix.first.refresh_parameters(params, clips);
                changed |= mix.second.refresh_parameters(params, clips);
                changed
            }
            Self::Blend(blend) => {
                for (to, binding) in blend.target.iter_mut().zip(&blend.bindings) {
                    if let Some(v) = binding.eval(params).and_then(finite_f32) {
                        *to = v;
                    }
                }
                // (with smoothing, `advance` takes the point there)
                let mut changed = blend.smoothing <= 0.0 && blend.at != blend.target;
                if changed {
                    blend.at = blend.target;
                    blend.weigh();
                }
                for input in &mut blend.inputs {
                    changed |= input.input.refresh_parameters(params, clips);
                }
                changed
            }
            Self::StateMachine(sm) => {
                for tr in &mut sm.transitions {
                    if let Some(d) = tr.duration_binding.eval(params).and_then(finite_f32) {
                        tr.duration = d.max(0.0);
                    }
                }
                let mut changed = false;
                for state in &mut sm.states {
                    changed |= state.input.refresh_parameters(params, clips);
                }
                changed
            }
        }
    }

    fn reset(&mut self, params: &ParamTable, clips: &mut [ClipNode]) {
        match self {
            Self::Empty => {}
            Self::Clip(i) => clips[*i].seek(0.0),
            Self::Mix(mix) => {
                mix.first.reset(params, clips);
                mix.second.reset(params, clips);
            }
            Self::Blend(blend) => {
                blend.at = blend.target;
                blend.weigh();
                for input in &mut blend.inputs {
                    input.input.reset(params, clips);
                }
            }
            Self::StateMachine(sm) => sm.reset(params, clips),
        }
    }

    fn seek(&mut self, time: f64, params: &ParamTable, clips: &mut [ClipNode], following: bool) {
        match self {
            Self::Empty => {}
            Self::Clip(i) => clips[*i].seek(time),
            Self::Mix(mix) => {
                mix.first.seek(time, params, clips, following);
                mix.second.seek(time, params, clips, following);
            }
            Self::Blend(blend) => {
                blend.at = blend.target;
                blend.weigh();
                if !blend.in_step {
                    for input in &mut blend.inputs {
                        input.input.seek(time, params, clips, following);
                    }
                    return;
                }
                for input in &mut blend.inputs {
                    input.input.seek(0.0, params, clips, following);
                }
                blend.advance(time, params, clips, false, following, &mut None);
                blend.settle(clips);
            }
            Self::StateMachine(sm) => {
                // (one that follows stays in the state it was told)
                if following {
                    sm.fades.clear();
                    sm.states[sm.active].input.seek(time, params, clips, following);
                    return;
                }
                sm.reset(params, clips);
                if time != 0.0 {
                    sm.advance(time, params, clips, false, following, &mut None);
                    for state in &sm.states {
                        for i in state.clip_range.clone() {
                            clips[i].clock.previous = clips[i].clock.time;
                        }
                    }
                }
            }
        }
    }

    fn advance(
        &mut self,
        dt: f64,
        params: &ParamTable,
        clips: &mut [ClipNode],
        forward_markers: bool,
        following: bool,
        markers: &mut Option<&mut MarkerFrames>,
    ) -> bool {
        match self {
            Self::Empty => false,
            Self::Clip(i) => {
                let events = markers.as_deref_mut().filter(|_| forward_markers);
                clips[*i].advance(dt, events);
                false
            }
            Self::Mix(mix) => {
                let second_fwd = forward_markers
                    && (!matches!(mix.composition.kind, Operation::Over)
                        || mix.composition.weight > 0.0);
                if mix.second_first {
                    let a = mix.second.advance(dt, params, clips, second_fwd, following, markers);
                    let b = mix.first.advance(dt, params, clips, forward_markers, following, markers);
                    a || b
                } else {
                    let a = mix.first.advance(dt, params, clips, forward_markers, following, markers);
                    let b = mix.second.advance(dt, params, clips, second_fwd, following, markers);
                    a || b
                }
            }
            Self::Blend(blend) => blend.advance(dt, params, clips, forward_markers, following, markers),
            Self::StateMachine(sm) => sm.advance(dt, params, clips, forward_markers, following, markers),
        }
    }

    fn save_nodes(&self, out: &mut Vec<NodeClock>) {
        match self {
            Self::Empty | Self::Clip(_) => {}
            Self::Mix(mix) => {
                mix.first.save_nodes(out);
                mix.second.save_nodes(out);
            }
            Self::Blend(blend) => {
                out.push(NodeClock::Blend(blend.at));
                for input in &blend.inputs {
                    input.input.save_nodes(out);
                }
            }
            Self::StateMachine(sm) => {
                out.push(NodeClock::Machine {
                    active: sm.active,
                    fades: sm.fades.as_slice().into(),
                    time: sm.time,
                    entered: sm.entered,
                });
                for state in &sm.states {
                    state.input.save_nodes(out);
                }
            }
        }
    }

    fn restore_nodes(&mut self, saved: &mut std::slice::Iter<'_, NodeClock>) {
        match self {
            Self::Empty | Self::Clip(_) => {}
            Self::Mix(mix) => {
                mix.first.restore_nodes(saved);
                mix.second.restore_nodes(saved);
            }
            Self::Blend(blend) => {
                if let Some(NodeClock::Blend(at)) = saved.next() {
                    blend.at = *at;
                    blend.weigh();
                }
                for input in &mut blend.inputs {
                    input.input.restore_nodes(saved);
                }
            }
            Self::StateMachine(sm) => {
                if let Some(NodeClock::Machine { active, fades, time, entered }) = saved.next() {
                    sm.active = (*active).min(sm.states.len().saturating_sub(1));
                    sm.fades = fades.to_vec();
                    sm.time = *time;
                    sm.entered = *entered;
                }
                for state in &mut sm.states {
                    state.input.restore_nodes(saved);
                }
            }
        }
    }

    fn machine_states(&self, out: &mut Vec<MachineState>) {
        match self {
            Self::Empty | Self::Clip(_) => {}
            Self::Mix(mix) => {
                mix.first.machine_states(out);
                mix.second.machine_states(out);
            }
            Self::Blend(blend) => blend.inputs.iter().for_each(|i| i.input.machine_states(out)),
            Self::StateMachine(sm) => {
                out.push(MachineState(sm.active.min(255) as u8, sm.entered));
                sm.states.iter().for_each(|s| s.input.machine_states(out));
            }
        }
    }

    fn follow(
        &mut self,
        states: &mut std::slice::Iter<'_, MachineState>,
        first: bool,
        params: &ParamTable,
        clips: &mut [ClipNode],
    ) {
        match self {
            Self::Empty | Self::Clip(_) => {}
            Self::Mix(mix) => {
                mix.first.follow(states, first, params, clips);
                mix.second.follow(states, first, params, clips);
            }
            Self::Blend(blend) => {
                for input in &mut blend.inputs {
                    input.input.follow(states, first, params, clips);
                }
            }
            Self::StateMachine(sm) => {
                if let Some(&MachineState(active, entered)) = states.next() {
                    sm.follow(active as usize, entered, first, params, clips);
                }
                for state in &mut sm.states {
                    state.input.follow(states, first, params, clips);
                }
            }
        }
    }

    fn active_states(&self, out: &mut Vec<ActiveState>) {
        match self {
            Self::Empty | Self::Clip(_) => {}
            Self::Mix(mix) => {
                mix.first.active_states(out);
                mix.second.active_states(out);
            }
            Self::Blend(blend) => blend.inputs.iter().for_each(|i| i.input.active_states(out)),
            Self::StateMachine(sm) => {
                let state = &sm.states[sm.active];
                out.push(ActiveState {
                    name: state.name.clone(),
                    id: state.id.clone(),
                    share: sm.fades.last().map_or(1.0, Fade::share),
                    from: sm.fades.last().map(|f| sm.states[f.from].id.clone()),
                });
                state.input.active_states(out);
            }
        }
    }
}

/// The bones a layer moves, with everything below them.
fn bones_of(path: &Table) -> Option<Arc<[Ustr]>> {
    let names: String = path.raw_get("Bones").ok()?;
    let bones: Vec<Ustr> = names.split(',').map(str::trim).filter(|n| !n.is_empty()).map(ustr).collect();
    (!bones.is_empty()).then(|| bones.into())
}

impl Blend {
    fn parse(
        path: &Table,
        params: &ParamTable,
        clips: &mut Vec<ClipNode>,
        dynamic: &mut bool,
        remaining: usize,
    ) -> Option<Self> {
        let mut inputs = Vec::new();
        for entry in path.raw_get::<Table>("inputs").ok()?.sequence_values::<Table>() {
            let entry = entry.ok()?;
            let place = |key: &str| {
                let v = entry.raw_get::<Value>(key).ok();
                v.as_ref().and_then(number).and_then(finite_f32).unwrap_or(0.0)
            };
            let place = [place("x"), place("y")];
            let start = clips.len();
            let input = Input::parse(&entry.raw_get("input").ok()?, params, clips, dynamic, remaining)?;
            inputs.push(BlendInput { input, place, weight: 0.0, clip_range: start..clips.len() });
        }
        if inputs.is_empty() {
            return None;
        }
        let (x, bind_x) = parse_numeric(path, "X", 0.0, params);
        let (y, bind_y) = parse_numeric(path, "Y", 0.0, params);
        let target = [finite_f32(x).unwrap_or(0.0), finite_f32(y).unwrap_or(0.0)];
        let smoothing = path.raw_get::<Value>("Smoothing").ok();
        let smoothing = smoothing.as_ref().and_then(number).and_then(finite_f32).unwrap_or(0.0).max(0.0);
        let in_step = path.raw_get::<Value>("InStep").ok().and_then(|v| v.as_boolean()).unwrap_or(true);
        let mut blend = Self { inputs, target, at: target, bindings: [bind_x, bind_y], smoothing, in_step };
        blend.weigh();
        Some(blend)
    }

    /// How much of each there is at `at`. A pose counts fully where it is and
    /// not at all from the next one on, in every direction; between two on a
    /// line that is a plain mix of both.
    fn weigh(&mut self) {
        let p = self.at;
        let places: Vec<[f32; 2]> = self.inputs.iter().map(|i| i.place).collect();
        let mut sum = 0.0;
        for (i, input) in self.inputs.iter_mut().enumerate() {
            let a = places[i];
            let mut w = 1.0f32;
            for (j, b) in places.iter().enumerate() {
                let to = [b[0] - a[0], b[1] - a[1]];
                let far = to[0] * to[0] + to[1] * to[1];
                if far > 0.0 {
                    let along = (p[0] - a[0]) * to[0] + (p[1] - a[1]) * to[1];
                    w = w.min(1.0 - along / far);
                } else if j < i {
                    // Two in one place: the first counts.
                    w = 0.0;
                }
            }
            input.weight = w.clamp(0.0, 1.0);
            sum += input.weight;
        }
        if sum > 0.0 {
            self.inputs.iter_mut().for_each(|i| i.weight /= sum);
        } else {
            self.inputs[0].weight = 1.0;
        }
    }

    fn leader(&self) -> usize {
        let mut best = 0;
        for (i, input) in self.inputs.iter().enumerate() {
            if input.weight > self.inputs[best].weight {
                best = i;
            }
        }
        best
    }

    /// A clip that keeps step: which one, and how long one round of it takes.
    fn round(input: &BlendInput, clips: &[ClipNode]) -> Option<(usize, f32)> {
        let i = input.input.clip()?;
        clips[i].round().map(|seconds| (i, seconds))
    }

    fn settle(&self, clips: &mut [ClipNode]) {
        for input in &self.inputs {
            for i in input.clip_range.clone() {
                clips[i].clock.previous = clips[i].clock.time;
            }
        }
    }

    fn advance(
        &mut self,
        dt: f64,
        params: &ParamTable,
        clips: &mut [ClipNode],
        forward_markers: bool,
        following: bool,
        markers: &mut Option<&mut MarkerFrames>,
    ) -> bool {
        let mut dirty = false;
        if self.at != self.target {
            let far = (self.target[0] - self.at[0]).abs().max((self.target[1] - self.at[1]).abs());
            let share = if self.smoothing > 0.0 { 1.0 - (-dt.abs() as f32 / self.smoothing).exp() } else { 1.0 };
            for (at, to) in self.at.iter_mut().zip(self.target) {
                *at += (to - *at) * share;
            }
            if far * (1.0 - share) < 1e-3 {
                self.at = self.target;
            }
            self.weigh();
            dirty = true;
        }
        let leader = self.leader();
        // One round of steps lasts as long as the clips' own rounds, mixed.
        let mut rounds = 0.0;
        let mut shares = 0.0;
        let mut lead: Option<(f32, f32)> = None;
        if self.in_step {
            for input in &self.inputs {
                let Some((i, seconds)) = Self::round(input, clips) else { continue };
                rounds += seconds * input.weight;
                shares += input.weight;
                if lead.is_none_or(|(_, w)| input.weight > w) {
                    lead = Some((clips[i].phase(), input.weight));
                }
            }
        }
        for (n, input) in self.inputs.iter_mut().enumerate() {
            let mut dt = dt;
            if let (Some((phase, _)), true, Some((i, seconds))) = (lead, rounds > 0.0, Self::round(input, clips)) {
                clips[i].join(phase);
                dt *= (seconds * shares / rounds) as f64;
            }
            dirty |= input.input.advance(dt, params, clips, forward_markers && n == leader, following, markers);
        }
        dirty
    }

    // One after the other laid over what is there so far, each with its share
    // of the sum up to it.
    fn emit(&self, out: &mut Vec<Sample>) {
        let on: Vec<&BlendInput> = self.inputs.iter().filter(|i| i.weight > 1e-4).collect();
        let mut sum = on[0].weight;
        let shares: Vec<f32> = on[1..]
            .iter()
            .map(|i| {
                sum += i.weight;
                i.weight / sum
            })
            .collect();
        for &weight in shares.iter().rev() {
            out.push((None, Some(Composition::over(weight))));
        }
        for input in on {
            input.input.emit(out);
        }
    }
}

impl StateMachine {
    fn parse(
        path: &Table,
        params: &ParamTable,
        clips: &mut Vec<ClipNode>,
        dynamic: &mut bool,
        remaining: usize,
    ) -> Option<Self> {
        let states_tbl: Table = path.raw_get("states").ok()?;
        let mut states = Vec::new();
        for entry in states_tbl.sequence_values::<Table>() {
            let entry = entry.ok()?;
            let name = entry.raw_get::<String>("name").unwrap_or_default();
            let input_tbl: Table = entry.raw_get("input").ok()?;
            let start = clips.len();
            let input = Input::parse(&input_tbl, params, clips, dynamic, remaining)?;
            let end = clips.len();
            let id = entry.raw_get::<String>("id").unwrap_or_default();
            states.push(SmState {
                name,
                id,
                input,
                clip_range: start..end,
            });
        }
        if states.is_empty() {
            return None;
        }
        let entry = path
            .raw_get::<usize>("entry")
            .ok()
            .and_then(|idx| idx.checked_sub(1))
            .filter(|&idx| idx < states.len())
            .unwrap_or(0);

        let mut transitions = Vec::new();
        if let Ok(trans_tbl) = path.raw_get::<Table>("transitions") {
            for (order, tr_entry) in trans_tbl.sequence_values::<Table>().enumerate() {
                let tr = tr_entry.ok()?;
                let to = match tr.raw_get::<usize>("to").ok().and_then(|i| i.checked_sub(1)) {
                    Some(i) if i < states.len() => i,
                    _ => continue,
                };
                let from = match tr.raw_get::<Value>("from").ok() {
                    Some(Value::Nil) | None => None,
                    Some(v) => match number(&v).and_then(|n| (n as usize).checked_sub(1)) {
                        Some(i) if i < states.len() => Some(i),
                        _ => continue,
                    },
                };
                let priority = tr
                    .raw_get::<Value>("priority")
                    .ok()
                    .and_then(|v| number(&v))
                    .map(|n| n as i32)
                    .unwrap_or(0);
                let (dur_val, duration_binding) = parse_numeric(&tr, "Duration", 0.0, params);
                let duration = finite_f32(dur_val).unwrap_or(0.0).max(0.0);
                let wait_finished = tr
                    .raw_get::<Value>("TransitionWhen")
                    .ok()
                    .is_some_and(|v| enum_or_int(&v, 1) == 0);
                let interruptible = tr
                    .raw_get::<Value>("Interruptible")
                    .ok()
                    .map(|v| enum_or_int(&v, 0))
                    .unwrap_or(0);
                let at_end = matches!(tr.raw_get::<Value>("AtEnd"), Ok(Value::Boolean(true)));
                let after = tr.raw_get::<Value>("After").ok();
                let after = after.as_ref().and_then(number).and_then(finite_f32).unwrap_or(0.0);
                let can_transition_to_self =
                    matches!(tr.raw_get::<Value>("CanTransitionToSelf"), Ok(Value::Boolean(true)));

                let condition = parse_transition_condition(&tr, params);
                transitions.push((
                    order,
                    SmTransition {
                        from,
                        to,
                        priority,
                        condition,
                        duration,
                        duration_binding,
                        wait_finished,
                        at_end,
                        after,
                        interruptible,
                        can_transition_to_self,
                    },
                ));
            }
        }
        // Higher Priority first; ties broken by authored order.
        transitions.sort_by(|(ord_a, a), (ord_b, b)| {
            b.priority.cmp(&a.priority).then_with(|| ord_a.cmp(ord_b))
        });
        let transitions = transitions.into_iter().map(|(_, tr)| tr).collect();

        Some(Self {
            entry,
            states,
            transitions,
            active: entry,
            fades: Vec::new(),
            time: 0.0,
            entered: 0,
            settles: matches!(path.raw_get::<Value>("settles"), Ok(Value::Boolean(true))),
        })
    }

    /// On screen: the active state and those fading out.
    fn is_on(&self, state: usize) -> bool {
        state == self.active || self.fades.iter().any(|f| f.from == state)
    }

    fn reset(&mut self, params: &ParamTable, clips: &mut [ClipNode]) {
        self.active = self.entry;
        self.fades.clear();
        self.time = 0.0;
        self.entered = self.entered.wrapping_add(1);
        for state in &mut self.states {
            state.input.reset(params, clips);
        }
        if self.settles {
            if let Some(i) = self.find_transition(params, clips, false) {
                self.active = self.transitions[i].to;
            }
        }
    }

    /// Goes where another computer's copy of this machine is.
    fn follow(&mut self, active: usize, entered: u8, first: bool, params: &ParamTable, clips: &mut [ClipNode]) {
        if active >= self.states.len() || (!first && entered == self.entered && active == self.active) {
            return;
        }
        if first {
            if active != self.active {
                self.states[active].input.reset(params, clips);
                self.time = 0.0;
            }
            self.active = active;
            self.fades.clear();
        } else {
            let way = self
                .transitions
                .iter()
                .find(|t| t.to == active && t.from == Some(self.active))
                .or_else(|| self.transitions.iter().find(|t| t.to == active && t.from.is_none()));
            let seconds = way.map_or(GRAPH_FOLLOW_FADE, |t| t.duration);
            self.enter(active, seconds, 0, params, clips);
        }
        self.entered = entered;
    }

    /// Whether what is left of a state's clips is no longer than `seconds`.
    fn nearly_over(&self, state: usize, seconds: f32, clips: &[ClipNode]) -> bool {
        let range = self.states[state].clip_range.clone();
        !range.is_empty() && range.into_iter().all(|i| clips[i].left().is_some_and(|left| left <= seconds))
    }

    fn state_finished(&self, state_idx: usize, clips: &[ClipNode]) -> bool {
        let Some(state) = self.states.get(state_idx) else { return false };
        if state.clip_range.is_empty() {
            return false;
        }
        state.clip_range.clone().all(|i| {
            let clip = &clips[i];
            clip.clock.finished
                || (clip.play_mode == 2
                    && clip.clock.duration > 0.0
                    && clip.clock.elapsed >= clip.clock.duration)
        })
    }

    fn find_transition(
        &self,
        params: &ParamTable,
        clips: &[ClipNode],
        only_finished: bool,
    ) -> Option<usize> {
        for (idx, tr) in self.transitions.iter().enumerate() {
            if only_finished && !tr.wait_finished {
                continue;
            }
            if tr.from.is_some_and(|f| f != self.active) {
                continue;
            }
            if tr.from.is_none() && tr.to == self.active && !tr.can_transition_to_self {
                continue;
            }
            if self.time < tr.after || (tr.at_end && !self.nearly_over(self.active, tr.duration, clips)) {
                continue;
            }
            if tr.wait_finished && !self.state_finished(self.active, clips) {
                continue;
            }
            let cond_ok = match &tr.condition {
                Some(cond) => cond.eval(params),
                None => tr.wait_finished || tr.at_end || tr.after > 0.0,
            };
            if cond_ok {
                return Some(idx);
            }
        }
        None
    }

    fn trigger_transition(&mut self, tr_idx: usize, params: &ParamTable, clips: &mut [ClipNode]) {
        let tr = &self.transitions[tr_idx];
        self.enter(tr.to, tr.duration, tr.interruptible, params, clips);
    }

    fn enter(&mut self, to: usize, seconds: f32, interruptible: i32, params: &ParamTable, clips: &mut [ClipNode]) {
        // Back into a state that is still fading out: it carries on, since
        // starting it again would show.
        if to == self.active || !self.is_on(to) || seconds <= 0.0 {
            self.states[to].input.reset(params, clips);
        }
        if to == self.active || seconds <= 0.0 {
            self.fades.clear();
        } else {
            if self.fades.len() == GRAPH_FADES_MAX {
                self.fades.remove(0);
            }
            self.fades.push(Fade { from: self.active, elapsed: 0.0, duration: seconds, interruptible });
        }
        self.active = to;
        self.time = 0.0;
        self.entered = self.entered.wrapping_add(1);
    }

    fn advance(
        &mut self,
        dt: f64,
        params: &ParamTable,
        clips: &mut [ClipNode],
        forward_markers: bool,
        following: bool,
        markers: &mut Option<&mut MarkerFrames>,
    ) -> bool {
        let mut dirty = false;
        if !following && self.fades.last().is_none_or(|f| f.interruptible == 0) {
            if let Some(tr_idx) = self.find_transition(params, clips, false) {
                self.trigger_transition(tr_idx, params, clips);
                dirty = true;
            }
        }
        self.time += dt.abs() as f32;

        if !self.fades.is_empty() {
            // Oldest first, each state once, then the active one.
            for i in 0..self.fades.len() {
                let from = self.fades[i].from;
                if from == self.active || self.fades[..i].iter().any(|f| f.from == from) {
                    continue;
                }
                let _ = self.states[from]
                    .input
                    .advance(dt, params, clips, forward_markers, following, markers);
            }
            let _ = self.states[self.active]
                .input
                .advance(dt, params, clips, forward_markers, following, markers);
            for fade in &mut self.fades {
                fade.elapsed += dt.abs() as f32;
            }
            // Nothing shows through one that is done.
            if let Some(done) = self.fades.iter().rposition(|f| f.elapsed >= f.duration) {
                self.fades.drain(..=done);
            }
            dirty = true;
        } else {
            dirty |= self.states[self.active]
                .input
                .advance(dt, params, clips, forward_markers, following, markers);
            if dt != 0.0 && !following {
                if let Some(tr_idx) = self.find_transition(params, clips, true) {
                    self.trigger_transition(tr_idx, params, clips);
                    dirty = true;
                }
            }
        }
        dirty
    }

    fn emit(&self, out: &mut Vec<Sample>) {
        // Those not begun yet say nothing: what was there before them stays.
        let begun = self.fades.iter().take_while(|f| f.share() > 0.0).count();
        let shown = if begun < self.fades.len() { self.fades[begun].from } else { self.active };
        for fade in self.fades[..begun].iter().rev() {
            out.push((None, Some(Composition::over(fade.share()))));
        }
        for fade in &self.fades[..begun] {
            self.states[fade.from].input.emit(out);
        }
        self.states[shown].input.emit(out);
    }
}

fn parse_transition_condition(tr: &Table, params: &ParamTable) -> Option<TransitionCondition> {
    if let Ok(expr_text) = tr.raw_get::<String>("ConditionExpr") {
        if let Some(compiled) = CompiledExpr::parse(&expr_text, params, ExprType::Bool) {
            return Some(TransitionCondition::Expr(compiled));
        }
        // Invalid expression must not spuriously fire; fall back to authored bool if any.
        return match tr.raw_get::<Value>("Condition") {
            Ok(Value::Boolean(b)) => Some(TransitionCondition::Const(b)),
            _ => Some(TransitionCondition::Const(false)),
        };
    }
    if let Ok(binding) = tr.raw_get::<String>("ConditionBinding") {
        return match params.slot(&binding) {
            Some((slot, ExprType::Bool)) => Some(TransitionCondition::Param(slot)),
            _ => Some(TransitionCondition::Const(false)),
        };
    }
    match tr.raw_get::<Value>("Condition") {
        Ok(Value::Boolean(b)) => Some(TransitionCondition::Const(b)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Over,
    Add,
    Subtract,
}

#[derive(Clone)]
pub(super) struct Composition {
    kind: Operation,
    weight: f32,
    pub nested: bool,
    /// Only these bones and what hangs on them (all without).
    bones: Option<Arc<[Ustr]>>,
}

impl Composition {
    fn over(weight: f32) -> Self {
        Self { kind: Operation::Over, weight, nested: true, bones: None }
    }

    /// `pose` for a joint: its bone and all above it are `line`.
    pub fn joint_pose(self, line: &[Ustr], base: Option<Xform>, layer: Option<Xform>) -> Option<Xform> {
        if self.bones.as_ref().is_some_and(|bones| !line.iter().any(|b| bones.contains(b))) {
            return base;
        }
        self.pose(base, layer)
    }

    pub fn scalar(self, base: Option<f64>, layer: Option<f64>) -> Option<f64> {
        let Some(b) = layer else { return base };
        let w = self.weight as f64;
        Some(match self.kind {
            Operation::Over => base.map_or(b, |a| a + (b - a) * w),
            Operation::Add => base.unwrap_or(0.0) + b * w,
            Operation::Subtract => base.unwrap_or(0.0) - b * w,
        })
    }

    pub fn pose(self, base: Option<Xform>, layer: Option<Xform>) -> Option<Xform> {
        let Some(b) = layer else { return base };
        let w = self.weight;
        // Over copies a sparse layer at full strength.
        // Add and Subtract apply their weighted delta even without a base.
        if base.is_none() && matches!(self.kind, Operation::Over) {
            return Some(b);
        }
        let a = base.unwrap_or_else(super::super::anim_ik::ident);
        let qa = Quat::from_mat3(&a.rot);
        let qb = Quat::from_mat3(&b.rot);
        let (pos, q) = match self.kind {
            Operation::Over => {
                if w == 1.0 {
                    return Some(b);
                }
                // Studio align hemispheres and
                // normalize the linear sum with the raw, unclamped weight.
                let qa = if qa.dot(qb) < 0.0 { -qa } else { qa };
                (a.pos + (b.pos - a.pos) * w, qa * (1.0 - w) + qb * w)
            }
            // Studio use opposite multiplication
            // orders. Translation is component-wise in both operations.
            Operation::Add => (a.pos + b.pos * w, qa * weighted_rotation(qb, w)),
            Operation::Subtract => (a.pos - b.pos * w, weighted_rotation(qb, w).conjugate() * qa),
        };
        // An extreme authored weight can overflow a finite input or cancel
        // both coefficients. Never write an invalid pose to the rig.
        let norm = q.length_squared();
        if !pos.is_finite() || !norm.is_finite() || norm <= 0.0 {
            return base;
        }
        Some(Xform { pos, rot: Mat3::from_quat(q.normalize()) })
    }
}

// Studio, SLERP from identity with the near-parallel NLERP
// threshold. The composed result is normalized above.
fn weighted_rotation(q: Quat, w: f32) -> Quat {
    let q = if q.w < 0.0 { -q } else { q };
    if w == 1.0 {
        return q;
    }
    if q.w > 1.0 - 0.001 {
        return Quat::from_xyzw(q.x * w, q.y * w, q.z * w, (q.w - 1.0) * w + 1.0);
    }
    let theta = q.w.acos();
    let inv_sin = (1.0 - q.w * q.w).sqrt().recip();
    Quat::IDENTITY * (((1.0 - w) * theta).sin() * inv_sin) + q * ((w * theta).sin() * inv_sin)
}

fn finite_f32(n: f64) -> Option<f32> {
    let f = n as f32;
    f.is_finite().then_some(f)
}

impl ClipNode {
    fn new(graph: &Table, params: &ParamTable) -> Option<Self> {
        let clip: Table = graph.raw_get("clip").ok()?;
        let mut speeds = Vec::new();
        if let Ok(nodes) = graph.raw_get::<Table>("speeds") {
            for node in nodes.sequence_values::<Table>() {
                let node = node.ok()?;
                let (scale, binding) = parse_numeric(&node, "Speed", 1.0, params);
                speeds.push(SpeedNode {
                    binding,
                    scale: finite_f32(scale).unwrap_or(1.0),
                });
            }
        }
        let id: String = clip.raw_get("AnimationId").ok()?;
        if id.is_empty() {
            return None;
        }
        // 0.750 ClipAnimationNode property registration.
        let play_mode = clip
            .raw_get::<Value>("PlayMode")
            .ok()
            .map(|v| enum_or_int(&v, 0))
            .unwrap_or(0);
        let (speed, speed_binding) = parse_numeric(&clip, "Speed", 1.0, params);
        let (reverse, reverse_binding) = parse_bool(&clip, "Reverse", false, params);
        let (trim, trim_binding) = parse_bool(&clip, "Trim", false, params);
        let (trim_start, trim_start_binding) = parse_numeric(&clip, "TrimStart", 0.0, params);
        let (trim_end, trim_end_binding) = parse_numeric(&clip, "TrimEnd", 0.0, params);
        Some(Self {
            pending: Some(id),
            source: None,
            clock: ClipClock::default(),
            speeds,
            speed,
            speed_binding,
            reverse,
            reverse_binding,
            has_markers: false,
            forward_markers: false,
            play_mode,
            trim,
            trim_binding,
            trim_start,
            trim_start_binding,
            trim_end,
            trim_end_binding,
        })
    }

    fn refresh_parameters(&mut self, params: &ParamTable) {
        for input in &mut self.speeds {
            if let Some(scale) = input.binding.eval(params).and_then(finite_f32) {
                input.scale = scale;
            }
        }
        if let Some(v) = self.speed_binding.eval(params) {
            self.speed = v;
        }
        if let Some(v) = self.reverse_binding.eval(params) {
            self.reverse = v;
        }
        if let Some(v) = self.trim_binding.eval(params) {
            self.trim = v;
        }
        if let Some(v) = self.trim_start_binding.eval(params) {
            self.trim_start = v;
        }
        if let Some(v) = self.trim_end_binding.eval(params) {
            self.trim_end = v;
        }
    }

    // SpeedAnimationNode::update multiplies the f32 delta,
    // including its sign, before dispatching to the connected input.
    fn input_dt(&self, dt: f64) -> f32 {
        self.speeds.iter().fold(dt as f32, |t, node| t * node.scale)
    }

    /// The part of the clip that plays, in seconds.
    fn span(&self) -> Option<(f32, f32)> {
        let length = self.source.as_ref()?.length as f32;
        if !self.trim {
            return Some((0.0, length));
        }
        let end = (self.trim_end as f32).min(length).max(0.0);
        Some(((self.trim_start as f32).clamp(0.0, end), end))
    }

    /// How long one round of a looping clip takes (none for others).
    fn round(&self) -> Option<f32> {
        let (start, end) = self.span()?;
        let seconds = (end - start) / (self.speed as f32).abs();
        (self.play_mode == 0 && end > start && seconds.is_finite()).then_some(seconds)
    }

    /// How far through its round it is, 0 to 1.
    fn phase(&self) -> f32 {
        self.span().map_or(0.0, |(start, end)| if end > start { self.clock.elapsed / (end - start) } else { 0.0 })
    }

    /// Takes up the step of the others when it is out of it.
    fn join(&mut self, phase: f32) {
        let off = (self.phase() - phase).abs();
        if off.min(1.0 - off) > 0.01 {
            if let Some((start, end)) = self.span() {
                self.clock.elapsed = phase * (end - start);
            }
        }
    }

    /// Seconds until it is over (none for a looping clip).
    fn left(&self) -> Option<f32> {
        if self.clock.finished {
            return Some(0.0);
        }
        let speed = self.input_dt(1.0).abs() * (self.speed as f32).abs();
        (self.play_mode == 2 || self.play_mode == 3).then_some(())?;
        let (start, end) = self.span()?;
        (speed > 0.0).then(|| (end - start - self.clock.elapsed) / speed)
    }

    fn attach(&mut self, source: Option<Rc<Seq>>, time: f64) {
        self.has_markers = source
            .as_ref()
            .is_some_and(|s| s.frames.iter().any(|f| f.fire && !f.markers.is_empty()));
        self.source = source;
        self.seek(time);
    }

    fn seek(&mut self, time: f64) {
        self.clock = ClipClock::default();
        self.advance(time, None);
        self.clock.previous = self.clock.time;
    }

    fn advance(&mut self, dt: f64, markers: Option<&mut MarkerFrames>) {
        let span = self.span();
        let Some(clip) = &self.source else { return };
        let dt = self.input_dt(dt);
        let clock = &mut self.clock;
        clock.previous = clock.time;
        if clock.finished {
            return;
        }
        // Studio reflects the local clock against the previous
        // interval before reading this update's trim bindings.
        let reversed = self.reverse ^ (self.speed < 0.0) ^ (dt < 0.0);
        if reversed != clock.reversed && clock.duration > 0.0 {
            clock.elapsed = clock.duration - clock.elapsed;
        }
        clock.reversed = reversed;
        let Some((start, end)) = span else { return };
        let duration = end - start;
        clock.duration = duration;
        if duration <= 0.0 {
            clock.time = start;
            return;
        }
        let before = clock.elapsed;
        let step = (dt * self.speed as f32).abs();
        let mut wrapped = false;
        if step > 0.0 {
            clock.elapsed += step;
            match self.play_mode {
                1 => {
                    // Studio keeps elapsed within one leg. The sign
                    // flag flips only on an odd number of crossings.
                    let local = (clock.elapsed % duration + duration) % duration;
                    let legs = ((clock.elapsed - local) / duration).round() as i32;
                    clock.returning ^= legs & 1 != 0;
                    clock.elapsed = local;
                    wrapped = legs != 0;
                }
                2 | 3 => {
                    // A paused trim followed by a reversal can also
                    // overshoot the near endpoint.
                    let clamped = clock.elapsed.clamp(0.0, duration);
                    if clock.elapsed != clamped {
                        clock.finished = true;
                        clock.elapsed = if self.play_mode == 2 { clamped } else { 0.0 };
                    }
                }
                _ => {
                    wrapped = clock.elapsed < 0.0 || clock.elapsed >= duration;
                    clock.elapsed = clock.elapsed.rem_euclid(duration);
                }
            }
        }
        // Both pose sampling and marker queries
        // map both endpoints using the updated leg.
        let sample = |local| {
            let t = if clock.returning { duration - local } else { local };
            if reversed { end - t } else { start + t }
        };
        clock.time = sample(clock.elapsed);
        clock.previous = sample(before);
        if !self.has_markers || step == 0.0 {
            return;
        }
        let Some(out) = markers else { return };
        collect_markers(
            clip,
            clock.previous,
            clock.time,
            reversed,
            wrapped,
            clock.finished && !self.trim,
            out,
        );
    }
}

// The ClipNode makes one range query even if an update spans several
// periods. Both directions include departure and exclude arrival. Packed
// keyframes and curves detect a wrap from the sampled times alone.
fn collect_markers(
    clip: &Rc<Seq>,
    from: f32,
    to: f32,
    reverse: bool,
    wrapped: bool,
    terminal: bool,
    out: &mut MarkerFrames,
) {
    let frames = &clip.frames;
    let mut push = |i: usize| {
        if frames[i].fire && !frames[i].markers.is_empty() {
            out.push((clip.clone(), i));
        }
    };
    let can_wrap = wrapped || clip.packed || clip.curve;
    if reverse {
        // Unpacked reverse lookup returns frame zero
        // even before the first authored key. Its marker is delivered
        // by the endpoint query, never twice on the same crossing.
        let first = usize::from(!clip.packed && !clip.curve && !frames.is_empty());
        let upper = |t| frames.partition_point(|f| f.t as f32 <= t).max(first);
        let (a, b) = (upper(from), upper(to));
        if from < to && can_wrap {
            (0..a).rev().for_each(&mut push);
            (b..frames.len()).rev().for_each(&mut push);
        } else {
            (b..a).rev().for_each(&mut push);
        }
    } else {
        let lower = |t| frames.partition_point(|f| (f.t as f32) < t);
        let (a, b) = (lower(from), lower(to));
        if to < from && can_wrap {
            (a..frames.len()).for_each(&mut push);
            (0..b).for_each(&mut push);
        } else {
            (a..b).for_each(&mut push);
        }
    }
    if terminal {
        // The separate 0x2b0 endpoint query is skipped on trimmed clips.
        if clip.curve {
            let t = if reverse { 0.0 } else { clip.length };
            let start = frames.partition_point(|f| f.t < t);
            let end = frames.partition_point(|f| f.t <= t);
            (start..end).for_each(push);
        } else if !frames.is_empty() {
            push(if reverse { 0 } else { frames.len() - 1 });
        }
    }
}

/// AnimationTrack:GetActiveStates.
pub(super) fn states(lua: &Lua, me: Value) -> mlua::Result<Vec<String>> {
    let state = tracks(lua);
    let graph = me_ref(&me).and_then(|r| state.all.get(&r)).and_then(|t| t.graph.as_ref());
    Ok(graph.map_or_else(Vec::new, |g| g.active_states().into_iter().map(|s| s.name).collect()))
}

/// Parameters are updated only by SetParameter. The per-frame pose path
/// never crosses into Luau to resolve bindings or revisit the authoring DOM.
pub(super) fn parameters(
    lua: &Lua,
    (me, name, value): (Value, Option<String>, Value),
) -> mlua::Result<Option<Table>> {
    let Some(r) = me_ref(&me) else {
        return Ok(None);
    };
    let mut state = tracks(lua);
    let Some(track) = state.all.get_mut(&r) else {
        return Ok(None);
    };
    if track.pending.is_some() {
        if let Value::Function(resolve) = value {
            track.resolve_parameters = Some(resolve);
        }
        return Ok(None);
    }
    let Some(graph) = track.seq.as_ref().and_then(|s| s.graph.as_ref()) else {
        return Ok(None);
    };
    if let (Some(node), Some(name)) = (&mut track.graph, name.as_deref()) {
        if !track.mirrored || track.origin_player.is_some() {
            if let Some(param) = Parameter::read(&value) {
                if crate::runtime::world(lua).is_ok_and(|w| !w.authority.server && w.has_peer) {
                    node.updates.record(name, param);
                }
            }
        }
        node.set_parameter(name, &value);
    }
    graph.raw_get("defaults")
}

/// Whether a formula of a graph with these parameters makes sense, and gives
/// yes or no (`yes_no`) or a number.
pub fn formula_ok(text: &str, params: &[(String, anim_graph_file::Param)], yes_no: bool) -> bool {
    use anim_graph_file::Param;
    let mut table = ParamTable::default();
    for (name, value) in params {
        table.add(name, match value {
            Param::Number(n) => ExprVal::Number(*n),
            Param::Bool(b) => ExprVal::Bool(*b),
        });
    }
    CompiledExpr::parse(text, &table, if yes_no { ExprType::Bool } else { ExprType::Number }).is_some()
}
