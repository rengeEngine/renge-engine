--!strict
-- The five places the renderer is judged by, far apart from each other.
-- See ../../README.md. Everything stands still but scene 5, which moves by
-- the clock alone, so that two runs show the same thing at the same time.

local RunService = game:GetService("RunService")
local M = Enum.Material

local function rgb(r: number, g: number, b: number)
	return Color3.fromRGB(r, g, b)
end
local WHITE = Color3.new(1, 1, 1)

type Look = { material: Enum.Material, variant: string?, color: Color3? }

-- A block by its lowest corner and its size, so rooms are easy to lay out.
local function box(parent: Instance, at: Vector3, size: Vector3, look: Look): Part
	local p = Instance.new("Part")
	p.Anchored = true
	p.TopSurface = Enum.SurfaceType.Smooth
	p.BottomSurface = Enum.SurfaceType.Smooth
	p.Size = size
	p.Position = at + size / 2
	p.Material = look.material
	if look.variant then
		p.MaterialVariant = look.variant
	end
	p.Color = look.color or WHITE
	p.Parent = parent
	return p
end

local function shape(parent: Instance, kind: Enum.PartType, cf: CFrame, size: Vector3, look: Look): Part
	local p = box(parent, Vector3.zero, size, look)
	p.Shape = kind
	p.CFrame = cf
	return p
end

local function lamp(part: BasePart, kind: string, color: Color3, range: number, brightness: number, angle: number?): Light
	local l = Instance.new(kind) :: any
	l.Color = color
	l.Range = range
	l.Brightness = brightness
	l.Shadows = true
	if angle then
		l.Angle = angle
		l.Face = Enum.NormalId.Bottom
	end
	l.Parent = part
	return l
end

local function scene(name: string): Folder
	local f = Instance.new("Folder")
	f.Name = name
	f.Parent = workspace
	return f
end

local function sign(part: BasePart, face: Enum.NormalId, text: string, ink: Color3, paper: Color3?)
	local g = Instance.new("SurfaceGui")
	g.Face = face
	g.SizingMode = Enum.SurfaceGuiSizingMode.PixelsPerStud
	g.PixelsPerStud = 60
	g.LightInfluence = 1
	g.Parent = part
	local t = Instance.new("TextLabel")
	t.Size = UDim2.fromScale(1, 1)
	t.BackgroundTransparency = if paper then 0 else 1
	t.BackgroundColor3 = paper or WHITE
	t.Font = Enum.Font.GothamBold
	t.TextScaled = true
	t.TextColor3 = ink
	t.Text = text
	t.Parent = g
end

local CONCRETE: Look = { material = M.Concrete, color = rgb(150, 148, 142) }
local PLASTER: Look = { material = M.Plaster, color = rgb(168, 160, 142) }
local TILES: Look = { material = M.CeramicTiles, variant = "Bathroom tiles", color = rgb(205, 210, 200) }
local STEEL: Look = { material = M.Metal, variant = "Brushed steel" }
local RUST: Look = { material = M.CorrodedMetal, variant = "Rusty metal" }
local WOOD: Look = { material = M.WoodPlanks, color = rgb(120, 86, 58) }
local GLASS: Look = { material = M.Glass, color = rgb(200, 225, 220) }

