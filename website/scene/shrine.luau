-- The lotus shrine at the top of the website, built from code: run it in the client of an empty place.
--   renge-player empty.renge --play --luau client website/scene/shrine.luau@5
-- VIEW picks the camera: 1 the page's opening picture, 2 the same for phones, 3 a lotus close up.
local VIEW = 1
local AssetService = game:GetService("AssetService")
local Lighting = game:GetService("Lighting")
local RunService = game:GetService("RunService")
local rgb, V, M = Color3.fromRGB, Vector3.new, Enum.Material
local rng = Random.new(7)
local root = Instance.new("Folder") root.Name = "Shrine" root.Parent = workspace

local function part(size, cf, color, material, props)
	local p = Instance.new("Part")
	p.Anchored = true p.Size = size p.CFrame = cf p.Color = color p.Material = material or M.SmoothPlastic
	for k, v in props or {} do p[k] = v end
	p.Parent = root
	return p
end
local function shader(host, source, attributes)
	local s = Instance.new("Shader")
	for k, v in attributes or {} do s:SetAttribute(k, v) end
	s.Source = source
	s.Parent = host
end

local function lit(p, color, power)
	shader(p, "fn surface(in: SurfaceInput) -> Surface { var s = part_surface(in); s.emission = params.C * params.P; s.color = vec3f(0.0); s.roughness = 1.0; return s; }", { C = color, P = power or 1 })
	return p
end
-- One lotus: rings of pointed, cupped petals, both sides.
local function lotusMesh()
	local m = AssetService:CreateEditableMesh()
	local rings = { { 10, 1.62, 1.06, 0.12 }, { 10, 1.2, 1.04, 0.1 }, { 8, 0.82, .96, 0.08 }, { 6, 0.45, .8, 0.04 } }
	for r, ring in rings do
		local n, tilt, len, base = table.unpack(ring)
		for i = 1, n do
			local turn = CFrame.Angles(0, (i + r * .5) / n * math.pi * 2, 0)
			for side = 1, -1, -2 do
				local grid = {}
				for a = 0, 12 do
					local v = a / 12
					grid[a] = {}
					local w = .27 * math.sin(math.pi * v ^ .78) ^ .8 * (1 - .25 * v) + (1 - v) * .05
					if a == 12 then w = 0.002 end
					local bend = tilt * (1 - .42 * v)
					local out = base + math.sin(bend) * v * len
					local up = math.cos(bend) * v * len
					for b = -4, 4 do
						local u = b / 4
						local cup = (u * u) * w * .55
						local p = turn * V(u * w, up + cup * math.sin(bend) + side * .004, out - cup * math.cos(bend))
						local id = m:AddVertex(p)
						grid[a][b] = { id, m:AddColor(rgb(255, 214, 224):Lerp(rgb(236, 72, 128), v ^ 1.7), 1) }
					end
				end
				for a = 0, 11 do for b = -4, 3 do
					local q = { grid[a][b], grid[a][b + 1], grid[a + 1][b + 1], grid[a + 1][b] }
					local function tri(x, y, z)
						if side < 0 then y, z = z, y end
						local f = m:AddTriangle(x[1], y[1], z[1])
						m:SetFaceColors(f, { x[2], y[2], z[2] })
					end
					tri(q[1], q[2], q[3]) tri(q[1], q[3], q[4])
				end end
			end
		end
	end
	return m
end
local function padMesh()
	local m = AssetService:CreateEditableMesh()
	local c = m:AddVertex(V(0, 0, 0))
	local prev
	for i = 0, 40 do
		local a = i / 40 * math.pi * 1.88
		local ids = {}
		for j, r in { .5, .92, 1 } do ids[j] = m:AddVertex(V(math.cos(a) * r, j == 3 and .05 or .012 * j, math.sin(a) * r)) end
		if prev then
			m:AddTriangle(c, ids[1], prev[1])
			for j = 1, 2 do m:AddTriangle(prev[j], ids[j], ids[j + 1]) m:AddTriangle(prev[j], ids[j + 1], prev[j + 1]) end
		end
		prev = ids
	end
	return m
