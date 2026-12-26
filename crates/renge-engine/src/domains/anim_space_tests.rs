//! Blend spaces, layers on part of the body, pose switches, fades that are
//! interrupted, and graphs kept in the place.

use super::probe;

fn space_probe(code: &str) {
    let setup = r#"
local function at(dst, pin, src, position)
    local w = wire(dst, pin, src)
    w:SetAttribute("Position", position)
    return w
end
local function clip(x) return node(kind.ClipNode, sequence(x, nil, 0)) end
local function transition(sm, from, to, duration, condition)
    local tr = Instance.new("StateMachineTransitionDefinition", sm)
    tr.From, tr.To = from, to
    tr:SetAttribute("Duration", duration)
    tr:SetAttribute("Condition", condition)
    return tr
end
"#;
    probe(&format!("{setup}\n{code}"));
}

#[test]
fn a_line_mixes_the_two_poses_the_point_is_between() {
    space_probe(
        r#"
graph:SetAttribute("Speed", 0)
local space = node(kind.Blend1DNode)
space:SetAttribute("X", "param::Speed")
at(space, "Run", clip(20), 16)
at(space, "Idle", base, 0) -- 0
at(space, "Walk", clip(8), 6)
top.Value = space
local t = load()
t:Play(0)
step(0.25, 1)
t:SetParameter("Speed", 6)
step(0, 9)
t:SetParameter("Speed", 3)
step(0, 5)
t:SetParameter("Speed", 11)
step(0, 15)
t:SetParameter("Speed", 40) -- past the end: the last
step(0, 21)
t:SetParameter("Speed", -5)
step(0, 1)
"#,
    );
}

#[test]
fn a_plane_mixes_directions_and_smoothing_takes_its_time() {
    space_probe(
        r#"
graph:SetAttribute("Forward", 0)
graph:SetAttribute("Right", 0)
local space = node(kind.Blend2DNode)
space:SetAttribute("X", "Right / 10") -- (an expression)
space:SetAttribute("Y", "param::Forward")
at(space, "Stand", base, Vector2.new(0, 0))
at(space, "Ahead", clip(10), Vector2.new(0, 10))
at(space, "Back", clip(20), Vector2.new(0, -10))
at(space, "Right", clip(30), Vector2.new(1, 0))
at(space, "Left", clip(40), Vector2.new(-1, 0))
top.Value = space
local t = load()
t:Play(0)
step(0, 0)
for _, case in {{0, 10, 10}, {0, -10, 20}, {10, 0, 30}, {-10, 0, 40}, {0, 5, 5}, {5, 0, 15}} do
    t:SetParameter("Right", case[1])
    t:SetParameter("Forward", case[2])
    step(0, case[3])
end
space:SetAttribute("Smoothing", 0.1)
local slow = load()
t:Stop(0)
slow:Play(0)
slow:SetParameter("Forward", 10)
animator:StepAnimations(0.1)
local x = shared.Transform.X
assert(x > 5 and x < 8, x) -- 63 % of the way, and a little of the clip
for i = 1, 20 do animator:StepAnimations(0.1) end
assert(shared.Transform.X >= 10)
"#,
    );
}

#[test]
fn clips_of_different_lengths_keep_in_step() {
    space_probe(
        r#"
local quick = node(kind.ClipNode, sequence(0, nil, 0))
quick:SetAttribute("Speed", 2) -- a round takes half a second, base's one
graph:SetAttribute("Mix", 0)
local space = node(kind.Blend1DNode)
space:SetAttribute("X", "param::Mix")
at(space, "Slow", base, 0)
at(space, "Quick", quick, 1)
top.Value = space
local t = load()
t:Play(0)
step(0.25, 1) -- a quarter round, both
t:SetParameter("Mix", 1)
step(0, 1) -- the quick one is as far as the slow one
step(0.125, 2)
t:SetParameter("Mix", 0.5) -- a round takes 0.75 s
step(0.1875, 3)
space:SetAttribute("InStep", false)
local free = load()
t:Stop(0)
free:Play(0)
free:SetParameter("Mix", 0.5)
step(0.125, 0.75) -- half of 0.5 and half of 1
"#,
    );
}

