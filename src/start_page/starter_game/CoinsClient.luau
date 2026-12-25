--!strict
-- What coins look like to this player: they spin, and sparkle when picked up.
-- Counting them is the server's job.
local Tags = game:GetService("Tags")
local Debris = game:GetService("Debris")
local SharedAssets = game:GetService("SharedAssets")
local Frame = game:GetService("Frame")

local Shared = SharedAssets.Shared
local GameConfig = require(Shared.Config.GameConfig)
local Remotes = require(Shared.Modules.Remotes)

local CoinsClient = {}

local function sparkle(coin: BasePart)
	local at = Instance.new("Attachment")
	at.WorldPosition = coin.Position
	at.Parent = world.Terrain

	local sparks = Instance.new("ParticleEmitter")
	sparks.Color = ColorSequence.new(coin.Color)
	sparks.LightEmission = 0.6
	sparks.Lifetime = NumberRange.new(0.4, 0.7)
	sparks.Speed = NumberRange.new(8, 12)
	sparks.SpreadAngle = Vector2.new(180, 180)
	sparks.Size = NumberSequence.new(0.5, 0)
	sparks.Enabled = false
	sparks.Parent = at
	sparks:Emit(16)
	Debris:AddItem(at, 1)
end

function CoinsClient:Init()
	Remotes.CoinCollected:Connect(function(_player: Player, coin: BasePart?)
		if coin then
			sparkle(coin)
		end
	end)
end

function CoinsClient:Start()
	Frame.PreRender:Connect(function(dt: number)
		local turn = CFrame.Angles(0, math.rad(GameConfig.Coins.SpinDegreesPerSecond) * dt, 0)
		for _, coin in Tags:GetTagged(GameConfig.Coins.Tag) do
			if coin:IsA("BasePart") then
				coin.CFrame = CFrame.new(coin.Position) * turn * coin.CFrame.Rotation
			end
		end
	end)
end

return CoinsClient
