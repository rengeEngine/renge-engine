--!strict
-- Everything on the screen while playing. Add a component to the list below to
-- show it.
local SharedAssets = game:GetService("SharedAssets")

local Shared = SharedAssets.Shared
local CoinCounter = require(Shared.UI.CoinCounter)
local PlayerData = require(Shared.Config.PlayerData)
local Vide = require(Shared.Modules.Vide)

local create = Vide.create

export type Props = {
	data: () -> PlayerData.PlayerData,
}

local function Hud(props: Props): ScreenGui
	return create "ScreenGui" {
		Name = "Hud",

		CoinCounter({
			coins = function()
				return props.data().Coins
			end,
		}),
	}
end

return Hud
