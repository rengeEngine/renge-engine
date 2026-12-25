--!strict
-- Shows one of the five scenes: World's View attribute says which (1 to 5).
-- 6 is scene 4 again with the camera rushing through it.

local Lighting = game:GetService("Lighting")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

type View = { from: Vector3, to: Vector3, clock: number, brightness: number, ambient: Color3, outdoor: Color3, fog: number? }

local rgb = Color3.fromRGB
local DARK = rgb(6, 6, 8)
local views: { View } = {
	{ from = Vector3.new(17, 106, 74), to = Vector3.new(13, 103, 30), clock = 0, brightness = 0, ambient = DARK, outdoor = DARK },
	{ from = Vector3.new(1980, 108, 26), to = Vector3.new(2006, 106, -26), clock = 15.2, brightness = 3, ambient = rgb(70, 74, 84), outdoor = rgb(120, 128, 140) },
	{ from = Vector3.new(4001, 110, 28), to = Vector3.new(4000, 103, -8), clock = 0, brightness = 0, ambient = rgb(18, 18, 20), outdoor = DARK },
	{ from = Vector3.new(6004, 108, 26), to = Vector3.new(5999, 108, -60), clock = 0, brightness = 0, ambient = rgb(10, 9, 8), outdoor = DARK },
	{ from = Vector3.new(8000, 109, 34), to = Vector3.new(8000, 107, -20), clock = 0, brightness = 0, ambient = rgb(16, 17, 20), outdoor = DARK },
}

local camera = workspace.CurrentCamera
local clock = 0

local function show()
	local n = workspace:GetAttribute("View") :: number? or 1
	local v = views[if n == 6 then 4 else n]
	Lighting.ClockTime = v.clock
	Lighting.Brightness = v.brightness
	Lighting.Ambient = v.ambient
	Lighting.OutdoorAmbient = v.outdoor
	Lighting.GlobalShadows = true
	Lighting.EnvironmentDiffuseScale = if n == 2 then 1 else 0
	Lighting.EnvironmentSpecularScale = 1
	camera.CameraType = Enum.CameraType.Scriptable
	camera.FieldOfView = 70
	local at = CFrame.lookAt(v.from, v.to)
	if n == 6 then
		-- 80 studs a second down the hall, turning a little
		at = CFrame.new(6000, 107, 24 - clock * 80 % 110) * CFrame.Angles(0, math.sin(clock * 3) * 0.35, 0)
	end
	camera.CFrame = at
end

RunService:BindToRenderStep("View", 10000, function(dt)
	clock += dt
	show()
end)

-- The player isn't part of the picture.
local function hide(character: Model)
	local root = character:WaitForChild("HumanoidRootPart") :: BasePart
	root.Anchored = true
	character:PivotTo(CFrame.new(-500, 500, 0))
end
local me = Players.LocalPlayer
if me.Character then
	hide(me.Character)
end
me.CharacterAdded:Connect(hide)
game:GetService("StarterGui"):SetCoreGuiEnabled(Enum.CoreGuiType.All, false)
