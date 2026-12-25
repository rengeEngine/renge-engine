--!strict
-- The numbers you tune, in one place. The server and the clients both read it.
return {
	Data = {
		-- Change the name to start everyone over with new saves.
		StoreName = "PlayerData_v1",
		AutosaveSeconds = 120,
	},

	Coins = {
		Tag = "Coin",
		Value = 1,
		RespawnSeconds = 5,
		SpinDegreesPerSecond = 120,
	},
}
