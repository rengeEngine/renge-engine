--!strict
-- The film-like curve, in the client of any place: a dark room with spheres of
-- eight colours in three rows, each row lit four times as strongly as the one
-- below it, and glowing bars of the same colours. ON is Lighting.FilmCurve.
local Lighting = game:GetService("Lighting")
local RunService = game:GetService("RunService")
local ON = true

local at = CFrame.new(1000, 500, 1000)
local folder = Instance.new("Folder")
folder.Name = "FilmCheck"
folder.Parent = workspace

local function part(size: Vector3, where: CFrame, color: Color3, material: Enum.Material?): Part
	local p = Instance.new("Part")
	p.Anchored = true
	p.Size = size
	p.CFrame = at * where
	p.Color = color
	p.Material = material or Enum.Material.SmoothPlastic
	p.Parent = folder
	return p
end

local grey = Color3.fromRGB(90, 90, 90)
part(Vector3.new(50, 40, 1), CFrame.new(0, 14, -6), grey)
part(Vector3.new(50, 1, 40), CFrame.new(0, -4, 10), grey)
part(Vector3.new(50, 1, 40), CFrame.new(0, 32, 10), grey)
for side = -1, 1, 2 do
	part(Vector3.new(1, 40, 40), CFrame.new(side * 25, 14, 10), grey)
end
part(Vector3.new(50, 40, 1), CFrame.new(0, 14, 30), grey)

local colors = {
	Color3.fromRGB(220, 40, 30),
	Color3.fromRGB(240, 130, 40),
	Color3.fromRGB(230, 200, 60),
	Color3.fromRGB(70, 180, 70),
	Color3.fromRGB(60, 170, 200),
	Color3.fromRGB(50, 80, 210),
	Color3.fromRGB(224, 172, 130),
	Color3.fromRGB(235, 235, 235),
}
for i, color in colors do
	local x = (i - 4.5) * 5
	for row = 1, 3 do
		local ball = part(Vector3.new(3.6, 3.6, 3.6), CFrame.new(x, row * 7 - 6, 0), color)
		ball.Shape = Enum.PartType.Ball
		local lamp = part(Vector3.new(0.2, 0.2, 0.2), CFrame.new(x + 1.5, row * 7 - 3, 5), color)
		lamp.Transparency = 1
		local light = Instance.new("PointLight")
		light.Range = 9
		light.Brightness = 0.5 * 4 ^ (row - 1)
		light.Parent = lamp
	end
	part(Vector3.new(3.6, 0.8, 0.4), CFrame.new(x, 22, 0), color, Enum.Material.Neon)
end

RunService.RenderStepped:Connect(function()
	local camera = workspace.CurrentCamera
	if not camera then
		return
	end
	camera.CameraType = Enum.CameraType.Scriptable
	camera.FieldOfView = 60
	camera.CFrame = at * CFrame.lookAt(Vector3.new(0, 11, 27), Vector3.new(0, 11, 0))
	-- (each frame: a place's own scripts may set them too)
	local settings = Lighting :: any
	settings.FilmCurve = ON
	Lighting.ClockTime = 0
	Lighting.Ambient = Color3.new(0, 0, 0)
	Lighting.OutdoorAmbient = Color3.new(0, 0, 0)
	Lighting.EnvironmentDiffuseScale = 0
	Lighting.EnvironmentSpecularScale = 0
end)
