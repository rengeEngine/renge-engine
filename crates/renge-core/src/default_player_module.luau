-- Renge Engine built-in fallback PlayerModule when Studio content is unavailable.
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
local controlsEnabled = true
local moveVector = Vector3.zero

local function getHumanoid()
	local ch = player and player.Character
	return ch and ch:FindFirstChildOfClass("Humanoid") or nil
end

local Controls = {}
-- What each frame's input goes to; games put their own function here.
function Controls.moveFunction(_, direction, relativeToCamera)
	local hum = getHumanoid()
	if hum then
		hum:Move(direction, relativeToCamera)
	end
end
function Controls:GetMoveVector()
	if not controlsEnabled then
		return Vector3.zero
	end
	return moveVector
end
function Controls:IsEnabled()
	return controlsEnabled
end
function Controls:Enable(enablePlayerControls)
	if enablePlayerControls == false then
		self:Disable()
		return
	end
	controlsEnabled = true
end
function Controls:Disable()
	if controlsEnabled then
		controlsEnabled = false
		moveVector = Vector3.zero
		local hum = getHumanoid()
		if hum then
			hum:Move(Vector3.zero, false)
		end
	end
end
function Controls:GetActiveController()
	return self
end
function Controls:GetClickToMoveController()
	return self
end

local Cameras = {}
function Cameras:GetActiveCameraController()
	return self
end
function Cameras:GetActiveTransparencyController()
	return nil
end

local PlayerModule = {}
function PlayerModule.new()
	return setmetatable({ controls = Controls, cameras = Cameras }, { __index = PlayerModule })
end
function PlayerModule:GetControls()
	return self.controls
end
function PlayerModule:GetCameras()
	return self.cameras
end
function PlayerModule:GetClickToMoveController()
	return self.controls
end

