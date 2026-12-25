--!strict
-- Puts the Hud on this player's screen. What it looks like is in Shared.UI.
local Players = game:GetService("Players")
local SharedAssets = game:GetService("SharedAssets")

local Shared = SharedAssets.Shared
local DataClient = require(Shared.Services.Data.DataClient)
local Hud = require(Shared.UI.Hud)
local Vide = require(Shared.Modules.Vide)

local HudClient = {}

function HudClient:Start()
	local playerGui = Players.LocalPlayer:WaitForChild("PlayerGui") :: PlayerGui
	Vide.mount(function()
		return Hud({ data = DataClient.Data })
	end, playerGui)
end

return HudClient
