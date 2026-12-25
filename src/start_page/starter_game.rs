//! The Starter Game template: a small game already laid out the way a larger
//! one should be, for people to build on. Its scripts are in `starter_game/`;
//! Network, Signal and Loader do what their author wrote, with only their types
//! filled in (Signal is SignalPlus, MIT, its notice in the file). `Vide/` is the
//! UI library (MIT, its notice in `Vide/init.luau`), its modules unchanged.

use super::templates::{Inst, Patch, V::*};

/// A coin standing on its edge. Every part with the tag is one.
macro_rules! coin {
    ($path:literal, $x:literal, $z:literal) => {
        Inst { path: $path, class: "Part", props: &[
            ("Anchored", B(true)),
            ("BottomSurface", E(0)),
            ("CFrame", Cf([$x, 3.0, $z, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])),
            ("CanCollide", B(false)),
            ("Color", C8(255, 170, 0)),
            ("Material", E(1088)),
            ("Shape", E(2)),
            ("Size", V3(0.4, 3.0, 3.0)),
            ("Tags", Tags(&["Coin"])),
            ("TopSurface", E(0)),
        ] }
    };
}

/// A module inside Vide.
macro_rules! vide {
    ($name:literal) => {
        Inst { path: concat!("ReplicatedStorage/Shared/Modules/Vide/", $name), class: "ModuleScript", props: &[
            ("Source", S(include_str!(concat!("starter_game/Vide/", $name, ".luau")))),
        ] }
    };
}

/// What it changes about Baseplate.
pub(super) static STARTER_GAME: Patch = Patch {
    // (back in World.Map, in materials that need no downloads)
    remove: &["Workspace/Baseplate", "Workspace/SpawnLocation"],
    add: &[
        Inst { path: "Workspace/Map", class: "Folder", props: &[] },
        Inst { path: "Workspace/Map/Baseplate", class: "Part", props: &[
            ("Anchored", B(true)),
            ("BottomSurface", E(0)),
            ("CFrame", Cf([0.0, -8.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])),
            ("Color", C8(106, 150, 70)),
            ("Locked", B(true)),
            ("Material", E(1280)),
            ("Size", V3(2048.0, 16.0, 2048.0)),
            ("TopSurface", E(0)),
        ] },
        Inst { path: "Workspace/Map/SpawnLocation", class: "SpawnLocation", props: &[
            ("Anchored", B(true)),
            ("BottomSurface", E(0)),
            ("CFrame", Cf([0.0, 0.5, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])),
            ("Color", C8(190, 190, 190)),
            ("Duration", I(0)),
            ("Material", E(836)),
            ("Size", V3(12.0, 1.0, 12.0)),
            ("TopSurface", E(0)),
        ] },
        Inst { path: "Workspace/Map/Coins", class: "Folder", props: &[] },
        coin!("Workspace/Map/Coins/Coin@1", 20.000, 0.000),
        coin!("Workspace/Map/Coins/Coin@2", 14.142, 14.142),
        coin!("Workspace/Map/Coins/Coin@3", 0.000, 20.000),
        coin!("Workspace/Map/Coins/Coin@4", -14.142, 14.142),
        coin!("Workspace/Map/Coins/Coin@5", -20.000, 0.000),
        coin!("Workspace/Map/Coins/Coin@6", -14.142, -14.142),
        coin!("Workspace/Map/Coins/Coin@7", 0.000, -20.000),
        coin!("Workspace/Map/Coins/Coin@8", 14.142, -14.142),
        Inst { path: "ReplicatedStorage/Shared", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Loader", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Loader.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Loader/StubTemplate", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/StubTemplate.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Loader/StubTemplate/Target", class: "ObjectValue", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Modules", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Modules/Network", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Network.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Modules/Signal", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Signal.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Modules/Remotes", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Remotes.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Modules/Vide", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Vide/init.luau"))),
        ] },
        vide!("action"),
        vide!("apply"),
        vide!("batch"),
        vide!("branch"),
        vide!("changed"),
        vide!("cleanup"),
        vide!("context"),
        vide!("create"),
        vide!("defaults"),
        vide!("derive"),
        vide!("effect"),
        vide!("flags"),
        vide!("graph"),
        vide!("implicit_effect"),
        vide!("indexes"),
        vide!("lib"),
        vide!("mount"),
        vide!("read"),
        vide!("root"),
        vide!("show"),
        vide!("source"),
        vide!("spring"),
        vide!("switch"),
        vide!("timeout"),
        vide!("untrack"),
        vide!("values"),
        Inst { path: "ReplicatedStorage/Shared/Config", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Config/GameConfig", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/GameConfig.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Config/PlayerData", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/PlayerData.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/UI", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/UI/Hud", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/Hud.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/UI/CoinCounter", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/CoinCounter.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Services", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Services/Data", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Services/Data/DataServer", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/DataServer.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Services/Data/DataClient", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/DataClient.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Services/Coins", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Services/Coins/CoinsServer", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/CoinsServer.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Services/Coins/CoinsClient", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/CoinsClient.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Services/Hud", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Services/Hud/HudClient", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/HudClient.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Example", class: "Folder", props: &[] },
        Inst { path: "ReplicatedStorage/Shared/Example/ExampleServer", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/ExampleServer.luau"))),
        ] },
        Inst { path: "ReplicatedStorage/Shared/Example/ExampleClient", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/ExampleClient.luau"))),
        ] },
        Inst { path: "ServerScriptService/Main", class: "Script", props: &[
            ("Source", S(include_str!("starter_game/Main.server.luau"))),
        ] },
        Inst { path: "ServerScriptService/ReadMe", class: "ModuleScript", props: &[
            ("Source", S(include_str!("starter_game/ReadMe.luau"))),
        ] },
        Inst { path: "StarterPlayer/StarterPlayerScripts/Main", class: "LocalScript", props: &[
            ("Source", S(include_str!("starter_game/Main.client.luau"))),
        ] },
    ],
    set: &[],
};

