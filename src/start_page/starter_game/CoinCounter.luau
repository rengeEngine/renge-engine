--!strict
-- How many coins the player has. It jumps when the number changes.
local SharedAssets = game:GetService("SharedAssets")

local Vide = require(SharedAssets.Shared.Modules.Vide)

local create = Vide.create
local effect = Vide.effect
local spring = Vide.spring

export type Props = {
	-- A function, not a number: what calls it is kept up to date.
	coins: () -> number,
}

local function CoinCounter(props: Props): TextLabel
	-- Rests at 1, and swings back there after a push.
	local scale, push = spring(function()
		return 1
	end, 0.35, 0.5)

	effect(function()
		props.coins()
		push({ impulse = 3 })
	end)

	return create "TextLabel" {
		Name = "Coins",
		AnchorPoint = Vector2.new(0.5, 1),
		Position = UDim2.new(0.5, 0, 1, -24),
		Size = UDim2.fromOffset(160, 44),
		BackgroundColor3 = Color3.fromRGB(20, 20, 26),
		BackgroundTransparency = 0.3,
		FontFace = Font.fromName("BuilderSans", Enum.FontWeight.Bold),
		TextColor3 = Color3.fromRGB(255, 214, 77),
		TextSize = 24,
		Text = function()
			return `Coins: {props.coins()}`
		end,

		create "UICorner" { CornerRadius = UDim.new(0, 10) },
		create "UIScale" { Scale = scale },
	}
end

return CoinCounter