end
local lotus = AssetService:CreateMeshPartAsync(Content.fromObject(lotusMesh()))
local pad = AssetService:CreateMeshPartAsync(Content.fromObject(padMesh()))
local lotusSize, padSize = lotus.Size, pad.Size

local PETAL = [[
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    s.roughness = 0.45;
    let edge = fresnel(in.normal, in.view, 2.0);
    s.emission = in.color * params.Glow * (0.8 + 0.6 * edge);
    return s;
}]]
local function flower(x, z, size, glow, light)
	local f = lotus:Clone()
	f.Anchored = true f.Size = lotusSize * size f.Color = Color3.new(1, 1, 1)
	f.CFrame = CFrame.new(x, .1, z) * CFrame.Angles(rng:NextNumber(-.08, .08), rng:NextNumber(0, 6), 0)
	f.Parent = root
	shader(f, PETAL, { Glow = glow })
	lit(part(V(.3, .3, .3) * size, CFrame.new(x, size * .2, z), rgb(255, 196, 92), nil, { Shape = "Ball", CastShadow = false }), rgb(235, 150, 60), .9)
	if light then
		local h = part(V(.1, .1, .1), CFrame.new(x, size * 1.1, z), rgb(0, 0, 0), M.SmoothPlastic, { Transparency = 1 })
		local l = Instance.new("PointLight") l.Color = rgb(255, 120, 165) l.Range = 10 + size * 3 l.Brightness = light l.Shadows = false l.Parent = h
	end
end
local function leaf(x, z, size)
	local p = pad:Clone()
	p.Anchored = true p.Size = padSize * V(size, size * .8, size) p.Color = rgb(34, 74, 58):Lerp(rgb(66, 92, 60), rng:NextNumber())
	p.Material = M.SmoothPlastic
	p.CFrame = CFrame.new(x, .12, z) * CFrame.Angles(0, rng:NextNumber(0, 6.3), 0)
	p.Parent = root
end

-- Water
local water = part(V(130, 1, 190), CFrame.new(0, -.5, -20), rgb(30, 22, 36), M.SmoothPlastic, { Reflectance = .5 })
shader(water, [[
fn wave(p: vec2f) -> f32 {
    return noise(p * 0.55 + vec2f(TIME * 0.25, TIME * 0.12)) + 0.45 * noise(p * 1.7 - vec2f(TIME * 0.2, TIME * 0.32));
}
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let p = in.world_position.xz;
    let e = 0.08;
    let h = wave(p);
    let g = vec2f(wave(p + vec2f(e, 0.0)) - h, wave(p + vec2f(0.0, e)) - h) / e;
    if (in.normal.y > 0.5) { s.normal = normalize(vec3f(-g.x * 0.07, 1.0, -g.y * 0.11)); }
    s.color = vec3f(0.035, 0.022, 0.045);
    s.roughness = 0.05;
    s.metalness = 0.0;
    return s;
}]])

-- The far wall with a round gate
local STONE, DARK, WOOD = rgb(150, 132, 142), rgb(92, 78, 92), rgb(84, 48, 48)
local R, CY, Z = 14, 15.5, -46
local step = .5
for i = -120, 119 do
	local x = (i + .5) * step
	if math.abs(x) >= R then continue end
	local h = math.sqrt(R * R - x * x)
	part(V(step, 40 - CY - h, 3), CFrame.new(x, (40 + CY + h) / 2, Z), STONE, M.Concrete)
	if CY - h > 0 then part(V(step, CY - h, 3), CFrame.new(x, (CY - h) / 2, Z), STONE, M.Concrete) end
end
for s = -1, 1, 2 do part(V(50, 40, 3), CFrame.new(s * (R + 25), 20, Z), STONE, M.Concrete) end
for i = 0, 71 do
	local a = i / 72 * math.pi * 2
	part(V(1.35, 1.3, 4.2), CFrame.new(math.cos(a) * (R + .3), CY + math.sin(a) * (R + .3), Z) * CFrame.Angles(0, 0, a + math.pi / 2), WOOD, M.Wood)
