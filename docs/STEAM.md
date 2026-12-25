# Multiplayer over Steam

Renge Engine has no servers. Playing and editing with
other people goes through Steam: friends-only lobbies to find each other, and
Steam's peer-to-peer networking between the computers. Everyone needs Steam
running, a Steam account, and the same version of Renge Engine.

## Using it

The **Steam** menu (or **Collaborate**) opens one window:

- **Host Play** opens the place in a player window friends can join, up to 8
  players with you. Closing the editor ends it.
- **Edit Together** shares the open place. Friends get their own copy, everyone's
  changes show up for everyone, and each person saves their own file.
- **Team Test**, while editing together, runs the shared place as it is now
  in a player window. Everyone else gets a **Join Team Test** button in the Steam
  window. You all play in one game, with the starter's computer as the server, and
  can go on editing meanwhile. Closing the starter's player window ends it.
- **Join a friend** by accepting their Steam invite or entering their lobby number.

Use the lobby number the first time. Steam starts with the first session or
join, so an invite accepted before that opens Spacewar instead of the editor.

A session goes on while a window is minimised or covered.

From the command line: `--play-host` (add `--headless` for a server alone),
`--play-connect LOBBY`, `+connect_lobby LOBBY`.

To try it with a friend on Windows, `tools/windows/portable.sh` builds a zip that
runs without installing, from a Mac or Linux. Everyone should use the same build.

## Saved data

The host's computer runs the game, so that is where DataStores save. In an
exported game, a player's own data also follows them: they bring it when they
join, the host's game loads it as usual, and what the game saves of theirs goes
back to their computer. The next host, or a game they play alone, goes on from
there.

Scripts need nothing special. Data is a player's when their `UserId` is in the
key, the scope or the store's name (`"Player_" .. player.UserId`), or is the only
one in the user IDs given to `SetAsync`. Everything else stays with the host.

- Save in `PlayerRemoving` and `BindToClose`, and now and then in between. A
  player who leaves waits up to a few seconds for what is saved then. One whose
  game or connection breaks off has what was saved until then.
- When both computers have data under the same key, the one saved last counts.
  The other stays among the key's versions.
- A player's `UserId` comes from their Steam account, and is remembered for
  playing without Steam. What someone saved before their first time with Steam
  becomes theirs.
- The save file is on the player's computer, so they can change it. Don't rely on
  it for anything where cheating would hurt others.
- In the editor, Host Play and Team Test keep all data with the host.

## Limits of editing together

- The last change to a property wins. A script is one property: if two people
  edit the same script at once, the later text replaces the other's.
- Undoing your own script or terrain change puts back what was there before it,
  which can also undo what someone else did to the same script or terrain since.

## App ID

The editor uses 480, Valve's test app (Spacewar), for development only: friends
see you playing Spacewar. An exported game uses the app ID entered in
[Export Game](EXPORT.md), or 480 until there is one.

`RENGE_STEAM_APP_ID=123456` in the environment overrides both.

## Building

`crates/renge-steam` uses the `steamworks` crate. Its library
(`libsteam_api.dylib`, `libsteam_api.so` or `steam_api64.dll`) is put beside
the binary by the build and must stay there; the packaging scripts copy it.
It is Valve's proprietary library: check that shipping it fits this project's
GPL licence. A build without it, and without multiplayer:

```sh
cargo build --release --no-default-features --features desktop
```

## Code

- `crates/renge-steam`: Steam itself, lobbies and `Link`, a connection
  (tests use in-process links, so they need no Steam).
- `crates/renge-steam/src/relay.rs`: a team test's local half. Steam gives its
  connections to one process, and that is the editor, so the player window talks
  to its editor over the loopback address and the editor passes messages on.
- `crates/renge-player/src/play_network.rs`: networked Play.
- `crates/renge-engine/src/domains/data_share.rs` and
  `crates/renge-player/src/play_network_saves.rs`: saved data that follows a
  player.
- `crates/renge-player/src/co_edit.rs`: editing together. The host puts all
  changes in order and passes them on.
- `src/steam_ui.rs`: the window.