-- 1. A dark room: one warm tube, a red wall and a green one to bounce light
-- off, a wet floor, a doorway into a room without any light.
do
	local f = scene("DarkRoom")
	local o = Vector3.new(0, 100, 0)
	local function b(x: number, y: number, z: number, sx: number, sy: number, sz: number, look: Look)
		return box(f, o + Vector3.new(x, y, z), Vector3.new(sx, sy, sz), look)
	end
	b(-1, -1, -1, 32, 1, 82, { material = M.Concrete, color = rgb(120, 118, 112) })
	b(-1, 12, -1, 32, 1, 82, CONCRETE)
	b(-1, 0, 0, 1, 12, 80, { material = M.Brick, color = rgb(142, 78, 66) })
	b(30, 0, 0, 1, 12, 80, { material = M.Plaster, color = rgb(70, 118, 74) })
	b(-1, 0, 80, 32, 12, 1, CONCRETE)
	b(-1, 0, -1, 32, 12, 1, CONCRETE)
	-- the wall with the doorway, and the unlit room behind it
	b(0, 0, 28, 11, 12, 1, TILES)
	b(17, 0, 28, 13, 12, 1, TILES)
	b(11, 9, 28, 6, 3, 1, TILES)
	b(10.4, 0, 27.6, 0.6, 9.4, 1.8, STEEL)
	b(17, 0, 27.6, 0.6, 9.4, 1.8, STEEL)
	b(10.4, 9, 27.6, 7.2, 0.6, 1.8, STEEL)
	-- wet patch: smooth and dark
	local wet = b(8, 0, 34, 14, 0.06, 26, { material = M.SmoothPlastic, color = rgb(34, 34, 32) })
	wet.Reflectance = 0.25
	-- the tube light
	b(13.4, 11.2, 44, 3.2, 0.8, 12, STEEL)
	local tube = b(14.6, 10.8, 45, 0.8, 0.4, 10, { material = M.Neon, color = rgb(255, 196, 128) })
	lamp(tube, "PointLight", rgb(255, 188, 118), 44, 1.4)
	-- what stands in it
	b(2, 0, 40, 5, 4, 5, WOOD)
	b(2.6, 4, 41, 3.4, 3, 3.4, WOOD)
	b(23, 0, 36, 5, 5, 3, STEEL)
	shape(f, Enum.PartType.Cylinder, CFrame.new(o + Vector3.new(25.5, 2, 50)) * CFrame.Angles(0, 0, math.pi / 2), Vector3.new(4, 3, 3), RUST)
	shape(f, Enum.PartType.Cylinder, CFrame.new(o + Vector3.new(27.6, 2, 53.4)) * CFrame.Angles(0, 0, math.pi / 2), Vector3.new(4, 3, 3), RUST)
	for i = 0, 2 do
		shape(f, Enum.PartType.Cylinder, CFrame.new(o + Vector3.new(29, 10.6 - i * 0.9, 40)) * CFrame.Angles(0, math.pi / 2, 0), Vector3.new(80, 0.6, 0.6), if i == 1 then { material = M.Metal, variant = "Old copper" } else RUST)
	end
	-- a table and a chair with thin legs: contact shadows
	b(10, 3, 48, 7, 0.4, 4, STEEL)
	for _, c in { { 10.2, 48.2 }, { 16.4, 48.2 }, { 10.2, 51.4 }, { 16.4, 51.4 } } do
		b(c[1], 0, c[2], 0.4, 3, 0.4, STEEL)
	end
	shape(f, Enum.PartType.Ball, CFrame.new(o + Vector3.new(12, 3.9, 50)), Vector3.new(1, 1, 1), { material = M.SmoothPlastic, color = rgb(230, 230, 225) })
	b(14, 3.4, 49.4, 1.2, 0.8, 0.8, { material = M.SmoothPlastic, color = rgb(200, 40, 30) })
	local board = b(19, 6, 28.9, 8, 4, 0.2, CONCRETE)
	sign(board, Enum.NormalId.Back, "WARD 6\nNO EXIT", rgb(120, 16, 12), rgb(196, 190, 170))
end

