--!strict
-- The server half of a service. See ReadMe in ServerCode.
local ExampleServer = {}

-- Runs first. Set up this module only: the others may not be loaded yet.
function ExampleServer:Init() end

-- Runs once every module's Init has finished, so the others are ready to use.
-- Put loops and waits in task.spawn, or the next module never starts.
function ExampleServer:Start() end

return ExampleServer
