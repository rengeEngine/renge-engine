--!strict
-- Every message between the server and the clients, by name, with the types it
-- carries. Make each one here, once: making the same name again drops what was
-- connected to it.
local Network = require(script.Parent.Network)
local PlayerData = require(script.Parent.Parent.Config.PlayerData)

type PlayerData = PlayerData.PlayerData

return {
	-- Client asks the server for its own saved data. Nil if it left meanwhile.
	GetData = Network.Function("GetData") :: Network.NetworkFunction<(), (PlayerData?)>,

	-- Server tells one client that its data changed.
	DataChanged = Network.Event("DataChanged") :: Network.NetworkEvent<PlayerData>,

	-- Server tells every client who picked up which coin. The coin is nil for
	-- a client that is too far away to have it loaded.
	CoinCollected = Network.Event("CoinCollected") :: Network.NetworkEvent<Player, BasePart?>,
}
