--!strict
--!optimize 2
local Frame = game:GetService("Frame")

--------------------------------------------------------------------
-- Types
--------------------------------------------------------------------

-- stylua: ignore start
export type Connection = {
	Connected: boolean,
	Disconnect: typeof(
		-- Removes the connection. Safe to call more than once.
		function(connection: Connection) end
	),
}

export type NetworkEvent<Parameters...> = {
	Name: string,

	Connect: typeof(
		-- Client-side: listen for this event. Callback receives no Player.
		function(event: NetworkEvent<Parameters...>, callback: (Parameters...) -> ()): Connection
			return nil :: any
		end
	),
	ConnectServer: typeof(
		-- Server-side: listen for this event. Callback's first argument is the sending Player.
		function(event: NetworkEvent<Parameters...>, callback: (player: Player, Parameters...) -> ()): Connection
			return nil :: any
		end
	),
	Once: typeof(
		-- Same as Connect, but auto-disconnects after the first call.
		function(event: NetworkEvent<Parameters...>, callback: (Parameters...) -> ()): Connection
			return nil :: any
		end
	),
	OnceServer: typeof(
		-- Same as ConnectServer, but auto-disconnects after the first call.
		function(event: NetworkEvent<Parameters...>, callback: (player: Player, Parameters...) -> ()): Connection
			return nil :: any
		end
	),

	FireServer: typeof(
		-- Client -> server.
		function(event: NetworkEvent<Parameters...>, ...: Parameters...) end
	),
	FireClient: typeof(
		-- Server -> one client.
		function(event: NetworkEvent<Parameters...>, player: Player, ...: Parameters...) end
	),
	FireAllClients: typeof(
		-- Server -> every connected client.
		function(event: NetworkEvent<Parameters...>, ...: Parameters...) end
	),

	DisconnectAll: typeof(
		-- Erases all listeners registered through Connect/ConnectServer/Once/OnceServer.
		function(event: NetworkEvent<Parameters...>) end
	),
}

export type NetworkFunction<Parameters..., Returns...> = {
	Name: string,

	OnInvoke: typeof(
		-- Client-side: handle requests. Callback receives no Player.
		function(fn: NetworkFunction<Parameters..., Returns...>, callback: (Parameters...) -> Returns...) end
	),
	OnInvokeServer: typeof(
		-- Server-side: handle requests. Callback's first argument is the calling Player.
		function(fn: NetworkFunction<Parameters..., Returns...>, callback: (player: Player, Parameters...) -> Returns...) end
	),

	InvokeServer: typeof(
		-- Client -> server, yields for a response.
		function(fn: NetworkFunction<Parameters..., Returns...>, ...: Parameters...): Returns... end
	),
	InvokeClient: typeof(
		-- Server -> one client, yields for a response. Can hang if the client never responds.
		function(fn: NetworkFunction<Parameters..., Returns...>, player: Player, ...: Parameters...): Returns... end
	),
}

export type LocalEvent<Parameters...> = {
	Name: string,

	Connect: typeof(
		-- no networking. Wraps a BindableEvent.
		function(event: LocalEvent<Parameters...>, callback: (Parameters...) -> ()): RBXScriptConnection
			return nil :: any
		end
	),
	Fire: typeof(
		function(event: LocalEvent<Parameters...>, ...: Parameters...) end
	),
}

type CreateNetworkEvent = typeof(
	function(name: string): NetworkEvent<...any>
		return nil :: any
	end
)
type CreateNetworkFunction = typeof(
	function(name: string): NetworkFunction<...any, ...any>
		return nil :: any
	end
)
type CreateLocalEvent = typeof(
	function(name: string): LocalEvent<...any>
		return nil :: any
	end
)
-- stylua: ignore end

type Listener = (...any) -> ()
type ListenerList = { Listener }

--------------------------------------------------------------------
-- Shared low-level remotes 
--------------------------------------------------------------------