if player then
	-- The camera. Each frame it turns the view the camera has now (so a game's
	-- script may turn it as well) by the input since the last frame, and puts
	-- it at its subject: behind it, or in its head in first person.
	local MOUSE_TURN = 0.006 -- radians per point of mouse motion
	local STICK_TURN = 3.5 -- radians per second with the stick all the way over
	local STICK_REST = 0.15 -- a stick nearer to its middle than this is let go
	local PITCH_LIMIT = math.rad(80)
	local START_PITCH = -0.35
	local HEAD_HEIGHT = Vector3.new(0, 1.5, 0)
	local FIRST_PERSON_ZOOM = 0.5
	local WALL_GAP = 0.5

	local turnX, turnY = 0, 0
	local zoom = 12
	local firstPerson = false
	local mouseDrag = false
	local moveStick, lookStick = Vector3.zero, Vector3.zero

	UserInputService.InputBegan:Connect(function(input, gpe)
		if gpe then return end
		if input.UserInputType == Enum.UserInputType.MouseButton2 then
			mouseDrag = true
		end
	end)
	UserInputService.InputEnded:Connect(function(input)
		if input.UserInputType == Enum.UserInputType.MouseButton2 then
			mouseDrag = false
		elseif input.KeyCode == Enum.KeyCode.Thumbstick1 then
			moveStick = Vector3.zero
		elseif input.KeyCode == Enum.KeyCode.Thumbstick2 then
			lookStick = Vector3.zero
		end
	end)
	UserInputService.InputChanged:Connect(function(input, gpe)
		if input.UserInputType == Enum.UserInputType.MouseMovement then
			-- (Delta stays zero while nothing holds the mouse. A script that
			-- locks it in third person gets a camera that turns, too.)
			if mouseDrag or firstPerson or UserInputService.MouseBehavior == Enum.MouseBehavior.LockCenter then
				turnX += input.Delta.X * MOUSE_TURN
				turnY += input.Delta.Y * MOUSE_TURN
			end
		elseif input.KeyCode == Enum.KeyCode.Thumbstick1 then
			moveStick = input.Position
		elseif input.KeyCode == Enum.KeyCode.Thumbstick2 then
			lookStick = input.Position
		elseif not gpe and input.UserInputType == Enum.UserInputType.MouseWheel then
			zoom = math.clamp(zoom - input.Position.Z * 1.5, player.CameraMinZoomDistance, math.max(player.CameraMinZoomDistance, player.CameraMaxZoomDistance))
		end
	end)
	UserInputService.WindowFocusReleased:Connect(function()
		mouseDrag = false
	end)

	-- First person holds the mouse in the middle and turns the character with
	-- the view. Only what was set here is put back.
	local function setFirstPerson(on)
		if on then
			UserInputService.MouseBehavior = Enum.MouseBehavior.LockCenter
		end
		if on == firstPerson then
			return
		end
		firstPerson = on
		if not on and UserInputService.MouseBehavior == Enum.MouseBehavior.LockCenter then
			UserInputService.MouseBehavior = Enum.MouseBehavior.Default
		end
		pcall(function()
			UserSettings():GetService("UserGameSettings").RotationType = if on
				then Enum.RotationType.CameraRelative
				else Enum.RotationType.MovementRelative
		end)
	end

	-- The body the camera is inside of isn't drawn; what it holds is.
	local hiddenBody = nil
	local hiddenAdded = nil
	local function hidePart(part, amount)
		if part:IsA("BasePart") and not part:FindFirstAncestorWhichIsA("Tool") then
			part.LocalTransparencyModifier = amount
		end
	end
	local function hideBody(body)
		if body == hiddenBody then
			return
		end
		if hiddenBody then
			hiddenAdded:Disconnect()
			for _, part in hiddenBody:GetDescendants() do
				hidePart(part, 0)
			end
		end
		hiddenBody = body
		if body then
			hiddenAdded = body.DescendantAdded:Connect(function(part)
				hidePart(part, 1)
			end)
			for _, part in body:GetDescendants() do
				hidePart(part, 1)
			end
		end
	end

	-- Where the camera looks from in first person, and whose body that is.
	local function subjectOf(cam)
		local subject = cam.CameraSubject
		if not (subject and subject:IsDescendantOf(workspace)) then
			subject = getHumanoid()
		end
		if not subject then
			return nil
		end
		if subject:IsA("Humanoid") then
			local body = subject.Parent
			local root = body and (subject.RootPart or body:FindFirstChild("HumanoidRootPart") or body.PrimaryPart or body:FindFirstChild("Torso") or body:FindFirstChild("UpperTorso"))
			if not root then
				return nil
			end
			return root.Position + HEAD_HEIGHT + root.CFrame:VectorToWorldSpace(subject.CameraOffset), body, root
		elseif subject:IsA("BasePart") then
			return subject.Position, nil, nil
		elseif subject:IsA("Model") then
			return subject:GetPivot().Position, nil, nil
		end
		return nil
	end

	-- How far back the camera can go before something solid is in the way.
	local wallParams = RaycastParams.new()
	wallParams.FilterType = Enum.RaycastFilterType.Exclude
	local wallBody = nil
	local function clearDistance(focus, back, distance, body)
		if body ~= wallBody then
			wallBody = body
			wallParams.FilterDescendantsInstances = if body then { body } else {}
		end
		local from, left = focus, distance + WALL_GAP
		for _ = 1, 8 do
			local hit = workspace:Raycast(from, back * left, wallParams)
			if not hit then
				break
			end
			local part = hit.Instance
			local model = part:FindFirstAncestorOfClass("Model")
			local someone = model and model:FindFirstChildOfClass("Humanoid")
			if part.CanCollide and part.Transparency < 0.25 and not someone then
				return math.clamp((hit.Position - focus).Magnitude - WALL_GAP, FIRST_PERSON_ZOOM, distance)
			end
			left -= hit.Distance + 0.05
			if left <= 0 then
				break
			end
			from = hit.Position + back * 0.05
		end
		return distance
	end

	local function stickOver(stick)
		return if stick.Magnitude > STICK_REST then stick else Vector3.zero
	end

	local seenRoot = nil
	RunService:BindToRenderStep("cameraRenderUpdate", Enum.RenderPriority.Camera.Value, function(dt)
		local cam = workspace.CurrentCamera
		local focus, body, root
		if cam and cam.CameraType == Enum.CameraType.Custom then
			focus, body, root = subjectOf(cam)
		end
		if not focus then
			turnX, turnY = 0, 0
			setFirstPerson(false)
			hideBody(nil)
			return
		end
		local nearest = math.max(player.CameraMinZoomDistance, FIRST_PERSON_ZOOM)
		local distance = if player.CameraMode == Enum.CameraMode.LockFirstPerson
			then FIRST_PERSON_ZOOM
			else math.clamp(zoom, nearest, math.max(nearest, player.CameraMaxZoomDistance))
		setFirstPerson(distance < 1)

		-- From where it looks alone: a tilt a script added (a lean, a head bob)
		-- is dropped here, not turned into a turn frame after frame.
		local right, look = cam.CFrame.RightVector, cam.CFrame.LookVector
		local yaw = math.atan2(-look.X, -look.Z)
		if math.abs(look.Y) > 0.999 then
			yaw = math.atan2(-right.Z, right.X)
		end
		local pitch = math.asin(math.clamp(look.Y, -1, 1))
		if root and root ~= seenRoot and body == player.Character then
			-- A new character: look where it looks.
			seenRoot = root
			local ahead = root.CFrame.RightVector
			yaw = math.atan2(-ahead.Z, ahead.X)
			pitch = if firstPerson then 0 else START_PITCH
		end
		local stick = stickOver(lookStick)
		yaw -= turnX + stick.X * STICK_TURN * dt
		pitch = math.clamp(pitch - turnY + stick.Y * STICK_TURN * dt, -PITCH_LIMIT, PITCH_LIMIT)
		turnX, turnY = 0, 0

		local rot = CFrame.fromOrientation(pitch, yaw, 0)
		if not firstPerson then
			distance = clearDistance(focus, -rot.LookVector, distance, body)
		end
		hideBody(if distance < 1 then body else nil)
		cam.Focus = CFrame.new(focus)
		cam.CFrame = rot + (focus - rot.LookVector * distance)
	end)

	RunService:BindToRenderStep("ControlScriptRenderstep", Enum.RenderPriority.Input.Value, function()
		local ch = player.Character
		local hum = ch and ch:FindFirstChildOfClass("Humanoid")
		if controlsEnabled and hum then
			local kx, ky = 0, 0
			local jump = false
			if not UserInputService:GetFocusedTextBox() then
				if UserInputService:IsKeyDown(Enum.KeyCode.W) or UserInputService:IsKeyDown(Enum.KeyCode.Up) then ky += 1 end
				if UserInputService:IsKeyDown(Enum.KeyCode.S) or UserInputService:IsKeyDown(Enum.KeyCode.Down) then ky -= 1 end
				if UserInputService:IsKeyDown(Enum.KeyCode.D) or UserInputService:IsKeyDown(Enum.KeyCode.Right) then kx += 1 end
				if UserInputService:IsKeyDown(Enum.KeyCode.A) or UserInputService:IsKeyDown(Enum.KeyCode.Left) then kx -= 1 end
				if UserInputService:IsKeyDown(Enum.KeyCode.Space) then jump = true end
			end
			if UserInputService:IsGamepadButtonDown(Enum.UserInputType.Gamepad1, Enum.KeyCode.ButtonA) then jump = true end
			local stick = stickOver(moveStick)
			local mx = kx + stick.X
			local my = ky + stick.Y
			local mag = math.sqrt(mx * mx + my * my)
			if mag > 1 then
				mx /= mag
				my /= mag
			end
			moveVector = Vector3.new(mx, 0, -my)
			Controls.moveFunction(player, moveVector, true)
			if jump then
				hum.Jump = true
			end
		end
	end)
end

return PlayerModule.new()
