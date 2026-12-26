-- Reflections while everything moves: view 1 from a camera that swings over the wet floor.
-- See "Reflections" in README.md.
workspace:SetAttribute('View', 1)
local cam = workspace.CurrentCamera
local t = 0
game:GetService("RunService"):BindToRenderStep("Sway", 10001, function(dt)
	t += dt
	local from = Vector3.new(17 + 8 * math.sin(t * 4), 105, 60 - 6 * math.sin(t * 3))
	cam.CFrame = CFrame.lookAt(from, Vector3.new(13 + 3 * math.sin(t * 5), 100, 30))
end)