-- 2. A bright exterior: sun, clouds, terrain, water, a brick house and glass.
do
	local f = scene("Exterior")
	local clouds = Instance.new("Clouds")
	clouds.Cover = 0.55
	clouds.Density = 0.6
	clouds.Parent = workspace.Terrain
	local o = Vector3.new(2000, 100, 0)
	local terrain = workspace.Terrain
	terrain:FillBlock(CFrame.new(o + Vector3.new(0, -12, 0)), Vector3.new(512, 24, 512), M.Grass)
	terrain:FillBall(o + Vector3.new(-90, -30, -190), 70, M.Rock)
	terrain:FillBall(o + Vector3.new(70, -46, -230), 80, M.Grass)
	terrain:FillBall(o + Vector3.new(170, -34, -170), 72, M.Rock)
	terrain:FillBall(o + Vector3.new(-26, 4, -26), 22, M.Air)
	terrain:FillBlock(CFrame.new(o + Vector3.new(-26, -9, -26)), Vector3.new(40, 12, 40), M.Water)
	terrain:FillBlock(CFrame.new(o + Vector3.new(10, -2, 20)), Vector3.new(24, 4.4, 80), M.Pavement)
	local function b(x: number, y: number, z: number, sx: number, sy: number, sz: number, look: Look)
		return box(f, o + Vector3.new(x, y, z), Vector3.new(sx, sy, sz), look)
	end
	local BRICK: Look = { material = M.Brick, variant = "Red bricks" }
	b(24, 0, -44, 36, 22, 1, BRICK)
	b(24, 0, -20, 1, 22, 1, BRICK)
	b(24, 0, -43, 1, 6, 23, BRICK)
	b(24, 14, -43, 1, 8, 23, BRICK)
	b(59, 0, -43, 1, 22, 23, BRICK)
	b(24, 0, -20, 12, 22, 1, BRICK)
	b(44, 0, -20, 16, 22, 1, BRICK)
	b(36, 12, -20, 8, 10, 1, BRICK)
	b(24.3, 6, -43, 0.3, 8, 23, GLASS).Transparency = 0.6
	b(23, 22, -45, 38, 1, 27, { material = M.Concrete, color = rgb(180, 178, 170) })
	b(24, -0.4, -43, 36, 0.5, 23, WOOD)
	for i = 0, 5 do
		b(-6 + i * 7, 0, 4, 0.6, 5, 0.6, WOOD)
	end
	b(-6, 3.6, 4.1, 36, 0.8, 0.3, WOOD)
	b(-6, 1.8, 4.1, 36, 0.8, 0.3, WOOD)
	for _, t in { { -52, -60, 1 }, { -64, -20, 1.3 }, { 4, -70, 1.15 }, { 74, -58, 1.4 }, { -30, -92, 1.5 } } do
		local at = o + Vector3.new(t[1], 0, t[2])
		local s = t[3]
		shape(f, Enum.PartType.Cylinder, CFrame.new(at + Vector3.new(0, 7 * s, 0)) * CFrame.Angles(0, 0, math.pi / 2), Vector3.new(16 * s, 2.4 * s, 2.4 * s), { material = M.Wood, variant = "Bark" })
		for i = 1, 5 do
			local a = i * 1.257
			shape(f, Enum.PartType.Ball, CFrame.new(at + Vector3.new(math.cos(a) * 4 * s, (16 + i % 3 * 2.4) * s, math.sin(a) * 4 * s)), Vector3.one * 9 * s, { material = M.LeafyGrass, color = rgb(74, 112, 48) })
		end
	end
	b(8, 0, -4, 5, 5, 5, { material = M.Metal, variant = "Hazard stripes" })
	shape(f, Enum.PartType.Ball, CFrame.new(o + Vector3.new(1, 2.5, -4)), Vector3.one * 5, STEEL)
	local board = b(-4, 0, -12, 8, 5, 0.4, WOOD)
	sign(board, Enum.NormalId.Back, "RIVERSIDE", rgb(250, 246, 230), nil)
end