local function getOrCreate(name: string, className: string): Instance
	if Frame:IsServer() then
		local existing = script:FindFirstChild(name)
		if existing then
			return existing
		end
		local inst = Instance.new(className)
		inst.Name = name
		inst.Parent = script
		return inst
	else
		local existing = script:FindFirstChild(name)
		if existing then
			return existing
		end

		local instance = script:WaitForChild(name, 15)
		if not instance then
			error(
				(
					"[Network] '%s' did not replicate from the server within 15 seconds. "
						.. "Make sure a server-side script requires this Network module (or one "
						.. "of its NetworkEvent/NetworkFunction wrappers) before any client "
						.. "attempts to use it."
				):format(name),
				0
			)
		end
		return instance
	end
end

local SharedRemoteEvent = getOrCreate("RemoteEvent", "RemoteEvent") :: RemoteEvent
local SharedUnreliableRemoteEvent = getOrCreate("UnreliableRemoteEvent", "RemoteEvent") :: RemoteEvent
local SharedRemoteFunction = getOrCreate("RemoteFunction", "RemoteFunction") :: RemoteFunction

local eventListeners: { [string]: ListenerList } = {}
local unreliableListeners: { [string]: ListenerList } = {}
local functionCallbacks: { [string]: (...any) -> ...any } = {}

local function dispatch(listeners: ListenerList?, ...: any)
	if not listeners then
		return
	end
	-- Iterate a snapshot so a listener disconnecting mid-fire doesn't skip entries.
	for _, listener in ipairs(table.clone(listeners)) do
		task.spawn(listener, ...)
	end
end

if Frame:IsServer() then
	SharedRemoteEvent.OnServerEvent:Connect(function(player: Player, eventName: string, ...: any)
		dispatch(eventListeners[eventName], player, ...)
	end)

	SharedUnreliableRemoteEvent.OnServerEvent:Connect(function(player: Player, eventName: string, ...: any)
		dispatch(unreliableListeners[eventName], player, ...)
	end)

	SharedRemoteFunction.OnServerInvoke = function(player: Player, eventName: string, ...: any): ...any
		local callback = functionCallbacks[eventName]
		if callback then
			return callback(player, ...)
		end
		return nil
	end
else
	SharedRemoteEvent.OnClientEvent:Connect(function(eventName: string, ...: any)
		dispatch(eventListeners[eventName], ...)
	end)

	SharedUnreliableRemoteEvent.OnClientEvent:Connect(function(eventName: string, ...: any)
		dispatch(unreliableListeners[eventName], ...)
	end)

	SharedRemoteFunction.OnClientInvoke = function(eventName: string, ...: any): ...any
		local callback = functionCallbacks[eventName]
		if callback then
			return callback(...)
		end
		return nil
	end
end

--------------------------------------------------------------------
-- Connection (returned from :Connect / :ConnectServer / :Once / :OnceServer)
--------------------------------------------------------------------

local ConnectionImpl = {}
ConnectionImpl.__index = ConnectionImpl

local function newConnection(list: ListenerList, listener: Listener): Connection
	return setmetatable({
		Connected = true,
		_list = list,
		_listener = listener,
	}, ConnectionImpl) :: any
end

function ConnectionImpl:Disconnect()
	if not self.Connected then
		return
	end
	self.Connected = false
	local idx = table.find(self._list, self._listener)
	if idx then
		table.remove(self._list, idx)
	end
end

--------------------------------------------------------------------
-- NetworkEvent (shared implementation for Event / UnreliableEvent)
--------------------------------------------------------------------

local EventImpl = {}
EventImpl.__index = EventImpl

local function createEvent(remote: RemoteEvent, registry: { [string]: ListenerList }, name: string)
	local listeners: ListenerList = {}
	registry[name] = listeners

	return setmetatable({
		Name = name,
		_listeners = listeners,
		_remote = remote,
	}, EventImpl)
end

