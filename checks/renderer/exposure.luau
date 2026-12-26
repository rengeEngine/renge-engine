--!strict
-- Exposure that adapts, in the client of any place: a hall with one weak lamp,
-- and a doorway into the sun. ON is Lighting.AutoExposure. VIEW: 1 in the hall,
-- 2 from the hall at the doorway, 3 outside, 4 from outside into the hall,
-- 5 walks from the hall into the sun and back, eight seconds each way.
local Lighting = game:GetService("Lighting")
local RunService = game:GetService("RunService")
local ON = true
local VIEW = 1

local at = CFrame.new(1000, 500, 1000)
local folder = Instance.new("Folder")
folder.Name = "ExposureCheck"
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

-- The ground outside, and what stands on it.
part(Vector3.new(400, 1, 400), CFrame.new(0, -0.5, 0), Color3.fromRGB(150, 140, 120), Enum.Material.Concrete)
part(Vector3.new(6, 6, 6), CFrame.new(-10, 3, -70), Color3.fromRGB(200, 60, 50))
part(Vector3.new(6, 10, 6), CFrame.new(9, 5, -78), Color3.fromRGB(235, 235, 230))
part(Vector3.new(8, 4, 8), CFrame.new(1, 2, -92), Color3.fromRGB(50, 100, 180))
part(Vector3.new(60, 16, 2), CFrame.new(0, 8, -110), Color3.fromRGB(150, 90, 70), Enum.Material.Brick)

-- The hall: 16 wide, 12 high, 60 long, open toward -Z.
local grey = Color3.fromRGB(150, 145, 140)
part(Vector3.new(16, 0.2, 60), CFrame.new(0, 0.1, 0), Color3.fromRGB(110, 90, 70), Enum.Material.WoodPlanks)
part(Vector3.new(20, 2, 64), CFrame.new(0, 13, 0), grey)
part(Vector3.new(2, 12, 64), CFrame.new(-9, 6, 0), grey, Enum.Material.Brick)
part(Vector3.new(2, 12, 64), CFrame.new(9, 6, 0), grey, Enum.Material.Brick)
part(Vector3.new(20, 14, 2), CFrame.new(0, 7, 32), grey)
part(Vector3.new(5, 12, 2), CFrame.new(-5.5, 6, -31), grey)
part(Vector3.new(5, 12, 2), CFrame.new(5.5, 6, -31), grey)
part(Vector3.new(6, 3, 2), CFrame.new(0, 10.5, -31), grey)
part(Vector3.new(4, 4, 4), CFrame.new(-5, 2.2, 16), Color3.fromRGB(60, 110, 170))
part(Vector3.new(3, 6, 3), CFrame.new(5, 3.2, 20), Color3.fromRGB(190, 170, 60))
local lamp = part(Vector3.new(1, 0.4, 1), CFrame.new(0, 11.8, 18), Color3.fromRGB(255, 220, 170), Enum.Material.Neon)
lamp.CastShadow = false
local light = Instance.new("PointLight")
light.Range = 24
light.Brightness = 0.8
light.Color = Color3.fromRGB(255, 220, 170)
light.Shadows = true
light.Parent = lamp

local settings = Lighting :: any
settings.AutoExposure = ON

local views = {
	CFrame.lookAt(Vector3.new(2, 6, 2), Vector3.new(-1, 4, 30)),
	CFrame.lookAt(Vector3.new(0, 6, 20), Vector3.new(0, 5, -40)),
	CFrame.lookAt(Vector3.new(0, 7, -40), Vector3.new(0, 4, -100)),
	CFrame.lookAt(Vector3.new(0, 6, -62), Vector3.new(0, 5, 0)),
}
local started = os.clock()
RunService.RenderStepped:Connect(function()
	local camera = workspace.CurrentCamera
	if not camera then
		return
	end
	camera.CameraType = Enum.CameraType.Scriptable
	local view = views[VIEW]
	if not view then
		local way = 1 - math.abs((os.clock() - started) / 8 % 2 - 1)
		view = CFrame.lookAt(Vector3.new(0, 6, 24 - 74 * way), Vector3.new(0, 5, -100))
	end
	camera.CFrame = at * view
	-- (each frame: a place's own scripts may set them too)
	Lighting.ClockTime = 13
	Lighting.Brightness = 3
	Lighting.ExposureCompensation = 0
	Lighting.Ambient = Color3.new(0, 0, 0)
	Lighting.OutdoorAmbient = Color3.fromRGB(128, 128, 128)
	Lighting.EnvironmentDiffuseScale = 0
	Lighting.EnvironmentSpecularScale = 1
end)
