--!strict
-- The Loader moves every ...Server module to ServerAssets, where players
-- can't read it, and leaves a copy of this in its place. Requiring the old
-- path on the server still gives the real module.
local target = (script:WaitForChild("Target") :: ObjectValue).Value
if not target then
	error(script.Name .. " only runs on the server. Use a remote in Shared.Modules.Remotes to talk to it.", 2)
end
-- (any: which module it is, only the running game knows)
return (require :: any)(target)