function EventImpl:Connect(callback: Listener)
	table.insert(self._listeners, callback)
	return newConnection(self._listeners, callback)
end

-- Runtime behavior is identical to Connect; ConnectServer exists purely so
-- the static type can include the leading Player argument on this side.
EventImpl.ConnectServer = EventImpl.Connect

function EventImpl:Once(callback: Listener)
	local connection: Connection
	local wrapped: Listener = function(...)
		connection:Disconnect()
		callback(...)
	end
	table.insert(self._listeners, wrapped)
	connection = newConnection(self._listeners, wrapped)
	return connection
end

EventImpl.OnceServer = EventImpl.Once

function EventImpl:FireServer(...: any)
	if Frame:IsServer() then
		warn(("[Network] FireServer called on the server for '%s'"):format(self.Name))
		return
	end
	self._remote:FireServer(self.Name, ...)
end

function EventImpl:FireClient(player: Player, ...: any)
	if Frame:IsClient() then
		warn(("[Network] FireClient called on the client for '%s'"):format(self.Name))
		return
	end
	self._remote:FireClient(player, self.Name, ...)
end

function EventImpl:FireAllClients(...: any)
	if Frame:IsClient() then
		warn(("[Network] FireAllClients called on the client for '%s'"):format(self.Name))
		return
	end
	self._remote:FireAllClients(self.Name, ...)
end

function EventImpl:DisconnectAll()
	table.clear(self._listeners)
end

--------------------------------------------------------------------
-- NetworkFunction (RemoteFunction-like, request/response)
--------------------------------------------------------------------

local FunctionImpl = {}
FunctionImpl.__index = FunctionImpl

local function createFunction(name: string)
	return setmetatable({
		Name = name,
	}, FunctionImpl)
end

function FunctionImpl:OnInvoke(callback: (...any) -> ...any)
	functionCallbacks[self.Name] = callback
end

-- Runtime behavior is identical to OnInvoke; OnInvokeServer exists purely so
-- the static type can include the leading Player argument on this side.
FunctionImpl.OnInvokeServer = FunctionImpl.OnInvoke

function FunctionImpl:InvokeServer(...: any): ...any
	if Frame:IsServer() then
		warn(("[Network] InvokeServer called on the server for '%s'"):format(self.Name))
		return nil
	end
	return SharedRemoteFunction:InvokeServer(self.Name, ...)
end

function FunctionImpl:InvokeClient(player: Player, ...: any): ...any
	if Frame:IsClient() then
		warn(("[Network] InvokeClient called on the client for '%s'"):format(self.Name))
		return nil
	end
	return SharedRemoteFunction:InvokeClient(player, self.Name, ...)
end

--------------------------------------------------------------------
-- LocalEvent (BindableEvent-like)
--------------------------------------------------------------------

local LocalImpl = {}
LocalImpl.__index = LocalImpl

local function createLocalEvent(name: string)
	local bindable = Instance.new("BindableEvent")
	bindable.Name = "Local_" .. name
	bindable.Parent = script

	return setmetatable({
		Name = name,
		_bindable = bindable,
	}, LocalImpl)
end

function LocalImpl:Connect(callback: (...any) -> ()): RBXScriptConnection
	return self._bindable.Event:Connect(callback)
end

function LocalImpl:Fire(...: any)
	self._bindable:Fire(...)
end

--------------------------------------------------------------------
-- Public API
--------------------------------------------------------------------

local Network = {}

Network.Event = function(name: string)
	return createEvent(SharedRemoteEvent, eventListeners, name)
end :: CreateNetworkEvent

Network.UnreliableEvent = function(name: string)
	return createEvent(SharedUnreliableRemoteEvent, unreliableListeners, name)
end :: CreateNetworkEvent

Network.Function = function(name: string)
	return createFunction(name)
end :: CreateNetworkFunction

Network.Local = function(name: string)
	return createLocalEvent(name)
end :: CreateLocalEvent

return Network
