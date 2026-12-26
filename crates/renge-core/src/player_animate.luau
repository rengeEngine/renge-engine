--!strict
-- Moves the player model as its Humanoid moves: walking, jumping, climbing and
-- so on. Every slot under this script (idle, walk, run, ...) holds the
-- Animations it plays; change an AnimationId, or put your own Animation in a
-- slot, and it is used straight away. With several in one slot, one is picked
-- at random each time (a NumberValue called Weight makes it likelier).
--
-- walk, run and sprint have a Speed attribute: how fast, in studs a second,
-- the clip itself walks. Feet stay put on the ground when it is right.
--
-- With an ObjectValue called Graph here, the AnimationGraphDefinition it points
-- to moves the character instead (docs/ANIMATION-GRAPH.md).

local character = script.Parent :: Model
local humanoid = character:WaitForChild("Humanoid") :: Humanoid
local animator = humanoid:WaitForChild("Animator") :: Animator
local random = Random.new()

local State = Enum.HumanoidStateType
local Priority = Enum.AnimationPriority

local STILL = 0.75 -- studs a second under which it stands
local CLIMB_SPEED = 5 -- studs a second at which climb and swim play as made
local SWIM_SPEED = 10
local LAND_SECONDS = 0.35

type Playing = { slot: string, track: AnimationTrack }

local function choose(slotName: string): Animation?
	local slot = script:FindFirstChild(slotName)
	if not slot then
		return nil
	end
	local chosen: Animation?, total = nil, 0
	for _, clip in slot:GetChildren() do
		if clip:IsA("Animation") and clip.AnimationId ~= "" then
			local weight = clip:FindFirstChild("Weight")
			local amount = if weight and weight:IsA("NumberValue") then weight.Value else 1
			if amount > 0 then
				total += amount
				if not chosen or random:NextNumber() * total < amount then
					chosen = clip
				end
			end
		end
	end
	return chosen
end

local function load(slotName: string, looped: boolean, priority: Enum.AnimationPriority): AnimationTrack?
	local clip = choose(slotName)
	if not clip then
		return nil
	end
	local track = animator:LoadAnimation(clip)
	track.Looped = looped
	track.Priority = priority
	return track
end

-- One movement plays at a time: a single track, or the gaits together.
local current: Playing? = nil
local emote: AnimationTrack? = nil

local GAITS = { "walk", "run", "sprint" }
local gaits: { { track: AnimationTrack, speed: number } } = {}

local function stopGaits(fade: number)
	for _, gait in gaits do
		gait.track:Stop(fade)
	end
	gaits = {}
end

local function stop(fade: number)
	if current then
		current.track:Stop(fade)
		current = nil
	end
	if emote then
		local track = emote
		emote = nil
		track:Stop(fade)
	end
	stopGaits(fade)
end

local function play(slotName: string, looped: boolean, fade: number): AnimationTrack?
	if current and current.slot == slotName then
		return current.track
	end
	local track = load(slotName, looped, Priority.Core)
	stop(fade)
	if track then
		track:Play(fade)
		current = { slot = slotName, track = track }
	end
	return track
end

-- Walks, runs or sprints, or something between two of them: both play at
-- once, step for step, each counting for as much as it is near.
local function move(speed: number)
	if #gaits == 0 then
		stop(0.15)
		for _, name in GAITS do
			local track = load(name, true, Priority.Core)
			if track then
				local slot = script:FindFirstChild(name) :: Instance
				local made = slot:GetAttribute("Speed")
				track:Play(0.15, 0.001)
				table.insert(gaits, { track = track, speed = if type(made) == "number" and made > 0 then made else 16 })
			end
		end
	end
	if #gaits == 0 then
		return
	end
	local above = #gaits
	for i, gait in gaits do
		if speed <= gait.speed then
			above = i
			break
		end
	end
	local below = math.max(above - 1, 1)
	local a, b = gaits[below], gaits[above]
	local mix = if a == b then 1 else (speed - a.speed) / math.max(b.speed - a.speed, 0.01)
	mix = math.clamp(mix, 0, 1)

	-- How far one round of steps goes, and so how many a second.
	local function stride(gait: { track: AnimationTrack, speed: number }): number
		return gait.speed * math.max(gait.track.Length, 0.1)
	end
	local rounds = speed / math.max(stride(a) + (stride(b) - stride(a)) * mix, 0.1)
	local lead = if mix < 0.5 then a else b
	local phase = if lead.track.Length > 0 then lead.track.TimePosition / lead.track.Length else 0
	for i, gait in gaits do
		local weight = if i == above then mix elseif i == below then 1 - mix else 0
		if a == b and i == above then
			weight = 1
		end
		if gait ~= lead and weight > 0 and gait.track.WeightCurrent < 0.02 and gait.track.Length > 0 then
			gait.track.TimePosition = phase * gait.track.Length
		end
		gait.track:AdjustWeight(math.max(weight, 0.001), 0.12)
		gait.track:AdjustSpeed(rounds * gait.track.Length)
	end
