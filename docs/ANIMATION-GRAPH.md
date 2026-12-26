# Animation graphs

An animation graph mixes animations and decides which plays when: standing
into walking into running by how fast someone goes, a jump that turns into a
fall and a landing, a reload with the arms while the legs keep running.

Open it with **Graph** in the Avatar tab, or **Window > Avatar > Animation
Graph**.

## Start

1. Press **Start with player movement**. You get everything the players do
   now, as a graph.
2. Drag the **Speed** slider at the left and watch the player at the right.
   Tick **InAir**, then untick it. The state it is in lights up.
3. Tick **Players move by it** and press Play. (The same choice is in
   Character Settings.)

Nothing you try at the left is saved. To change what a parameter starts as,
right-click its name.

## The graph

Poses go from the dot at the right of a box to a dot at the left of another,
and at last into **Result**. A pose goes to one place only: to use an animation
twice, add it twice.

| To | Do |
|---|---|
| add a box | right-click, and type to search |
| join two | drag from a dot. Let go over nothing to pick what it goes into |
| take one off | drag it off the dot it goes into |
| go into a state machine or a state | double-click. The path at the top leads back |
| move about | drag with the right or middle button, or two fingers. The wheel or a pinch zooms |
| delete, duplicate, undo | as anywhere in the editor |

| Box | What it does |
|---|---|
| Animation | plays one animation, your own or a built-in one |
| State Machine | states, and when to go from one to another |
| Blend Line | mixes poses by one number: standing at 0, walking at 3, running at 16 |
| Blend Plane | mixes poses by two numbers: `Right` and `Forward`, for walking in any direction |
| Body Layer | plays a pose on part of the body, over another: a reload on the upper body |
| Switch: Yes or No, Switch: Number | plays one of several poses |
| Speed | makes everything before it faster or slower |
| Add | adds an animation's movement on top of a pose |

On a Blend Line or Plane, **Feet in step** keeps mixed walks and runs putting
their feet down together, and **Smoothing** is how long it takes to follow a
sudden change.

## States

Drag from the dot of a state to another to join them, then say when:

- **When**: a yes or no, such as `Speed > 5 and not InAir`.
- **Wait for the animation's end**: goes as it is nearly over, in time for the
  fade. A `jump-start` goes on to a `jump-loop` like this.
- **Wait at least**: how long it stays before this counts.
- **Fade**: how long it takes from one to the other.
- **Priority**: when several could be taken at once, the highest is.

An arrow marked **!** says nothing of when, and is never taken. An arrow from
**Any State** is taken from wherever it is. When a fade is cut short by another,
the body goes on from where it was, without a jump.

## Parameters

What a graph goes by. Wherever it takes a number or a yes or no, it can take a
formula: `Speed / 16`, `Health < 30 and not Sitting`.

A graph the players move by is told these by itself, if it has a parameter of
the name (**Add** lists them):

`Speed`, `Forward`, `Right`, `Up` (studs a second), `InAir`, `Jumping`,
`Falling`, `Climbing`, `Swimming`, `Sitting`, `HasTool`, `Dead`, `Health`.

Any other comes from an attribute of that name on the character. With a
parameter `Aiming` in the graph, this is all a LocalScript has to do:

```lua
character:SetAttribute("Aiming", true)
```

A graph with `Dead` in it plays the death itself. Without, the usual one plays.

## From a script

A graph can be played on anyone with an Animator, such as an enemy:

```lua
local graph = game.SharedAssets.Animations["Zombie"]
local track = enemy.Humanoid.Animator:LoadAnimation(graph)
track:Play()

track:SetParameter("Speed", 6)
print(track:GetParameter("Speed"))
print(track:GetActiveStates()) -- the state it is in, then the one inside that
```

An animation played over it with a higher `Priority`, such as a sword slash,
covers the graph where it moves the body, and the graph goes on underneath.

Others see the same: the parameters are sent to them, and which state each
machine is in, so that they don't have to guess it from the parameters.

## How it is kept

A graph is an `AnimationGraphDefinition` in `SharedAssets.Animations`. Its
attributes are the parameters, its children the boxes, and an ObjectValue in a
box is a wire into it, or a state. So graphs are saved, copied and undone like
anything else, and a script can make one.

## Limits

- 256 boxes in a graph, 16 deep.
- With server authority on, a graph's parameters and states aren't sent to
  others: set them on each side.
- Someone who joins late sees an animation that is held at its end play once
  from its start.
- The preview shows the player only. A graph for another model plays in a game,
  but moves nothing there.

## For who changes the engine

`crates/renge-core/src/anim_graph.rs` reads and changes graphs in a place,
`parse_graph` in `crates/renge-engine/src/library.luau` turns one into what
`crates/renge-engine/src/domains/anim_graph.rs` plays, and `anim_expr.rs`
beside it does the formulas. `crates/renge-engine/src/graph_preview.rs` plays
one on its own for the window, which is in `src/anim_graph/`.
`RENGE_UI_SHOTS=animation_graph` takes pictures of it.