end
-- Behind it: the low sun, haze and hills
lit(part(V(1, 40, 40), CFrame.new(4, 17, -200) * CFrame.Angles(0, math.pi / 2, 0), rgb(0,0,0), nil, { Shape = "Cylinder", CastShadow = false }), rgb(255, 214, 190), 1.5)
local sky = part(V(520, 260, 1), CFrame.new(0, 60, -260), rgb(0, 0, 0), nil, { CastShadow = false })
shader(sky, [[fn surface(in: SurfaceInput) -> Surface { var s = part_surface(in); let h = clamp((in.world_position.y - 2.0) / 75.0, 0.0, 1.0); let c = mix(vec3f(1.0, 0.56, 0.44), mix(vec3f(0.86, 0.34, 0.46), vec3f(0.36, 0.17, 0.36), smoothstep(0.35, 1.0, h)), smoothstep(0.0, 0.5, h)); s.emission = c; s.color = vec3f(0.0); s.roughness = 1.0; return s; }]])
for i, h in { { -58, 30, 80, -190, rgb(140, 62, 92) }, { 62, 36, 96, -185, rgb(130, 56, 86) }, { 4, 15, 110, -170, rgb(112, 50, 80) }, { -30, 12, 70, -150, rgb(88, 40, 66) }, { 34, 10, 60, -145, rgb(80, 36, 60) } } do
	local p = part(V(h[3], h[2] * 2, 20), CFrame.new(h[1], 0, h[4]), h[5], M.SmoothPlastic, { CastShadow = false })
	local m = Instance.new("SpecialMesh") m.MeshType = Enum.MeshType.Sphere m.Parent = p
	shader(p, "fn surface(in: SurfaceInput) -> Surface { var s = part_surface(in); s.emission = params.C; s.color = vec3f(0.0); s.roughness = 1.0; return s; }", { C = h[5] })
end

-- Side walls, roof beams, pillars
for s = -1, 1, 2 do
	part(V(3, 40, 130), CFrame.new(s * 38, 20, 15), DARK, M.Concrete)
	for i = 0, 4 do
		local z = 32 - i * 17
		part(V(34, 4.4, 4.4), CFrame.new(s * 24, 17, z) * CFrame.Angles(0, 0, math.pi / 2), WOOD:Lerp(rgb(120, 52, 62), .6), M.Wood, { Shape = "Cylinder" })
		part(V(7, 2.4, 7), CFrame.new(s * 24, .8, z), STONE, M.Limestone)
		part(V(5.6, .8, 5.6), CFrame.new(s * 24, 2.4, z), STONE, M.Limestone)
		part(V(6.4, 2, 6.4), CFrame.new(s * 24, 33, z), WOOD, M.Wood)
		if i % 2 == 1 or i == 0 then
			local at = V(s * 17.5, 17 - (i == 0 and 0 or 1), z - 6)
			part(V(.15, 18, .15), CFrame.new(at + V(0, 10.8, 0)), rgb(20, 16, 20))
			lit(part(V(2.2, 3.2, 2.2), CFrame.new(at), rgb(0,0,0), nil, { CastShadow = false }), rgb(255, 158, 88), 1.15)
			for _, y in { -1.8, 1.8 } do part(V(2.9, .4, 2.9), CFrame.new(at + V(0, y, 0)), rgb(40, 24, 28), M.Wood, { CastShadow = false }) end
			for a = -1, 1, 2 do for b = -1, 1, 2 do part(V(.25, 3.4, .25), CFrame.new(at + V(a * 1.15, 0, b * 1.15)), rgb(40, 24, 28), M.Wood, { CastShadow = false }) end end
			local h = part(V(.1, .1, .1), CFrame.new(at), rgb(0, 0, 0), nil, { Transparency = 1, CastShadow = false })
			local l = Instance.new("PointLight") l.Color = rgb(255, 150, 92) l.Range = 26 l.Brightness = 1.1 l.Shadows = true l.Parent = h
		end
	end
end
for i = 0, 4 do part(V(76, 3, 3), CFrame.new(0, 35, 32 - i * 17), WOOD, M.Wood) end
part(V(80, 2, 130), CFrame.new(0, 40, 15), rgb(48, 30, 36), M.WoodPlanks)