end

local speedNow = 0
local landedAt = -math.huge
local dead = false

-- An animation graph of the place's own does all of it, from what it is told
-- each frame.
local graphTrack: AnimationTrack? = nil

local function update()
	if dead or graphTrack then
		return
	end
	local state = humanoid:GetState()
	if state == State.Jumping then
		play("jump", false, 0.1)
	elseif state == State.Freefall then
		if not (current and current.slot == "jump" and current.track.IsPlaying) then
			play("fall", true, 0.2)
		end
	elseif state == State.Climbing then
		local track = play("climb", true, 0.15)
		if track then
			track:AdjustSpeed(speedNow / CLIMB_SPEED)
		end
	elseif state == State.Swimming then
		if math.abs(speedNow) > 1 then
			local track = play("swim", true, 0.25)
			if track then
				track:AdjustSpeed(math.max(math.abs(speedNow) / SWIM_SPEED, 0.5))
			end
		else
			play("swimidle", true, 0.25)
		end
	elseif state == State.Seated then
		play("sit", true, 0.2)
	elseif speedNow > STILL then
		if emote then
			stop(0.15)
		end
		move(speedNow)
	elseif emote then
		return
	elseif time() - landedAt < LAND_SECONDS then
		play("land", false, 0.08)
	else
		play("idle", true, 0.25)
	end
end

humanoid.StateChanged:Connect(function(_, new: Enum.HumanoidStateType)
	if new == State.Landed then
		landedAt = time()
		task.delay(LAND_SECONDS, update)
	elseif new == State.Jumping or new == State.Freefall then
		speedNow = 0
	end
	update()
end)
humanoid.Running:Connect(function(speed: number)
	speedNow = speed
	update()
end)
humanoid.Climbing:Connect(function(speed: number)
	speedNow = speed
	update()
end)
humanoid.Swimming:Connect(function(speed: number)
	speedNow = speed
	update()
end)

-- A tool in the hand moves the arm that holds it, over whatever the legs do.
local toolTrack: AnimationTrack? = nil
local toolWatch: RBXScriptConnection? = nil

local function playTool(slotName: string?, looped: boolean)
	if toolTrack then
		toolTrack:Stop(0.15)
		toolTrack = nil
	end
	if not slotName then
		return
	end
	local track = load(slotName, looped, if looped then Priority.Idle else Priority.Action)
	if not track then
		return
	end
	toolTrack = track
	track:Play(0.1)
	if not looped then
		track.Stopped:Once(function()
			if toolTrack == track then
				playTool(if character:FindFirstChildOfClass("Tool") then "toolnone" else nil, true)
			end
		end)
	end
end

-- (a StringValue called toolanim, put in the tool, asks for a swing)
local function toolAsked(value: Instance)
	if value.Name ~= "toolanim" or not value:IsA("StringValue") then
		return
	end
	local action = value.Value
	value:Destroy()
	if action == "Slash" then
		playTool("toolslash", false)
	elseif action == "Lunge" then
		playTool("toollunge", false)
	elseif action == "None" then
		playTool("toolnone", true)
	end
end

local function toolChanged()
	if toolWatch then
		toolWatch:Disconnect()
		toolWatch = nil
	end
	local tool = character:FindFirstChildOfClass("Tool")
	if not tool or dead then
		playTool(nil, true)
		return
	end
	playTool(if tool.RequiresHandle then "toolnone" else nil, true)
	toolWatch = tool.ChildAdded:Connect(toolAsked)
	local asked = tool:FindFirstChild("toolanim")
	if asked then
		toolAsked(asked)
	end
end
character.ChildAdded:Connect(function(child: Instance)
	if child:IsA("Tool") then
		toolChanged()
	end
end)
character.ChildRemoved:Connect(function(child: Instance)
	if child:IsA("Tool") then
		toolChanged()
	end
end)

-- Something changed in a slot: what plays from it starts again.
local function slotChanged(name: string)
	if current and current.slot == name then
		stop(0.1)
	elseif table.find(GAITS, name) then
		stopGaits(0.1)
	elseif name == "toolnone" and toolTrack then
		toolChanged()
	end
	update()
