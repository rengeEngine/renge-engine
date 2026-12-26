# Exporting a game

**File > Export Game…** turns the open place into a program of its own, for
Steam or anywhere else. Players don't need Renge Engine or an account.

Fill in the title, subtitle, version, author and icon, then:

- **Test Game** opens the main menu and the game as players will see them.
- **Export for** ticks the systems you want: Windows, macOS, Linux or several at
  once. It doesn't matter which one you are on.
- **Export…** writes the finished game into a folder you pick: an `.app` for
  macOS, a folder for Windows and Linux. With several ticked, each gets a folder
  named after its system. Exporting again replaces the earlier export and
  nothing else.
- **Make a .zip of each** adds one file per system to send or upload, such as
  `My Game-Windows.zip`.

What you fill in is saved with the place, as attributes of `DefaultUI`.

## What players get

| File | |
| --- | --- |
| `My Game.exe` (`My Game` on Linux, inside the `.app` on macOS) | The program. |
| `Data/Game.pak` | Your game: its levels, scripts, models, pictures, sounds, icon and settings. |
| `Data/Engine.pak` | The engine's own materials. |
| `Data/ENGINE-LICENSE.txt` | The engine's license, which has to stay readable. |
| `steam_api64.dll` or its like | Steam's library. |
| `phonon.dll` or its like | [Steam Audio](AUDIO.md), for 3D sound. Its license is `Data/STEAM-AUDIO-LICENSE.txt`. |

The `.pak` files are compressed and encrypted. Nothing opens them, Renge Engine's
editor included, and a game whose files were changed says so instead of
starting. An exported game also ignores `--luau`. **Keep your `.renge` file: a
game can't be turned back into one.**

This is what other engines do too, and it has the same limit: a game must be able
to read its own files, so somebody who takes the program apart can get at them
with enough work. Don't put passwords or keys in a game.

## Main menu

A game starts at a main menu with Play, Host, Join, Settings and Quit. Host and
Join are there when the game uses Steam and multiplayer.

To use your own, put a `ScreenGui` in `DefaultUI` and choose it as the
**Main menu** in Export Game. It replaces the built-in one, and isn't shown
during the game. **None** starts the game right away.

Buttons in your menu named `Play`, `Host`, `Join`, `Settings` or `Quit` work
without a script. A button with another name works if it has a `MenuAction`
attribute with one of those words. From a script in the menu, fire the
`MenuAction` BindableEvent that Renge Engine puts in it:

```lua
script.Parent:WaitForChild("MenuAction"):Fire("Play")
```

To join a lobby by its number, fire `"Join"` with the number as text:
`MenuAction:Fire("Join", "109775240123456789")`.

Only the menu's own scripts run while it is open, and there is no character; the
game's start with Play. A `Script` in the menu runs as the server's, so it can
load what the player has saved with `Saves`, or show something from
`ServerAssets` behind the menu. Save changes right away: the menu
closes at once when a game starts, without `BindToClose`.

Renge Engine tells the menu about the game with attributes:

| Attribute | |
| --- | --- |
| `Title`, `Subtitle`, `Version`, `Author` | What you filled in in Export Game. |
| `CanHost` | The game uses Steam, so Host and Join work. |
| `Message` | Why the last game ended, such as a lost connection. Add this attribute to your menu (empty) if it shows the message itself; otherwise the built-in page does. |

## The menu on Esc

During the game, Esc opens a menu with Resume, Settings, Players and leaving to
the main menu. To use your own, give a `ScreenGui` in `DefaultUI`, or one a
script puts in `PlayerGui`, the attribute `EscMenu` set to `true`. Renge Engine
shows it (`Enabled`) when Esc is pressed and hides it again. While it is open the
mouse is free, and the game gets no keys or clicks.

Buttons do what their name says, or their `MenuAction` attribute if they have
one. A script can fire the `MenuAction` BindableEvent in the menu instead.

| Action | |
| --- | --- |
| `Resume` | Closes the menu. |
| `Settings`, `Players` | Opens the built-in page. |
| `Respawn` | Resets the character. |
| `Invite` | Opens Steam's window for inviting friends. |
| `Leave` | Goes to the main menu, without asking first. |
| `Quit` | Closes the game. In the editor, both stop the test. |
| `Open` | Opens the menu itself, for a button in your game. |