#[cfg(test)]
mod tests {
    use super::super::templates;
    use renge_core::doc::Document;
    use renge_engine::runtime::Side;
    use renge_player::game::Game;

    fn place() -> Document {
        let t = templates::measured().into_iter().find(|t| t.place_id == templates::STARTER_GAME_PLACE_ID).unwrap();
        templates::new_place(&t, None).unwrap()
    }

    fn at(d: &Document, path: &str) -> rbx_dom_weak::types::Ref {
        path.split('/').fold(d.dom.root_ref(), |r, name| d.find_named(r, name).unwrap_or_else(|| panic!("{path}: no {name}")))
    }

    #[test]
    fn every_script_is_where_the_loader_looks() {
        let d = place();
        assert!(templates::has_builtin(templates::STARTER_GAME_PLACE_ID));
        let services = at(&d, "SharedAssets/Shared/Services");
        for feature in d.dom.get_by_ref(services).unwrap().children() {
            for module in d.dom.get_by_ref(*feature).unwrap().children() {
                let m = d.dom.get_by_ref(*module).unwrap();
                assert_eq!(m.class, "ModuleScript");
                assert!(m.name.ends_with("Server") || m.name.ends_with("Client"), "{}", m.name);
            }
        }
        for path in ["SharedAssets/Shared/Loader/StubTemplate/Target", "ServerCode/Main", "DefaultPlayer/ClientCode/Main", "World/Map/SpawnLocation"] {
            at(&d, path);
        }
        // Whole with no connection: nothing in it has to be downloaded.
        for i in d.dom.descendants_of(at(&d, "World/Map")) {
            assert!(i.class != "Texture" && i.class != "Decal", "{}", i.name);
        }
    }

