workspace:SetAttribute('View', 1)
-- A gray wall with lamps in front of it, in a dark place high above the scenes.
-- Top: point lamps 1, 2, 4 and 8 studs from the wall. Bottom: spot lights at 30,
-- 60, 90 and 120 degrees, 10 studs from it. For Soft, build the scenes with that LightingStyle.
local base = CFrame.new(1000, 500, 1000)
local function box(size, at, color)
	local p = Instance.new("Part")
	p.Anchored = true; p.Size = size; p.CFrame = base * CFrame.new(at); p.Color = color; p.Material = Enum.Material.SmoothPlastic; p.Parent = workspace
	return p
end
local gray = Color3.new(0.6, 0.6, 0.6)
box(Vector3.new(120, 60, 2), Vector3.new(0, 0, -1), gray)
for i, away in {1, 2, 4, 8} do
	local x = -45 + (i - 1) * 30
	local l = Instance.new("PointLight"); l.Range = 16; l.Brightness = 1
	l.Parent = box(Vector3.new(0.3, 0.3, 0.3), Vector3.new(x, 14, away), gray)
	local s = Instance.new("SpotLight"); s.Range = 24; s.Brightness = 1.5; s.Angle = 30 * i; s.Face = Enum.NormalId.Front
	s.Parent = box(Vector3.new(0.3, 0.3, 0.3), Vector3.new(x, -14, 10), gray)
end
local cam = workspace.CurrentCamera
game:GetService("RunService"):BindToRenderStep("Lamps", 10001, function()
	local L = game:GetService("Lighting")
	L.ClockTime = 0; L.Brightness = 0; L.Ambient = Color3.new(); L.OutdoorAmbient = Color3.new()
	cam.CFrame = base * CFrame.lookAt(Vector3.new(0, 0, 55), Vector3.zero)
end)
