--!strict
-- First-person arms at a wall, in the client of any place: arms and a gun with
-- a sign, a scope, a beam and sparks, their front half inside the wall.
-- FRONT marks them DrawInFront. VIEW: 1 at the wall, 2 in the open.
local RunService = game:GetService("RunService")
local FRONT = true
local VIEW = 1

local at = CFrame.new(1000, 500, 1000)
local folder = Instance.new("Folder")
folder.Name = "ArmsCheck"
folder.Parent = workspace

local function part(parent: Instance, size: Vector3, where: CFrame, color: Color3, material: Enum.Material?): Part
	local p = Instance.new("Part")
	p.Anchored = true
	p.CanCollide = false
	p.CanQuery = false
	p.CanTouch = false
	p.Size = size
	p.CFrame = where
	p.Color = color
	p.Material = material or Enum.Material.SmoothPlastic
	p.Parent = parent
	return p
end

-- A room 40 wide, 14 high and 40 deep, a lamp on its ceiling.
local grey = Color3.fromRGB(170, 160, 150)
part(folder, Vector3.new(42, 1, 42), at * CFrame.new(0, -0.5, 0), grey, Enum.Material.WoodPlanks)
part(folder, Vector3.new(42, 1, 42), at * CFrame.new(0, 14.5, 0), grey)
part(folder, Vector3.new(42, 14, 1), at * CFrame.new(0, 7, -20.5), Color3.fromRGB(150, 90, 70), Enum.Material.Brick)
part(folder, Vector3.new(42, 14, 1), at * CFrame.new(0, 7, 20.5), grey)
part(folder, Vector3.new(1, 14, 42), at * CFrame.new(-20.5, 7, 0), grey)
part(folder, Vector3.new(1, 14, 42), at * CFrame.new(20.5, 7, 0), grey)
part(folder, Vector3.new(3, 3, 3), at * CFrame.new(-6, 1.5, -10), Color3.fromRGB(60, 110, 170))
local lamp = part(folder, Vector3.new(1, 0.4, 1), at * CFrame.new(3, 13.7, -13), Color3.new(1, 1, 1), Enum.Material.Neon)
lamp.CastShadow = false
local light = Instance.new("PointLight")
light.Range = 45
light.Brightness = 2.5
light.Shadows = true
light.Parent = lamp

-- The arms, about the camera: right, up, toward the player.
local arms = Instance.new("Model")
arms.Name = "Arms";
(arms :: any).DrawInFront = FRONT
arms.Parent = folder
local held: { [Part]: CFrame } = {}
local function piece(size: Vector3, offset: CFrame, color: Color3, material: Enum.Material?): Part
	local p = part(arms, size, offset, color, material)
	held[p] = offset
	return p
end
local skin = Color3.fromRGB(224, 172, 130)
local steel = Color3.fromRGB(70, 74, 82)
piece(Vector3.new(0.5, 0.5, 2), CFrame.new(0.95, -1, -1.2) * CFrame.Angles(0.12, 0.1, 0), skin)
piece(Vector3.new(0.5, 0.5, 2.2), CFrame.new(-0.35, -1.05, -1.7) * CFrame.Angles(0.1, -0.42, 0), skin)
local body = piece(Vector3.new(0.28, 0.42, 1.8), CFrame.new(0.75, -0.65, -2.4), steel, Enum.Material.Metal)
piece(Vector3.new(0.14, 0.14, 1.4), CFrame.new(0.75, -0.55, -3.9), Color3.fromRGB(40, 40, 45), Enum.Material.Metal)
piece(Vector3.new(0.22, 0.6, 0.3), CFrame.new(0.75, -1.05, -1.9), Color3.fromRGB(110, 70, 40), Enum.Material.Wood)
local glass = piece(Vector3.new(0.24, 0.24, 0.06), CFrame.new(0.75, -0.28, -2.2), Color3.fromRGB(120, 200, 255), Enum.Material.Glass)
glass.Transparency = 0.5
local muzzle = piece(Vector3.new(0.2, 0.2, 0.1), CFrame.new(0.75, -0.55, -4.65), Color3.fromRGB(255, 180, 60), Enum.Material.Neon)

local sign = Instance.new("SurfaceGui")
sign.Face = Enum.NormalId.Back
sign.CanvasSize = Vector2.new(80, 120)
sign.Parent = body
local label = Instance.new("TextLabel")
label.Size = UDim2.fromScale(1, 1)
label.BackgroundColor3 = Color3.fromRGB(20, 60, 20)
label.TextColor3 = Color3.fromRGB(120, 255, 120)
label.TextScaled = true
label.Text = "30"
label.Parent = sign

local sparks = Instance.new("ParticleEmitter")
sparks.Rate = 60
sparks.Lifetime = NumberRange.new(0.3)
sparks.Speed = NumberRange.new(2)
sparks.SpreadAngle = Vector2.new(180, 180)
sparks.Size = NumberSequence.new(0.12)
sparks.Color = ColorSequence.new(Color3.fromRGB(255, 200, 80))
sparks.LightEmission = 1
sparks.Parent = muzzle
local a0, a1 = Instance.new("Attachment"), Instance.new("Attachment")
a0.Position = Vector3.new(-0.3, 0.3, 0)
a1.Position = Vector3.new(-0.9, 0.5, 0)
a0.Parent, a1.Parent = muzzle, muzzle
local beam = Instance.new("Beam")
beam.Attachment0, beam.Attachment1 = a0, a1
beam.Width0, beam.Width1 = 0.1, 0.1
beam.FaceCamera = true
beam.Color = ColorSequence.new(Color3.fromRGB(255, 60, 60))
beam.Parent = muzzle

local eye = if VIEW == 1 then CFrame.new(4, 5.5, -17.6) else CFrame.new(4, 5.5, -4)
RunService.RenderStepped:Connect(function()
	local camera = workspace.CurrentCamera :: Camera
	camera.CameraType = Enum.CameraType.Scriptable
	camera.FieldOfView = 70
	camera.CFrame = at * eye * CFrame.Angles(0, 0.12, 0)
	for p, offset in held do
		p.CFrame = camera.CFrame * offset
	end
end)
