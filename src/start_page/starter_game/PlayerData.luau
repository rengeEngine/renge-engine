--!strict
-- What is saved for each player. To save something new, add it to the type and
-- to what a new player starts with: players who already have a save get it too.
export type PlayerData = {
	Coins: number,
}

local newPlayer: PlayerData = {
	Coins = 0,
}

return newPlayer
