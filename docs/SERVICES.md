# Services

A place's top level is made of services. Each has one name, the same in the
Explorer, in scripts, in error messages and in project folders:

```lua
local SharedAssets = game:GetService("SharedAssets")
local Frame = game:GetService("Frame")

world.Door.Transparency = 0.5
Frame.Heartbeat:Connect(function(seconds) end)
```

| Name | What it is for | Class |
|---|---|---|
| `World` | Everything in the 3D scene. Scripts also have it as `world` | `Workspace` |
| `SharedAssets` | Things both the server and the players use | `ReplicatedStorage` |
| `ServerAssets` | Things only the server can see | `ServerStorage` |
| `ServerCode` | Scripts that run on the server | `ServerScriptService` |
| `StartupCode` | Runs first, while a game loads | `ReplicatedFirst` |
| `DefaultUI` | Menus and on-screen displays every player gets | `StarterGui` |
| `DefaultPlayer` | How players start out | `StarterPlayer` |
| `DefaultItems` | Tools players start with | `StarterPack` |
| `Audio` | Sounds and sound settings | `SoundService` |
| `Materials` | Your own materials | `MaterialService` |
| `TextChat` | Text chat | `TextChatService` |
| `Input` | Keys, mouse and gamepads | `UserInputService` |
| `InputActions` | Binding actions to keys and buttons | `ContextActionService` |
| `Frame` | Runs code every frame; whether this is the server or a client | `RunService` |
| `Motion` | Moves properties smoothly from one value to another | `TweenService` |
| `Saves` | What a game keeps between sessions | `DataStoreService` |
| `Tags` | Labels on instances, and finding them by label | `CollectionService` |
| `Screen` | The menu, the selection and the size of the screen | `GuiService` |
| `Http` | Web requests and JSON | `HttpService` |
| `Pathfinding` | Finding a way through the World | `PathfindingService` |
| `Physics` | Collision groups | `PhysicsService` |
| `Prompts` | Press-E prompts | `ProximityPromptService` |
| `Preloader` | Loading assets ahead of time | `ContentProvider` |
| `Localization` | Translations | `LocalizationService` |
| `Text` | Measuring and filtering text | `TextService` |
| `Haptics` | Gamepad vibration | `HapticService` |
| `ClientCode` | In DefaultPlayer: scripts that run for each player | `StarterPlayerScripts` |
| `CharacterCode` | In DefaultPlayer: scripts put into each character | `StarterCharacterScripts` |

`Players`, `Lighting`, `Teams`, `Debris` and the rest go by their class.

## Older places and scripts

The class is what each service was called before, and still works as a name:
`game:GetService("ReplicatedStorage")`, `game.Workspace` and `workspace` find the
same services, and `ClassName` and `IsA` use it. Opening an older place shows
today's names, except for a service someone renamed. A project folder made
earlier keeps its folder names and opens as it is.

What has to change is a script that compares names as text:
`part.Parent.Name == "Workspace"` is now `part.Parent == world`.

`Frame` is also the class of a UI element. The two never meet: the service is
only found by `game:GetService("Frame")` or `game.Frame`.

The names are in one table, `SERVICES` in `crates/renge-core/src/file_types.rs`.
