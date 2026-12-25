--!strict
-- Every part tagged "Coin" can be picked up. To add one, copy a coin in
-- World.Map.Coins, or give any part the tag.
local Tags = game:GetService("Tags")
local Players = game:GetService("Players")
local SharedAssets = game:GetService("SharedAssets")

local Shared = SharedAssets.Shared
local DataServer = require(Shared.Services.Data.DataServer)
local GameConfig = require(Shared.Config.GameConfig)
local Remotes = require(Shared.Modules.Remotes)

local CoinsServer = {}

local touching: { [BasePart]: RBXScriptConnection } = {}

local function collect(coin: BasePart, hit: BasePart)
	local character = hit:FindFirstAncestorOfClass("Model")
	local player = character and Players:GetPlayerFromCharacter(character)
	-- (CanTouch: another part of the character already took it)
	if not player or not coin.CanTouch then
		return
	end
	local counted = DataServer:Update(player, function(data)
		data.Coins += GameConfig.Coins.Value
	end)
	if not counted then
		return
	end
	coin.CanTouch = false
	coin.Transparency = 1
	Remotes.CoinCollected:FireAllClients(player, coin)

	task.wait(GameConfig.Coins.RespawnSeconds)
	coin.CanTouch = true
	coin.Transparency = 0
end

local function add(coin: Instance)
	if coin:IsA("BasePart") and not touching[coin] then
		touching[coin] = coin.Touched:Connect(function(hit: BasePart)
			collect(coin, hit)
		end)
	end
end

local function remove(coin: Instance)
	local connection = touching[coin :: BasePart]
	if connection then
		connection:Disconnect()
		touching[coin :: BasePart] = nil
	end
end

function CoinsServer:Start()
	local tag = GameConfig.Coins.Tag
	Tags:GetInstanceAddedSignal(tag):Connect(add)
	Tags:GetInstanceRemovedSignal(tag):Connect(remove)
	for _, coin in Tags:GetTagged(tag) do
		add(coin)
	end
end

return CoinsServer