-- 3. Metal and glass: the same shapes in one material after another.
do
	local f = scene("MetalGlass")
	local o = Vector3.new(4000, 100, 0)
	local function b(x: number, y: number, z: number, sx: number, sy: number, sz: number, look: Look)
		return box(f, o + Vector3.new(x, y, z), Vector3.new(sx, sy, sz), look)
	end
	local floor = b(-30, -1, -30, 60, 1, 60, { material = M.Marble, variant = "Checkered marble" })
	floor.Reflectance = 0.15
	b(-30, 18, -30, 60, 1, 60, PLASTER)
	b(-31, 0, -30, 1, 18, 60, { material = M.WoodPlanks, variant = "Herringbone wood" })
	b(30, 0, -30, 1, 18, 60, { material = M.Plaster, color = rgb(38, 74, 104) })
	b(-31, 0, -31, 62, 18, 1, { material = M.Brick, variant = "White bricks" })
	b(-31, 0, 30, 62, 18, 1, PLASTER)
	for _, at in { { -16, -14 }, { 12, -14 }, { -16, 10 }, { 12, 10 } } do
		local panel = b(at[1], 17.6, at[2], 6, 0.4, 6, { material = M.Neon, color = rgb(255, 238, 214) })
		lamp(panel, "SurfaceLight", rgb(255, 236, 210), 34, 1.5, 150)
	end
	local row: { Look } = {
		{ material = M.Metal, variant = "Gold" },
		STEEL,
		{ material = M.Foil, color = rgb(230, 230, 235) },
		RUST,
		{ material = M.SmoothPlastic, color = rgb(190, 30, 26) },
		{ material = M.Concrete, color = rgb(170, 168, 160) },
		GLASS,
	}
	for i, look in row do
		local x = -21 + (i - 1) * 7
		b(x - 1.6, 0, -8, 3.2, 3, 3.2, { material = M.Granite, color = rgb(60, 60, 64) })
		local ball = shape(f, Enum.PartType.Ball, CFrame.new(o + Vector3.new(x, 5, -6.4)), Vector3.one * 4, look)
		local cube = b(x - 1.4, 0, 1, 2.8, 2.8, 2.8, look)
		cube.CFrame *= CFrame.Angles(0, 0.5, 0)
		if look == GLASS then
			ball.Transparency = 0.6
			cube.Transparency = 0.6
		end
	end
	-- glass panes with things behind them, and a mirror-like steel sheet
	for i = 0, 2 do
		local pane = b(-26 + i * 9, 0, -20, 8, 11, 0.3, { material = M.Glass, color = ({ rgb(210, 235, 230), rgb(235, 190, 120), rgb(120, 170, 230) })[i + 1] })
		pane.Transparency = 0.65
		b(-23 + i * 9, 0, -26, 2.4, 6 + i, 2.4, { material = M.SmoothPlastic, color = ({ rgb(210, 60, 40), rgb(50, 140, 70), rgb(230, 200, 60) })[i + 1] })
	end
	local mirror = b(6, 0, -29.6, 18, 13, 0.3, { material = M.Metal, color = rgb(235, 235, 240) })
	mirror.Reflectance = 0.8
	-- a basin of water, a shader and a sign that floats
	b(-14, 0, 6, 12, 2.4, 2.4, STEEL)
	b(-14, 0, 15.6, 12, 2.4, 2.4, STEEL)
	b(-14.4, 0, 6, 2.4, 2.4, 12, STEEL)
	b(-4.4, 0, 6, 2.4, 2.4, 12, STEEL)
	workspace.Terrain:FillBlock(CFrame.new(o + Vector3.new(-8, 0, 12)), Vector3.new(8, 4, 8), M.Water)
	local holo = b(22, 1, -14, 4, 7, 4, { material = M.SmoothPlastic, color = rgb(60, 200, 255) })
	local shader = Instance.new("Shader")
	shader.Source = [[
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    let line = smoothstep(0.35, 0.5, abs(fract(in.world_position.y * 1.5) - 0.5));
    s.emission = params.Color * (line * 0.8 + fresnel(in.normal, in.view, 3.0));
    s.alpha = 0.35 + 0.5 * line;
    return s;
}
]]
	shader:SetAttribute("Color", rgb(40, 190, 255))
	shader.Parent = holo
	local bill = Instance.new("BillboardGui")
	bill.Size = UDim2.fromScale(7, 1.6)
	bill.StudsOffset = Vector3.new(0, 4.8, 0)
	bill.Parent = holo
	local t = Instance.new("TextLabel")
	t.Size = UDim2.fromScale(1, 1)
	t.BackgroundColor3 = rgb(12, 20, 28)
	t.BackgroundTransparency = 0.25
	t.TextColor3 = rgb(180, 235, 255)
	t.Font = Enum.Font.GothamBold
	t.TextScaled = true
	t.Text = "CUSTOM SHADER"
	t.Parent = bill
end

