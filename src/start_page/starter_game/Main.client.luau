--!strict
-- The only LocalScript. It waits for the server's services, then runs every
-- ...Client module in Shared.Services.
local SharedAssets = game:GetService("SharedAssets")

if not game:IsLoaded() then
	game.Loaded:Wait()
end

if not SharedAssets:GetAttribute("ServerReady") then
	local slow = task.delay(15, function()
		warn("Still waiting for the server's services. Look for an error in the server's output.")
	end)
	SharedAssets:GetAttributeChangedSignal("ServerReady"):Wait()
	task.cancel(slow)
end

local load = require(SharedAssets:WaitForChild("Shared"):WaitForChild("Loader"))
load()
