# Text and voice chat

Both work in the editor's Play, in the player, in exported games, and between
players over Steam and in a Team Test. The host's computer decides who gets
what: a player can't write or speak as somebody else, and too many or too long
messages stop there.

## Text chat

Every game has a chat window and bubbles without any script. `TextChat`
is how scripts take part.

A channel for one team (a Script in ServerCode):

```lua
local Players = game:GetService("Players")
local TextChat = game:GetService("TextChat")

local channel = Instance.new("TextChannel")
channel.Name = "Red"
channel.Parent = TextChat:WaitForChild("TextChannels")

local function teamChanged(player)
	if player.Team and player.Team.Name == "Red" then
		channel:AddUserAsync(player.UserId)
	else
		local source = channel:FindFirstChild(player.Name)
		if source then source:Destroy() end
	end
end

local function joined(player)
	player:GetPropertyChangedSignal("Team"):Connect(function() teamChanged(player) end)
	teamChanged(player)
end
Players.PlayerAdded:Connect(joined)
for _, player in Players:GetPlayers() do joined(player) end
```

Only members get what is said in it. A LocalScript speaks there with
`TextChat.TextChannels.Red:SendAsync("Push now!")`.

A command (a Script):

```lua
local command = Instance.new("TextChatCommand")
command.PrimaryAlias = "/run"
command.Triggered:Connect(function(source, text)
	local player = game:GetService("Players"):GetPlayerByUserId(source.UserId)
	local humanoid = player and player.Character and player.Character:FindFirstChildOfClass("Humanoid")
	if humanoid then humanoid.WalkSpeed = 32 end
end)
command.Parent = game:GetService("TextChat")
```

A line only this player sees (a LocalScript):

```lua
local channels = game:GetService("TextChat"):WaitForChild("TextChannels")
channels:WaitForChild("RBXGeneral"):DisplaySystemMessage("Round 2 starts now.")
```

- `TextChannel.ShouldDeliverCallback(message, target)`, set in a Script, decides
  for each member whether they get a message.
- `TextChat.OnIncomingMessage(message)`, set in a LocalScript, changes how
  messages look.
- Players whisper with `/w Name hello`.
- A message has at most 200 characters. A player can send a few at once, then
  about one every 1.3 seconds; more come back as `Floodchecked`.

## Voice chat

Voice is off until the game turns it on, and even then every player's microphone
stays off until they switch it on themselves, in every game anew. A script can't
do it for them. The button at the bottom left shows whether it is on; Esc >
Settings > Voice has push-to-talk, the choice of microphone and the volume, and
Esc > Players has a **Mute** button for each player (voice and text).

Turning it on, in a Script:

```lua
local VoiceChatService = game:GetService("VoiceChatService")
VoiceChatService.Enabled = true
VoiceChatService.VoiceRange = 60 -- studs a voice carries; 0: everywhere
```

Voices come from the speaker's head and fade out with distance.

While voice is on, each player has an `AudioDeviceInput` in their Player:

| | |
|---|---|
| `Active` | Their microphone is on. Only to read. |
| `IsSpeaking` | They are speaking now. Only to read. |
| `Muted` | The game mutes them (set it in a Script). |
| `Volume` | How loud the others hear them, 0 to 3. |
| `SetUserIdAccessList` | UserIds that may not hear them or, with `AccessType` `Allow`, the only ones who may. |

`ShouldHearCallback` decides who hears whom. It gets two players and returns
`false` (no), `true` (yes, at full volume wherever they are) or nothing (by
distance, as usual). A radio for each team:

```lua
local VoiceChatService = game:GetService("VoiceChatService")
VoiceChatService.Enabled = true
VoiceChatService.ShouldHearCallback = function(speaker, listener)
	if speaker:GetAttribute("Radio") and speaker.Team == listener.Team then
		return true
	end
end
```

It is asked a few times a second while someone speaks, and must not wait. If it
fails, nobody hears that player.

Showing who speaks (a LocalScript):

```lua
local Players = game:GetService("Players")
local function watch(player)
	local device = player:WaitForChild("AudioDeviceInput", 60)
	if not device then return end
	device:GetPropertyChangedSignal("IsSpeaking"):Connect(function()
		print(player.Name, device.IsSpeaking and "speaks" or "is quiet")
	end)
end
Players.PlayerAdded:Connect(watch)
for _, player in Players:GetPlayers() do task.spawn(watch, player) end
```

### Good to know

- With a range, a voice comes from where its speaker stands ([AUDIO.md](AUDIO.md)).
- Sound goes to the host's computer and from there only to those who may hear it.
  It is never saved, not even by `RENGE_AUDIO_CAPTURE`.
- A listener hears at most 8 people at once, the nearest ones.
- macOS asks the first time a player switches the microphone on. If you sign
  an exported game with the hardened runtime, give it the
  `com.apple.security.device.audio-input` entitlement.

### Testing without a microphone

`RENGE_FAKE_MIC` takes the microphone's place: a pitch in Hz (`440`), a `.wav`
file, `none` (there is no microphone) or `unplug:3` (it is pulled out after 3
seconds). The player still switches it on; `on:440` is on from the start, for
runs with `--headless`. `RENGE_VOICE_METER=1` prints once a
second whom each player hears, how loud on each side and at what pitch, also
with `RENGE_NO_AUDIO=1`.