-- 4. A hall with many lamps, all of which ask for shadows.
do
	local f = scene("ManyLamps")
	local o = Vector3.new(6000, 100, 0)
	local function b(x: number, y: number, z: number, sx: number, sy: number, sz: number, look: Look)
		return box(f, o + Vector3.new(x, y, z), Vector3.new(sx, sy, sz), look)
	end
	b(-30, -1, -100, 60, 1, 130, { material = M.WoodPlanks, variant = "Herringbone wood" })
	b(-30, 26, -100, 60, 1, 130, PLASTER)
	b(-31, 0, -100, 1, 26, 130, PLASTER)
	b(30, 0, -100, 1, 26, 130, PLASTER)
	b(-31, 0, -101, 62, 26, 1, { material = M.WoodPlanks, color = rgb(92, 62, 40) })
	b(-31, 0, 30, 62, 26, 1, PLASTER)
	b(-6, 0, -98, 12, 0.08, 124, { material = M.Carpet, color = rgb(110, 22, 24) })
	b(-30, 13, -100, 9, 1, 130, WOOD)
	b(21, 13, -100, 9, 1, 130, WOOD)
	local colours = { rgb(255, 190, 120), rgb(255, 170, 96), rgb(255, 214, 160), rgb(120, 170, 255) }
	for i = 0, 7 do
		local z = -92 + i * 16
		for _, side in { -1, 1 } do
			local x = side * 20
			b(x - 1.2, 0, z - 1.2, 2.4, 26, 2.4, { material = M.Marble, color = rgb(196, 188, 172) })
			b(x - 1.8, 0, z - 1.8, 3.6, 1.6, 3.6, { material = M.Granite, color = rgb(70, 66, 62) })
			-- a wall lamp on each column, one under the gallery, one above it
			local c = colours[(i + (side + 1) // 2) % 4 + 1]
			local bulb = shape(f, Enum.PartType.Ball, CFrame.new(o + Vector3.new(x - side * 1.9, 9, z)), Vector3.one * 0.9, { material = M.Neon, color = c })
			lamp(bulb, "PointLight", c, 22, 0.8)
			local under = b(side * 26 - 0.6, 12.7, z - 8.6, 1.2, 0.3, 1.2, { material = M.Neon, color = colours[1] })
			lamp(under, "SpotLight", colours[1], 20, 1.2, 100)
			local high = b(side * 26 - 0.6, 25.7, z - 8.6, 1.2, 0.3, 1.2, { material = M.Neon, color = colours[3] })
			lamp(high, "SpotLight", colours[3], 24, 0.9, 90)
		end
		for _, side in { -1, 1 } do
			b(side * 21 - 0.15, 14, z, 0.3, 3, 0.3, STEEL)
		end
	end
	for _, side in { -1, 1 } do
		b(side * 21 - 0.2, 17, -100, 0.4, 0.4, 130, STEEL)
	end
	-- two chandeliers
	for _, z in { -30, -74 } do
		shape(f, Enum.PartType.Cylinder, CFrame.new(o + Vector3.new(0, 22.5, z)) * CFrame.Angles(0, 0, math.pi / 2), Vector3.new(7, 0.3, 0.3), { material = M.Metal, variant = "Gold" })
		shape(f, Enum.PartType.Cylinder, CFrame.new(o + Vector3.new(0, 19, z)) * CFrame.Angles(0, 0, math.pi / 2), Vector3.new(0.5, 8, 8), { material = M.Metal, variant = "Gold" })
		for i = 1, 8 do
			local a = i / 8 * math.pi * 2
			local bulb = shape(f, Enum.PartType.Ball, CFrame.new(o + Vector3.new(math.cos(a) * 3.8, 19.8, z + math.sin(a) * 3.8)), Vector3.one * 0.7, { material = M.Neon, color = colours[3] })
			if i % 4 == 0 then
				lamp(bulb, "PointLight", colours[3], 36, 0.8)
			end
		end
	end
	-- a reception desk and benches in the middle
	b(-9, 0, -60, 18, 4, 4, { material = M.Wood, color = rgb(96, 60, 36) })
	b(-9.4, 4, -60.4, 18.8, 0.4, 4.8, { material = M.Marble, color = rgb(210, 204, 192) })
	for i = 0, 2 do
		for _, side in { -1, 1 } do
			b(side * 13 - 1.5, 1.6, -40 + i * 16, 3, 0.4, 9, WOOD)
			b(side * 13 - 1.2, 0, -39 + i * 16, 2.4, 1.6, 0.4, STEEL)
			b(side * 13 - 1.2, 0, -32.4 + i * 16, 2.4, 1.6, 0.4, STEEL)
		end
	end
end

-- 5. Fast things: runners, a fan, a swinging lamp, a moving shader and a pane.
do
	local f = scene("Motion")
	local o = Vector3.new(8000, 100, 0)
	local function b(x: number, y: number, z: number, sx: number, sy: number, sz: number, look: Look)
		return box(f, o + Vector3.new(x, y, z), Vector3.new(sx, sy, sz), look)
	end
	b(-70, -1, -40, 140, 1, 80, { material = M.DiamondPlate, color = rgb(120, 122, 126) })
	b(-70, 0, -41, 140, 24, 1, { material = M.Metal, variant = "Corrugated iron" })
	b(-70, 23, -40, 140, 1, 80, CONCRETE)
	for i = -4, 4 do
		b(i * 15 - 1, 0, -38, 2, 23, 2, if i % 2 == 0 then { material = M.Metal, variant = "Hazard stripes" } else CONCRETE)
		-- fine lines are what shimmers first
		for j = 0, 5 do
			b(i * 15 + 3 + j * 1.4, 0, -36, 0.15, 9, 0.15, STEEL)
		end
		b(i * 15 + 2, 9, -36.1, 9, 0.3, 0.3, STEEL)
	end
	for _, x in { -36, 0, 36 } do
		local panel = b(x - 4, 22.6, -14, 8, 0.4, 3, { material = M.Neon, color = rgb(226, 238, 255) })
		lamp(panel, "SpotLight", rgb(220, 234, 255), 46, 3, 120)
	end
	local fan = {}
	for i = 0, 3 do
		fan[i] = b(0, 0, 0, 0.3, 9, 1.4, STEEL)
	end
	local ball = shape(f, Enum.PartType.Ball, CFrame.new(o), Vector3.one * 3, { material = M.SmoothPlastic, color = rgb(235, 120, 30) })
	local pane = b(0, 0, 0, 6, 8, 0.3, GLASS)
	pane.Transparency = 0.6
	local wave = b(0, 0, 0, 3, 8, 3, { material = M.SmoothPlastic, color = rgb(90, 220, 120) })
	local shader = Instance.new("Shader")
	shader.Source = [[
fn vertex(in: VertexInput) -> vec3f {
    return in.position + vec3f(sin(TIME * 8.0 + in.position.y * 1.5) * 0.8, 0.0, 0.0);
}
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    s.color = mix(s.color, vec3f(0.05, 0.2, 0.1), step(0.5, fract(in.studs.y * 0.8)));
    return s;
}
]]
	shader.Parent = wave
	local swing = b(0, 0, 0, 1.4, 0.6, 1.4, { material = M.Neon, color = rgb(255, 150, 70) })
	lamp(swing, "PointLight", rgb(255, 150, 70), 26, 2.5)

	local runners: { Model } = {}
	for i = 1, 3 do
		local ok, model = pcall(function()
			return game:GetService("Players"):CreateHumanoidModelFromDescription(Instance.new("HumanoidDescription"), Enum.HumanoidRigType.R15)
		end)
		if not ok then
			warn("no runner:", model)
			break
		end
		local root = model:FindFirstChild("HumanoidRootPart") :: BasePart
		root.Anchored = true
		model.Name = "Runner" .. i
		model.Parent = f
		local body = model:FindFirstChild("Body")
		if body and body:IsA("BasePart") then
			body.Color = ({ rgb(196, 60, 48), rgb(60, 96, 190), rgb(214, 190, 80) })[i]
		end
		local animation = Instance.new("Animation")
		animation.AnimationId = "renge://animations/sprint"
		local animator = (model:FindFirstChildOfClass("Humanoid") :: Humanoid):FindFirstChildOfClass("Animator") :: Animator
		local track = animator:LoadAnimation(animation)
		track.Looped = true
		track:Play(0)
		track:AdjustSpeed(2)
		runners[i] = model
	end

	local clock = 0
	RunService.Heartbeat:Connect(function(dt)
		clock += dt
		for i = 0, 3 do
			fan[i].CFrame = CFrame.new(o + Vector3.new(-40, 12, -30)) * CFrame.Angles(clock * 9 + i * math.pi / 2, 0, 0) * CFrame.new(0, 4.5, 0) * CFrame.Angles(0, math.pi / 2, 0)
		end
		ball.CFrame = CFrame.new(o + Vector3.new(math.sin(clock * 2.6) * 30, 3 + math.abs(math.sin(clock * 5)) * 7, -20))
		pane.CFrame = CFrame.new(o + Vector3.new(math.sin(clock * 1.7 + 1) * 24, 4, -8))
		wave.CFrame = CFrame.new(o + Vector3.new(20 + math.sin(clock * 2) * 8, 4, -27))
		swing.CFrame = CFrame.new(o + Vector3.new(-14, 23, -22)) * CFrame.Angles(0, 0, math.sin(clock * 2.4) * 0.9) * CFrame.new(0, -9, 0)
		for i, model in runners do
			-- across the view and back at 40, 60 and 80 studs a second
			local speed = 20 + i * 20
			local way = clock * speed % 200
			local there = way < 100
			local x = if there then way - 50 else 150 - way
			model:PivotTo(CFrame.new(o + Vector3.new(x, 3, -16 + i * 6)) * CFrame.Angles(0, if there then -math.pi / 2 else math.pi / 2, 0))
		end
	end)
end

workspace:SetAttribute("Built", true)