#[test]
fn a_layer_moves_only_its_bones_and_what_hangs_on_them() {
    space_probe(
        r#"
-- (Tip hangs on Left, which hangs on Root)
local tip = joint("Tip")
tip.Part0 = left.Part1
local seq = Instance.new("KeyframeSequence")
seq.Loop = true
local k = Instance.new("Keyframe", seq)
local function pose(parent, name, x)
    local p = Instance.new("Pose", parent)
    p.Name, p.CFrame = name, CFrame.new(x, 0, 0)
    return p
end
local r = pose(k, "Root", 0)
pose(pose(r, "Left", 5), "Tip", 6)
pose(r, "Shared", 7)
local other = node(kind.ClipNode, provider:RegisterAnimationClip(seq))
local layer = node(kind.MaskNode)
layer:SetAttribute("Bones", "Left, Nothing")
wire(layer, "Base", base)
wire(layer, "Layer", other)
top.Value = layer
local t = load()
t:Play(0)
step(0.25, 1)
near(left.Transform.X, 5)
near(tip.Transform.X, 6)
t:Stop(0)
layer:SetAttribute("Bones", "")
load():Play(0)
step(0, 7) -- without bones, all of it
"#,
    );
}

#[test]
fn a_switch_starts_right_and_fades_between_poses() {
    space_probe(
        r#"
graph:SetAttribute("Armed", true)
graph:SetAttribute("Gun", 2)
local guns = node(kind.SelectNode)
guns:SetAttribute("Selected", "param::Gun")
wire(guns, "1", clip(10))
wire(guns, "2", clip(20))
local switch = node(kind.SelectNode)
switch:SetAttribute("Selected", "param::Armed")
switch:SetAttribute("Duration", 0.5)
wire(switch, "False", base)
wire(switch, "True", guns)
top.Value = switch
local t = load()
t:Play(0)
step(0, 20) -- at once, no fade from the first pose
t:SetParameter("Gun", 1)
step(0, 10)
t:SetParameter("Armed", false)
step(0.25, 0.5 * 11 + 0.5 * 1)
step(0.25, 2)
"#,
    );
}

#[test]
fn a_fade_interrupted_halfway_goes_on_from_what_is_seen() {
    space_probe(
        r#"
graph:SetAttribute("Go", 1)
local a, b, c = clip(0), clip(10), clip(20)
for _, n in {a, b, c} do n:SetAttribute("Speed", 0) end
local sm = node(kind.StateMachineNode)
sm:SetAttribute("DefaultState", "A")
wire(sm, "A", a) wire(sm, "B", b) wire(sm, "C", c)
transition(sm, nil, a, 1, "Go == 1")
transition(sm, nil, b, 1, "Go == 2")
transition(sm, nil, c, 1, "Go == 3")
top.Value = sm
local t = load()
t:Play(0)
step(0, 0)
assert(t:GetActiveStates()[1] == "A")
t:SetParameter("Go", 2)
step(0.5, 5)
assert(t:GetActiveStates()[1] == "B" and #t:GetActiveStates() == 1)
t:SetParameter("Go", 3)
step(0, 5) -- no jump
step(0.25, 0.75 * 7.5 + 0.25 * 20)
t:SetParameter("Go", 2)
step(0, 10.625) -- and back into one still fading
step(1, 10)
"#,
    );
}

#[test]
fn a_transition_can_wait_for_the_end_or_some_seconds() {
    space_probe(
        r#"
local a, b = clip(0), clip(10)
a:SetAttribute("PlayMode", Enum.AnimationNodePlayMode.OnceAndHold)
local sm = node(kind.StateMachineNode)
sm:SetAttribute("DefaultState", "A")
wire(sm, "A", a) wire(sm, "B", b)
transition(sm, a, b, 0.5, nil):SetAttribute("AtEnd", true)
transition(sm, b, a, 0, nil):SetAttribute("After", 2)
top.Value = sm
local t = load()
t:Play(0)
step(0.25, 1)
step(0.25, 2) -- half a second is left, as long as the fade
step(0.25, 0.5 * 3 + 0.5 * 11)
step(0.25, 12)
for i = 1, 6 do animator:StepAnimations(0.25) end
step(0.25, 1) -- two seconds after it went to B
"#,
    );
}

#[test]
fn a_graph_in_the_place_plays_by_itself() {
    space_probe(
        r#"
top.Value = base
graph.Name = "Moves"
graph.Parent = game:GetService("ReplicatedStorage")
local t = animator:LoadAnimation(graph)
assert(t.Name == "Moves" and #t.Animation.AnimationId > 24, t.Animation.AnimationId)
assert(string.sub(t.Animation.AnimationId, 1, 14) == "renge://graph/")
for i = 1, 3 do animator:StepAnimations(0) end
t:Play(0)
step(0.25, 1)
"#,
    );
}