A button that should do something else needs another name, or an empty
`MenuAction` attribute. When the menu opens, its attributes `CanQuit` and
`CanInvite` say whether there is a game to quit and a Steam lobby to invite to.
`Screen.MenuIsOpen`, `Screen.MenuOpened` and `Screen.MenuClosed` tell the rest of
the game.

## Your own settings page

A LocalScript can read and change the player's options, the ones in the built-in
Settings:

```lua
local settings = UserSettings():GetService("UserGameSettings")

for _, option in settings:GetOptions() do
	print(option.Group, option.Name, option.Value)
end
settings:SetOption("shadows", "full")
settings:SetOption("quality", "automatic")
settings:SetOption("volume", 50)
settings:SetOption("fullscreen", "on")
```

Each option has a `Key`, `Name`, `Group`, `Description` and `Value`, and either
`Choices` (a list of `Value` and `Name`) or `Min`, `Max` and `Suffix`. Changing a
`Fixed` one does nothing, and one with `NeedsRestart` waits for the next start.

## Graphics

Players change graphics in Settings, and their choices are kept for that game.
**Start with my graphics settings** makes the ones you use in the editor
(File > Editor Settings > Renge Engine) the starting point.

## Steam

The editor, Test Game and new games use app ID 480, Valve's test app
(Spacewar). It is for development only: friends see you playing Spacewar. To
release a game, get an app ID of your own from Valve and enter it in Export
Game. See [Multiplayer over Steam](STEAM.md).

Upload the exported folder with Valve's SteamPipe, and set the launch option to
the program inside it.

Players keep their progress when they join a friend, whoever hosts: see
[Saved data](STEAM.md#saved-data).

## Other platforms

An export is Renge Engine's player with your game beside it. Renge Engine comes
with the players for other systems, so there is nothing to set up. When one is
missing, Export Game shows an **Add…** button: choose a download of Renge
Engine for that system, of the same version, as the `.zip` or `.tar.gz` it came
in. That is needed once.

- Exporting for macOS or Linux on Windows: give players the `.zip`. A folder
  made on Windows doesn't say which files may be run.
- Mac apps exported on a Mac are signed ad hoc, not notarized: players who
  download one outside Steam get a warning until you sign it with your own Apple
  Developer ID. Ones exported on Windows or Linux aren't signed as an app, so
  sign them on a Mac first: `codesign --force --deep --sign - Game.app`.
- The window says so when a player is only for some computers, such as Macs with
  Apple Silicon.
- On Windows your icon is used for the window. The `.exe` file keeps the
  engine's.

## What to check before selling

- Assets named by an online ID aren't put in the export. Import the files
  instead: [your own assets](CUSTOM-ASSETS.md).
- Renge Engine is GPL-3.0: whoever gets your game must be offered the source
  code of the engine in it, with your changes to the engine.
  `ENGINE-LICENSE.txt` in the export says so. Steam's library is Valve's own
  and not free software. Steam Audio is Apache-2.0, but on Windows, Linux and
  Intel Macs it has parts by Intel that may only be passed on unchanged
  (`STEAM-AUDIO-LICENSE.txt`). Ask someone qualified whether these together suit
  your release.

## Code

- `src/export_game.rs`: the window and the exporter.
- `src/export_players.rs`: the players for each system, and the `.zip`.
- `tools/players.sh`: puts the players into the apps. Each packaging script
  (`tools/macos/bundle.sh`, `tools/windows/portable.sh`, `tools/linux/package.sh`)
  keeps its own in `target/players` and takes the others from there.
- `crates/renge-core/src/game_info.rs`: what describes a game, and the
  `Data` folder of an export.
- `crates/renge-core/src/game_pack.rs`: the `.pak` files.
- `crates/renge-player/src/main_menu.rs`, `game_mode.rs`: the menu, and
  going between it and the game.
- `crates/renge-player/src/game_menu.rs`, `menu_ui.rs`: the Esc menu and
  the settings both share.

## From the command line

```sh
renge-engine --export-game OUT_DIR place.renge [--platform Windows,macOS,Linux|all] [--zip]
renge-engine --add-player Linux renge-engine-linux-x86_64.tar.gz
```

`renge-player place.renge --main-menu` starts a place the way an export does.
