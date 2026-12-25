--!strict
-- This player's copy of their data. Read it here; only the server changes it.
local SharedAssets = game:GetService("SharedAssets")

local Shared = SharedAssets.Shared
local PlayerData = require(Shared.Config.PlayerData)
local Remotes = require(Shared.Modules.Remotes)
local Vide = require(Shared.Modules.Vide)

type PlayerData = PlayerData.PlayerData

local DataClient = {}

-- Call it to read the data: DataClient.Data().Coins. What reads it inside a
-- Vide component runs again whenever the data changes.
DataClient.Data = Vide.source(PlayerData) :: Vide.Source<PlayerData>

function DataClient:Init()
	Remotes.DataChanged:Connect(function(data: PlayerData)
		DataClient.Data(data)
	end)
end

function DataClient:Start()
	-- (in its own thread: the Loader starts the next module when this returns)
	task.spawn(function()
		local data = Remotes.GetData:InvokeServer()
		if data then
			DataClient.Data(data)
		end
	end)
end

return DataClient
