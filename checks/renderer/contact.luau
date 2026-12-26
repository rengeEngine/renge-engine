-- Small things on a floor and a table, in a room high above the scenes: each has to
-- stand on what it touches. SUN true: the same outside at half past four.
local SUN = false
local base = CFrame.new(1000, 500, 1000)
local function box(size, at, color, shape)
	local p = Instance.new("Part")
	p.Anchored = true; p.Size = size; p.CFrame = base * CFrame.new(at); p.Color = color; p.Material = Enum.Material.SmoothPlastic
	if shape then p.Shape = shape end
	p.Parent = workspace
	return p
end
local gray, wood = Color3.new(0.6, 0.6, 0.6), Color3.new(0.55, 0.35, 0.2)
box(Vector3.new(40, 1, 40), Vector3.new(0, -0.5, 0), gray)
if not SUN then
	box(Vector3.new(40, 1, 40), Vector3.new(0, 14.5, 0), gray)
	for _, s in {-1, 1} do
		box(Vector3.new(1, 14, 40), Vector3.new(20.5 * s, 7, 0), gray)
		box(Vector3.new(40, 14, 1), Vector3.new(0, 7, 20.5 * s), gray)
	end
	local lamp = Instance.new("PointLight"); lamp.Range = 40; lamp.Brightness = 1.5; lamp.Shadows = true
	lamp.Parent = box(Vector3.new(0.4, 0.4, 0.4), Vector3.new(-9, 11, -6), Color3.new(1, 1, 1))
end
-- a table with thin legs, and things on it
box(Vector3.new(5, 0.25, 3), Vector3.new(0, 2.6, -2), wood)
for _, x in {-2.3, 2.3} do for _, z in {-3.3, -0.7} do box(Vector3.new(0.2, 2.5, 0.2), Vector3.new(x, 1.25, z), wood) end end
box(Vector3.new(0.5, 0.5, 0.5), Vector3.new(-1.5, 2.975, -1.4), Color3.new(0.8, 0.2, 0.2))
box(Vector3.new(0.6, 0.6, 0.6), Vector3.new(0, 3.025, -1.6), Color3.new(0.9, 0.9, 0.9), Enum.PartType.Ball)
box(Vector3.new(1.2, 0.12, 0.9), Vector3.new(1.4, 2.785, -1.5), Color3.new(0.2, 0.3, 0.7))
-- on the floor: a can, a ball, a brick, a plank, a rod
box(Vector3.new(0.9, 0.6, 0.6), Vector3.new(-4, 0.45, 2), Color3.new(0.3, 0.6, 0.3), Enum.PartType.Cylinder).CFrame *= CFrame.Angles(0, 0, math.pi / 2)
box(Vector3.new(1.2, 1.2, 1.2), Vector3.new(-2, 0.6, 3), Color3.new(0.9, 0.6, 0.2), Enum.PartType.Ball)
box(Vector3.new(1, 0.4, 0.5), Vector3.new(0.2, 0.2, 2.6), Color3.new(0.7, 0.25, 0.2))
box(Vector3.new(3, 0.12, 0.6), Vector3.new(3, 0.06, 2.4), wood)
box(Vector3.new(0.15, 1.5, 0.15), Vector3.new(4.5, 0.75, 1), Color3.new(0.2, 0.2, 0.2))
local cam = workspace.CurrentCamera
game:GetService("RunService"):BindToRenderStep("Contact", 20001, function()
	local L = game:GetService("Lighting")
	L.ClockTime = SUN and 16.5 or 0; L.Brightness = SUN and 3 or 0
	L.Ambient = Color3.new(); L.OutdoorAmbient = SUN and Color3.fromRGB(110, 115, 125) or Color3.new()
	cam.CFrame = base * CFrame.lookAt(Vector3.new(0.5, 4.5, 9.5), Vector3.new(0.2, 1.3, 0))
end)
