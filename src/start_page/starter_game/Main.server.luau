--!strict
-- The only server Script. It runs every ...Server module in Shared.Services,
-- then lets the clients start.
local SharedAssets = game:GetService("SharedAssets")

local load = require(SharedAssets.Shared.Loader)
load()

SharedAssets:SetAttribute("ServerReady", true)