    /// Saved as a project folder it is strict throughout, and opens the same.
    #[test]
    fn is_a_strict_project_folder() {
        let doc = place();
        let dir = std::env::temp_dir().join(format!("renge-starter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rep = crate::project_export::export(&doc, &dir, &Default::default()).unwrap();
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        assert!(std::fs::read_to_string(dir.join(".luaurc")).unwrap().contains("strict"));
        let (back, _) = crate::project_sync::open(&rep.project_file).unwrap();
        crate::project_config::set_active(None);
        let scripts = |d: &Document| {
            let mut all: Vec<(String, String)> = d
                .dom
                .descendants()
                .filter_map(|i| match i.properties.get(&rbx_dom_weak::ustr("Source")) {
                    Some(rbx_dom_weak::types::Variant::String(s)) => Some((i.name.clone(), s.clone())),
                    _ => None,
                })
                .collect();
            all.sort();
            all
        };
        assert_eq!(scripts(&doc), scripts(&back));
        for f in ["src/SharedAssets/Shared/Modules/Vide/init.luau", "src/SharedAssets/Shared/UI/Hud.luau", "src/ServerCode/Main.server.luau"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Played with two people: the loader runs both sides, a coin counts for
    /// the one who takes it, and only their screen says so.
    #[test]
    fn plays_with_two_players() {
        let mut game = Game::new(None);
        game.doc = place();
        game.fixed_dt = Some(1.0 / 60.0);
        game.keep_game_settings = false;
        game.start_play_multi(2, &mut (), true, None);
        let ctx = egui::Context::default();
        let tick = |game: &mut Game, n: usize| {
            for _ in 0..n {
                game.play_tick(&ctx, 1.0 / 60.0, &mut (), true, false);
            }
        };
        tick(&mut game, 240);
        let server = |game: &mut Game, code: &str| assert_eq!(game.run_luau(Side::Server, code), None);
        server(
            &mut game,
            r#"
            local Shared = game.SharedAssets.Shared
            assert(game.SharedAssets:GetAttribute("ServerReady"), "Main didn't finish")
            assert(game.ServerAssets.servicesServer.DataServer and game.ServerAssets.servicesServer.CoinsServer, "not moved")
            assert(require(Shared.Services.Data.DataServer) == require(game.ServerAssets.servicesServer.DataServer), "the stub gives another module")
            local one, two = game.Players.Player1, game.Players.Player2
            _G.before = { one.leaderstats.Coins.Value, two.leaderstats.Coins.Value }
            local coin = workspace.Map.Coins.Coin
            _G.coin = coin
            one.Character:PivotTo(CFrame.new(coin.Position))
            "#,
        );
        tick(&mut game, 60);
        server(
            &mut game,
            r#"
            assert(game.Players.Player1.leaderstats.Coins.Value == _G.before[1] + 1, "Player1 has " .. game.Players.Player1.leaderstats.Coins.Value)
            assert(game.Players.Player2.leaderstats.Coins.Value == _G.before[2], "Player2 got a coin")
            assert(not _G.coin.CanTouch and _G.coin.Transparency == 1, "the coin is still there")
            game.Players.Player1.Character:PivotTo(CFrame.new(0, 5, 0))
            "#,
        );
        for client in 0..2 {
            assert_eq!(
                game.run_luau_client(
                    client,
                    r#"
                    local player = game.Players.LocalPlayer
                    local text = player.PlayerGui.Hud.Coins.Text
                    assert(text == "Coins: " .. player.leaderstats.Coins.Value, player.Name .. " reads " .. text)
                    assert(not pcall(require, game.SharedAssets.Shared.Services.Data.DataServer), "a client ran the server's module")
                    "#,
                ),
                None
            );
        }
        tick(&mut game, 330);
        server(&mut game, r#"assert(_G.coin.CanTouch and _G.coin.Transparency == 0, "the coin never came back")"#);
        game.stop_play_now(&mut ());
    }
}
