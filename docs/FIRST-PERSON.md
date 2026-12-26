# First-person arms

Arms and guns held in front of the camera go into walls when the player stands
close to one. `DrawInFront` stops that: what has it is drawn before everything
else, wherever it is.

It is a property of parts and models. On a model it counts for all that is in
it, also what is put in later. Tick **DrawInFront** in the Inspector, or set it
in a script:

```lua
arms.DrawInFront = true
```

What is in front still hides itself in the right order, so the hand is before
the gun it holds. Signs, particles, trails and Beams in the model are in front
too, so a muzzle flash shows at a wall.

## Arms that follow the camera

Put a model called `Arms` in ClientAssets, built as the camera sees it:
its pivot is where the eyes are, looking along -Z. Then, in a LocalScript in
ClientCode:

```lua
--!strict
local ClientAssets = game:GetService("ClientAssets")
local Frame = game:GetService("Frame")

local arms = ClientAssets:WaitForChild("Arms"):Clone() :: Model
arms.DrawInFront = true
for _, part in arms:GetDescendants() do
	if part:IsA("BasePart") then
		part.Anchored = true
		part.CanCollide = false
		part.CanQuery = false -- the player's shots go through them
		part.CanTouch = false
	end
end
arms.Parent = world

-- After the camera has moved, so they don't lag behind it.
Frame:BindToRenderStep("Arms", Enum.RenderPriority.Camera.Value + 1, function()
	local camera = world.CurrentCamera
	if camera then
		arms:PivotTo(camera.CFrame)
	end
end)
```

Only this player sees the arms: a LocalScript made them. The others see the
player's own character.

## What to know

- Lamps, shadows and haze reach the arms as they reach the player: arms inside a
  wall are lit like the room, not dark.
- They cast no shadow, and the walls get no light from them.
- Only the drawing changes. Shots, touches and `Raycast` go by where the parts
  are, so fire from the camera and not from the gun's muzzle: that can be behind
  the wall.
- It is for things close to the camera. A far part with it shows through every
  wall, which also marks a goal or a friend. A `Highlight` does that with an
  outline.
- A light in the gun is where the gun is. For a flashlight, put it in a part at
  the camera.
- On the World it does nothing.

`checks/renderer/arms.luau` shows a gun at a wall. The code is in
`crates/renge-core/src/in_front.rs` and `in_front` in
`crates/renge-render/src/shaders/scene/part_vertex.wgsl`.
