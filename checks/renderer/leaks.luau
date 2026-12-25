workspace:SetAttribute('View', 1)
-- Thickness of the walls, how far the rooms are turned (degrees) and moved, the
-- time of day, a lamp in the room next door, a flashlight in this one.
local T, A, O, CLOCK, LAMP, FLASH = 1, 30, 0.4, 0, true, false
local base = CFrame.new(1000 + O, 500 + O * 0.7, 1000 + O * 1.3) * CFrame.Angles(0, math.rad(A), 0)
local function box(size, at, color)
	local p = Instance.new("Part")
	p.Anchored = true; p.Size = size; p.CFrame = base * CFrame.new(at); p.Color = color or Color3.new(0.9, 0.9, 0.9); p.Material = Enum.Material.SmoothPlastic; p.Parent = workspace
	return p
end
-- two rooms of 20 x 12 x 20 side by side; the wall between them is at x 0
box(Vector3.new(40 + T, T, 20 + T), Vector3.new(0, 0, 0)); box(Vector3.new(40 + T, T, 20 + T), Vector3.new(0, 12, 0))
for _, x in {-20, 0, 20} do box(Vector3.new(T, 12, 20 + T), Vector3.new(x, 6, 0), x == -20 and Color3.new(0.9, 0.1, 0.1) or nil) end
for _, z in {-10, 10} do box(Vector3.new(40 + T, 12, T), Vector3.new(0, 6, z)) end
box(Vector3.new(4, 4, 4), Vector3.new(-14, 2.5, -5), Color3.new(0.2, 0.5, 0.9))
if LAMP then
	local l = Instance.new("PointLight"); l.Range = 40; l.Brightness = 3; l.Shadows = true
	local h = box(Vector3.new(1, 0.5, 1), Vector3.new(10, 9, 0)); l.Parent = h
end
local cam = workspace.CurrentCamera
local spot
if FLASH then
	local h = box(Vector3.new(0.2, 0.2, 0.2), Vector3.new(-4, 5, 7)); h.Transparency = 1; h.Name = "Torch"
	spot = Instance.new("SpotLight"); spot.Range = 50; spot.Brightness = 4; spot.Angle = 50; spot.Shadows = true; spot.Face = Enum.NormalId.Front; spot.Parent = h
end
local t = 0
game:GetService("RunService"):BindToRenderStep("Leak", 10001, function(dt)
	t += dt
	local L = game:GetService("Lighting")
	L.ClockTime = CLOCK; L.Ambient = Color3.new(); L.OutdoorAmbient = CLOCK > 6 and CLOCK < 18 and Color3.fromRGB(128, 128, 128) or Color3.new()
	if CLOCK > 6 and CLOCK < 18 then L.Brightness = 3 end
	cam.CFrame = base * CFrame.lookAt(Vector3.new(-3, 6, 8), Vector3.new(-14, 4, -8))
	if spot then
		spot.Parent.CFrame = base * CFrame.lookAt(Vector3.new(-4, 5, 7), Vector3.new(-12 + 8 * math.sin(t * 2), 5, -9))
	end
end)
