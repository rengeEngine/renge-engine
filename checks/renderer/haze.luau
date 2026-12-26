--!strict
-- Haze and light beams, in the client of any place: a dark room with a spot
-- light behind bars, a lamp in a ball of haze, and a room the sun looks into.
-- VIEW picks the camera: 1 the bars, 2 the sun, 3 both from outside.
local Lighting = game:GetService("Lighting")
local RunService = game:GetService("RunService")
local VIEW = 1

-- (turned so the windows look at the afternoon sun)
local at = CFrame.new(1000, 500, 1000) * CFrame.Angles(0, math.pi, 0)
local folder = Instance.new("Folder")
folder.Name = "HazeCheck"
folder.Parent = workspace

local function part(name: string, size: Vector3, offset: CFrame, color: Color3?): Part
	local p = Instance.new("Part")
	p.Name = name
	p.Anchored = true
	p.Size = size
	p.CFrame = at * offset
	p.Color = color or Color3.fromRGB(150, 145, 138)
	p.Material = Enum.Material.SmoothPlastic
	p.Parent = folder
	return p
end

local function haze(host: Instance, density: number, beams: number)
	local h = Instance.new("Haze" :: any) :: any
	h.Density = density
	h.LightBeams = beams
	h.Fade = 2
	h.Parent = host
end

-- Two rooms side by side, 40 wide, 16 high, 40 deep.
for i, x in { -21, 21 } do
	part("Floor", Vector3.new(42, 1, 42), CFrame.new(x, -0.5, 0))
	part("Roof", Vector3.new(42, 1, 42), CFrame.new(x, 16.5, 0))
	part("Back", Vector3.new(42, 16, 1), CFrame.new(x, 8, -20.5))
end
part("Middle", Vector3.new(1, 16, 42), CFrame.new(0, 8, 0))
part("Left", Vector3.new(1, 16, 42), CFrame.new(-41.5, 8, 0))
-- The right wall has three windows for the sun.
part("Sill", Vector3.new(1, 5, 42), CFrame.new(41.5, 2.5, 0))
part("Lintel", Vector3.new(1, 3, 42), CFrame.new(41.5, 14.5, 0))
for _, z in { -19, -9, 1, 11, 19.5 } do
	part("Post", Vector3.new(1, 8, 5), CFrame.new(41.5, 9, z))
end

-- Bars in front of a spot light.
for i = 0, 6 do
	part("Bar", Vector3.new(1, 14, 1), CFrame.new(-34, 7, -9 + i * 3), Color3.fromRGB(60, 60, 65))
end
local lamp = part("Lamp", Vector3.new(1, 1, 1), CFrame.new(-39.5, 9, 0) * CFrame.Angles(0, -math.pi / 2, 0))
lamp.CastShadow = false
local spot = Instance.new("SpotLight")
spot.Range = 60
spot.Angle = 95
spot.Brightness = 6
spot.Color = Color3.fromRGB(255, 214, 160)
spot.Shadows = true
spot.Parent = lamp

local function area(size: Vector3, offset: CFrame, shape: Enum.PartType): Part
	local p = part("Haze area", size, offset)
	p.Shape = shape
	p.Transparency = 1
	p.CanCollide = false
	p.CanQuery = false
	p.CastShadow = false
	return p
end
haze(area(Vector3.new(41, 16, 40), CFrame.new(-21, 8, 0), Enum.PartType.Block), 0.3, 1)
haze(area(Vector3.new(41, 16, 40), CFrame.new(21, 8, 0), Enum.PartType.Block), 0.3, 1)
local ball = area(Vector3.new(10, 10, 10), CFrame.new(-8, 5, 30), Enum.PartType.Ball)
haze(ball, 0.7, 1)
local glow = Instance.new("PointLight")
glow.Range = 14
glow.Brightness = 3
glow.Color = Color3.fromRGB(120, 170, 255)
glow.Parent = ball

local views = {
	CFrame.lookAt(Vector3.new(-19, 9, 27), Vector3.new(-22, 7, 0)),
	CFrame.lookAt(Vector3.new(6, 8, 24), Vector3.new(28, 6, -4)),
	CFrame.lookAt(Vector3.new(0, 16, 72), Vector3.new(0, 7, 0)),
}
local camera = workspace.CurrentCamera :: Camera
RunService:BindToRenderStep("HazeCheck", 20001, function()
	Lighting.ClockTime = 15.5
	Lighting.Brightness = 3
	Lighting.Ambient = Color3.fromRGB(12, 13, 16)
	Lighting.OutdoorAmbient = Color3.fromRGB(70, 75, 85)
	camera.CameraType = Enum.CameraType.Scriptable
	camera.CFrame = at * views[VIEW]
	camera.FieldOfView = 70
end)