end
local function watch(slot: Instance)
	if not slot:IsA("StringValue") then
		return
	end
	local function watchClip(clip: Instance)
		if clip:IsA("Animation") then
			clip:GetPropertyChangedSignal("AnimationId"):Connect(function()
				slotChanged(slot.Name)
			end)
		end
	end
	for _, clip in slot:GetChildren() do
		watchClip(clip)
	end
	slot.ChildAdded:Connect(function(clip)
		watchClip(clip)
		slotChanged(slot.Name)
	end)
	slot.ChildRemoved:Connect(function()
		slotChanged(slot.Name)
	end)
end
for _, slot in script:GetChildren() do
	watch(slot)
end
script.ChildAdded:Connect(watch)

-- script.PlayEmote:Invoke("dance"), or with an Animation of your own.
local playEmote = script:FindFirstChild("PlayEmote")
if playEmote and playEmote:IsA("BindableFunction") then
	playEmote.OnInvoke = function(asked: any)
		local clip = if type(asked) == "string" then choose(asked) else asked
		if dead or typeof(clip) ~= "Instance" or not clip:IsA("Animation") or speedNow > STILL then
			return false
		end
		local track = animator:LoadAnimation(clip)
		track.Priority = Priority.Core
		stop(0.2)
		emote = track
		track.Stopped:Once(function()
			if emote == track then
				emote = nil
				update()
			end
		end)
		track:Play(0.2)
		return true, track
	end
end

-- What a graph can ask for by name. Anything else it asks for comes from an
-- attribute of that name on the character.
local function facts(): { [string]: number | boolean }
	local state = humanoid:GetState()
	local root = humanoid.RootPart
	local moves = if root then root.CFrame:VectorToObjectSpace(root.AssemblyLinearVelocity) else Vector3.zero
	local function round(n: number): number
		return math.round(n * 10) / 10
	end
	return {
		Speed = round(Vector3.new(moves.X, 0, moves.Z).Magnitude),
		Forward = round(-moves.Z),
		Right = round(moves.X),
		Up = round(moves.Y),
		Jumping = state == State.Jumping,
		Falling = state == State.Freefall,
		InAir = state == State.Jumping or state == State.Freefall,
		Climbing = state == State.Climbing,
		Swimming = state == State.Swimming,
		Sitting = state == State.Seated,
		HasTool = character:FindFirstChildOfClass("Tool") ~= nil,
		Health = math.round(humanoid.Health),
		Dead = dead or state == State.Dead,
	}
end

local function runGraph(graph: Instance)
	local track = (animator :: any):LoadAnimation(graph) :: AnimationTrack
	track.Priority = Priority.Core
	track.Looped = true
	graphTrack = track
	stop(0.1)
	track:Play(0.1)
	local told: { [string]: any } = {}
	local wants: { [string]: any } = {}
	game:GetService("RunService").PreAnimation:Connect(function()
		if next(wants) == nil then
			-- (known once the graph is loaded)
			wants = track:GetParameterDefaults()
		end
		local now: { [string]: any } = facts()
		for name, usual in wants do
			local value = now[name]
			local own = character:GetAttribute(name)
			if typeof(own) == typeof(usual) then
				value = own
			end
			if value ~= nil and value ~= told[name] and typeof(value) == typeof(usual) then
				told[name] = value
				track:SetParameter(name, value)
			end
		end
	end)
end

humanoid.Died:Connect(function()
	dead = true
	if graphTrack and graphTrack:GetParameterDefaults().Dead ~= nil then
		playTool(nil, true)
		return
	end
	playTool(nil, true)
	stop(0.15)
	local track = load("death", false, Priority.Action4)
	if track then
		track:Play(0.1)
		-- (its length is known once the clip is loaded)
		while track.Length == 0 and character.Parent do
			task.wait()
		end
		-- Stays down: held a moment before its end, where it would let go.
		task.wait(math.max(track.Length - 0.1, 0))
		track:AdjustSpeed(0)
	end
end)

toolChanged()
local asked = script:FindFirstChild("Graph")
if asked and asked:IsA("ObjectValue") then
	if not asked.Value then
		-- (it may still be on its way from the server)
		local waited = 0
		while not asked.Value and waited < 5 do
			waited += task.wait()
		end
	end
	local graph = asked.Value
	if graph and graph:IsA("AnimationGraphDefinition") then
		runGraph(graph)
	end
end
update()