-- Stepping stones to the gate
for i = 0, 7 do
	part(V(1.1, 6.6 - i * .1, 6.6 - i * .1), CFrame.new(math.sin(i * 1.7) * 1.6, .1, 22 - i * 9) * CFrame.Angles(0, i, math.pi / 2), rgb(120, 108, 118), M.Slate, { Shape = "Cylinder" })
end

flower(9.5, 21, 5.4, .5, 2.2)
flower(-7.5, 8, 3.4, .42, 1.6)
flower(-15, 19, 2.6, .4, 1.2)
flower(12.5, -6, 3, .4, 1.4)
flower(-13, -14, 2.8, .4, 1.2)
flower(17, 9, 2.4, .4, 1)
flower(10, -26, 2.6, .4, 1)
flower(-8, -32, 2.4, .4, 1)
for i = 1, 64 do
	local x, z = rng:NextNumber(-21, 21), rng:NextNumber(-42, 34)
	if math.abs(x) > 5.5 then leaf(x, z, rng:NextNumber(1.3, 3.1)) end
end
for i = 1, 60 do
	local d = rng:NextNumber(.06, .14)
	part(V(d, d, d), CFrame.new(rng:NextNumber(-22, 22), rng:NextNumber(1, 20), rng:NextNumber(-40, 26)), rgb(255, 176, 170), M.Neon, { Shape = "Ball", CastShadow = false })
end

local fill = part(V(.1, .1, .1), CFrame.new(5, 8, 36), rgb(0, 0, 0), nil, { Transparency = 1, CastShadow = false })
local soft = Instance.new("PointLight") soft.Color = rgb(255, 170, 190) soft.Range = 24 soft.Brightness = 1.3 soft.Shadows = false soft.Parent = fill
-- Light from the gate, through the haze
local lamp = part(V(.2, .2, .2), CFrame.lookAt(V(6, 40, -96), V(-1, 1, 6)), rgb(0, 0, 0), nil, { Transparency = 1, CastShadow = false })
local sun = Instance.new("SpotLight") sun.Range = 180 sun.Angle = 46 sun.Brightness = 9 sun.Color = rgb(255, 150, 140) sun.Shadows = true sun.Face = Enum.NormalId.Front sun.Parent = lamp
local air = part(V(76, 40, 112), CFrame.new(0, 18, -4), rgb(0, 0, 0), nil, { Transparency = 1, CastShadow = false, CanCollide = false })
local haze = Instance.new("Haze") haze.Density = .035 haze.LightBeams = .5 haze.Color = rgb(220, 150, 180) haze.Clumps = .25 haze.Fade = 3 haze.Parent = air

local player = game:GetService("Players").LocalPlayer
local camera = workspace.CurrentCamera
local t = 0
RunService:BindToRenderStep("Shrine", 20001, function(dt)
	t += dt
	Lighting.ClockTime = 0 Lighting.Brightness = 0
	Lighting.Ambient = rgb(34, 22, 36) Lighting.OutdoorAmbient = rgb(40, 24, 40)
	Lighting.EnvironmentDiffuseScale = 0 Lighting.EnvironmentSpecularScale = 1
	camera.CameraType = Enum.CameraType.Scriptable
	local a = t * math.pi * 2 / 10
	if VIEW == 1 then
		camera.FieldOfView = 50
		camera.CFrame = CFrame.lookAt(V(-1 + math.sin(a) * .8, 5.4 + math.cos(a) * .25, 46), V(-15 + math.sin(a) * .3, 11.5, -30))
	elseif VIEW == 2 then
		camera.FieldOfView = 62
		camera.CFrame = CFrame.lookAt(V(-1, 6, 48), V(7, 1, -30))
	else
		camera.FieldOfView = 36
		camera.CFrame = CFrame.lookAt(V(2, 4.6, 34), V(8.6, 2.2, 21))
	end
	local c = player.Character
	local ff = c and c:FindFirstChildOfClass("ForceField") if ff then ff:Destroy() end
	local r = c and c:FindFirstChild("HumanoidRootPart")
	if r then r.Anchored = true r.CFrame = CFrame.new(math.sin(3 * 1.7) * 1.6, 3.6, -5) end
end)
pcall(function() Lighting.FilmCurve = true end)
