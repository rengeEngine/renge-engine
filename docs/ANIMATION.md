# The player and its animations

Every player, and every character made in the editor or by a script, is the
same model: one body with a skeleton of bones. It and its animations are by
Quaternius and in the public domain (CC0), so a game may use them as it likes.

## What players play

**Character Settings** (File menu) has a row for each thing players do:
standing, walking, running, sprinting, jumping, falling, landing, climbing,
swimming, sitting, holding and swinging a tool, dying. Pick one of your own
animations or a built-in one for it. Or in the **Assets** panel, right-click an
animation and choose **Use for the Player**.

The choices are kept in a folder, `DefaultPlayer.Character`, as Animations
named after what they are for (`run`, `jump`, `death` …), so a script can change
them too. Walking, running and sprinting have a `Speed` attribute: how many
studs a second the clip covers, so that feet don't slide. The folder's `Color`
attribute is the players' colour.

To mix animations instead of changing from one to the next, have the players
move by an [animation graph](ANIMATION-GRAPH.md).

## Playing one yourself

```lua
local animation = Instance.new("Animation")
animation.AnimationId = "renge://animations/roll"

local track = character.Humanoid.Animator:LoadAnimation(animation)
track:Play()
```

Your own work the same way: from the Assets panel, **Add to Game** puts one in
`SharedAssets.Animations`. Play it in a LocalScript for the player's own
character, and others see it too. For characters nobody plays, use a Script.

An animation that should leave the legs walking, such as waving or reloading,
is best imported with **Upper body only** ticked in the Assets panel.

## Built in

Pick **Built-in animations** in the Assets panel to watch them. Each is
`renge://animations/` and its name:

| For | Names |
|---|---|
| Standing | idle, idle-talking, idle-torch, idle-lantern, idle-arms-folded, lean-on-rail, call-from-rail, talk-on-phone |
| Moving | walk, walk-formal, walk-carrying, jog, sprint, crouch-idle, crouch-walk, push, roll, climb, swim, swim-idle |
| Jumping and sliding | jump-start, jump-loop, jump-land, ninja-jump-start, ninja-jump-loop, ninja-jump-land, slide-start, slide-loop, slide-end, climb-ledge |
| Sitting | sit-down, sit, sit-talking, stand-up, drive |
| Gestures | nod, shake-head, dance |
| Doing things | interact, pick-up, open-chest, consume, throw, fix-kneeling, harvest, plant-seed, water-plants, chop-tree |
| Fists | punch-ready, punch-jab, punch-cross, punch-hook, punch-hook-recover |
| Sword and shield | sword-idle, sword-attack, sword-slash-1, sword-slash-1-recover, sword-slash-2, sword-slash-2-recover, sword-slash-3, sword-combo, sword-block, sword-dash, shield-idle, shield-bash, shield-dash, shield-break |
| Pistol | pistol-idle, pistol-aim, pistol-aim-up, pistol-aim-down, pistol-shoot, pistol-reload |
| Spells | spell-start, spell-idle, spell-cast, spell-end |
| Being hit | hit-chest, hit-head, knockback, death, get-up |
| Zombies | zombie-idle, zombie-walk, zombie-scratch |
| Tools | hold-tool, tool-slash, tool-lunge |

They come with the engine and with exported games, and add nothing to the place.

## The model

A character has a `Humanoid`, a `HumanoidRootPart` and:

- `Body`, the MeshPart you see, with the Bones inside it: `root`, `pelvis`,
  `spine_01` to `spine_03`, `neck_01`, `head`, and for each side (`_l`, `_r`)
  `clavicle`, `upperarm`, `lowerarm`, `hand`, the fingers, `thigh`, `calf`,
  `foot` and `ball`.
- Fourteen parts nobody sees, which rays and touches find: `Head`, `Torso`,
  `LeftUpperArm`, `LeftLowerArm`, `LeftHand`, `LeftUpperLeg`, `LeftLowerLeg`,
  `LeftFoot`, and the same on the right.

To hang something on a character, weld it to one of those parts, use an
Accessory, or hold it to a bone with a RigidConstraint:

```lua
local hold = Instance.new("RigidConstraint")
hold.Attachment0 = character.Body:FindFirstChild("head", true)
hold.Attachment1 = lantern.Attachment
hold.Parent = lantern
```

There are no Motor6D joints: a script that turned `Neck` or `Right Shoulder`
turns the bone instead (`Bone.Transform`). A model in an older place that was
built of six or fifteen parts still opens and moves as before; new ones aren't
made.

## Tools

A tool in the hand is held with the `hold-tool` animation by itself. To swing
it, put a StringValue called `toolanim` in the tool; its value is `Slash` or
`Lunge`. In a script inside the tool:

```lua
tool.Activated:Connect(function()
	local swing = Instance.new("StringValue")
	swing.Name = "toolanim"
	swing.Value = "Slash"
	swing.Parent = tool
end)
```

## Making your own

Any human skeleton with the usual bone names is fitted to the player when it
comes in ([CUSTOM-ASSETS.md](CUSTOM-ASSETS.md)). To animate for this one
exactly, use the packs' own files in Blender.

In the editor, the Animation Editor works on the player as well: drag a hand or
a foot and the arm or leg follows, drag the hips and the feet stay put.

How the files in `assets/character` are made is in `tools/character/build.py`.
