--!strict
-- Loads, changes and saves each player's data. Other server modules change it
-- only through Update.
local Saves = game:GetService("Saves")
local Players = game:GetService("Players")
local SharedAssets = game:GetService("SharedAssets")

local Shared = SharedAssets.Shared
local GameConfig = require(Shared.Config.GameConfig)
local PlayerData = require(Shared.Config.PlayerData)
local Remotes = require(Shared.Modules.Remotes)
local Signal = require(Shared.Modules.Signal)

type PlayerData = PlayerData.PlayerData

type Loaded = {
	data: PlayerData,
	-- The number the player list shows.
	coins: IntValue,
	-- False when the save couldn't be read. That player plays as a new one and
	-- is never saved: it would write over the save they do have.
	canSave: boolean,
}

local DataServer = {}

-- Fires on the server after a player's data changed.
DataServer.Changed = Signal() :: Signal.Signal<Player, PlayerData>

local store = Saves:GetDataStore(GameConfig.Data.StoreName)
local loaded: { [Player]: Loaded } = {}

local function keyOf(player: Player): string
	return `Player_{player.UserId}`
end

-- A save as a PlayerData, with whatever it lacks taken from a new player's.
-- (any: a save made before a change to PlayerData has another shape)
local function fromSave(save: any): PlayerData
	local data: any = if type(save) == "table" then save else {}
	for key, value in PlayerData :: any do
		if data[key] == nil then
			data[key] = if type(value) == "table" then table.clone(value) else value
		end
	end
	return data
end

local function addLeaderstats(player: Player, data: PlayerData): IntValue
	local stats = Instance.new("Folder")
	stats.Name = "leaderstats"
	local coins = Instance.new("IntValue")
	coins.Name = "Coins"
	coins.Value = data.Coins
	coins.Parent = stats
	stats.Parent = player
	return coins
end

local function load(player: Player)
	local ok, result = pcall(function(): any
		return store:GetAsync(keyOf(player))
	end)
	if player.Parent ~= Players then
		return
	end
	if not ok then
		warn(`[Data] Couldn't load {player.Name}, so this visit won't be saved: {result}`)
	end

	local data = fromSave(if ok then result else nil)
	loaded[player] = {
		data = data,
		coins = addLeaderstats(player, data),
		canSave = ok,
	}
end

local function save(player: Player)
	local entry = loaded[player]
	if not entry or not entry.canSave then
		return
	end
	local ok, problem = pcall(function()
		store:SetAsync(keyOf(player), entry.data)
	end)
	if not ok then
		warn(`[Data] Couldn't save {player.Name}: {problem}`)
	end
end

-- The player's data, to read; change it with Update. Nil while it is loading.
function DataServer:Get(player: Player): PlayerData?
	local entry = loaded[player]
	return if entry then entry.data else nil
end

-- Changes a player's data and tells everyone who shows it:
--   DataServer:Update(player, function(data)
--       data.Coins += 1
--   end)
-- False when the player's data isn't loaded.
function DataServer:Update(player: Player, change: (data: PlayerData) -> ()): boolean
	local entry = loaded[player]
	if not entry then
		return false
	end
	change(entry.data)

	entry.coins.Value = entry.data.Coins
	Remotes.DataChanged:FireClient(player, entry.data)
	DataServer.Changed:Fire(player, entry.data)
	return true
end

function DataServer:Init()
	Remotes.GetData:OnInvokeServer(function(player: Player): PlayerData?
		while not loaded[player] and player.Parent == Players do
			task.wait()
		end
		return DataServer:Get(player)
	end)
end

function DataServer:Start()
	Players.PlayerAdded:Connect(load)
	for _, player in Players:GetPlayers() do
		task.spawn(load, player)
	end

	Players.PlayerRemoving:Connect(function(player: Player)
		save(player)
		loaded[player] = nil
	end)

	-- The server is closing: save everyone who is still here, all at once.
	game:BindToClose(function()
		local waiting = 0
		for player in loaded do
			waiting += 1
			task.spawn(function()
				save(player)
				waiting -= 1
			end)
		end
		while waiting > 0 do
			task.wait()
		end
	end)

	task.spawn(function()
		while true do
			task.wait(GameConfig.Data.AutosaveSeconds)
			for _, player in Players:GetPlayers() do
				save(player)
			end
		end
	end)
end

return DataServer
