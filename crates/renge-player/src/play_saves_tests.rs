//! A player's saved data over the whole way: joining, playing, leaving, and
//! a host who stops.
use super::*;
use renge_engine::runtime::domains::data::share::Keeper;
use renge_steam::Peer as Who;
use std::sync::Mutex;

const DT: f32 = 1.0 / 60.0;
const ANN: i64 = 22_202;

/// Loads on PlayerAdded, and saves when the player goes or the server stops,
/// as games do.
const GAME: &str = r#"
    local store = game:GetService("DataStoreService"):GetDataStore("Data_v1")
    local coins = {}
    local function save(p) store:SetAsync("Player_" .. p.UserId, coins[p]) end
    local function add(p)
        coins[p] = store:GetAsync("Player_" .. p.UserId) or 0
        print("LOADED " .. p.UserId .. " " .. coins[p])
        coins[p] += 10
    end
    game.Players.PlayerAdded:Connect(add)
    game.Players.PlayerRemoving:Connect(function(p)
        LEAVE
    end)
    game:BindToClose(function()
        task.wait(0.2)
        for p in coins do save(p) end
    end)
    for _, p in game.Players:GetPlayers() do add(p) end
"#;

/// Starts `session` with saved data of its own: the DataStores choose their
/// file when the game starts.
fn start(session: &mut Session) {
    static NEXT: Mutex<u32> = Mutex::new(0);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    *next += 1;
    let dir = std::env::temp_dir().join(format!("renge_host{next}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("RENGE_LOCAL_DATASTORE_DIR", &dir);
    session.step();
    session.dir = dir;
}

struct Session {
    host: Game,
    server: Network,
    door: renge_steam::local::Door,
    dir: std::path::PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Session {
    fn new(leave: &str) -> Self {
        let mut host = Game::new(None);
        host.keep_game_settings = false;
        let scripts = host.doc.find_child(host.doc.dom.root_ref(), "ServerScriptService").unwrap();
        let script = InstanceBuilder::new("Script").with_name("Data").with_property("Source", GAME.replace("LEAVE", leave));
        host.doc.dom.insert(scripts, script);
        let (mut server, door) = Network::for_test(false);
        let Network::Host(d, _) = &mut server else { unreachable!() };
        d.saves.game = Some("Coins".into());
        let mut session = Self { host, server, door, dir: Default::default() };
        start(&mut session);
        session
    }

    fn step(&mut self) {
        self.server.tick(&mut self.host, &mut (), &egui::Context::default(), DT, false, true).unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }

    fn said(&self, what: &str) -> bool {
        self.host.log.iter().any(|l| l.text.contains(what))
    }

    fn log(&self) -> String {
        self.host.log.iter().map(|l| format!("{}\n", l.text)).collect()
    }

    fn peers(&self) -> usize {
        let Network::Host(_, peers) = &self.server else { unreachable!() };
        peers.len()
    }
}

struct Friend {
    game: Game,
    net: Network,
}

impl Friend {
    fn join(session: &Session, file: &std::path::Path, title: &str) -> Self {
        let link = session.door.join_as(Who { steam_id: 0x0110_0001_0000_0000 + ANN as u64, name: "Ann".into() });
        let mut net = Network::guest(link);
        let Network::Guest(guest) = &mut net else { unreachable!() };
        guest.saves.keeper = Keeper::new(ANN, file.into());
        guest.saves.game = Some(title.into());
        let mut game = Game::new(None);
        game.keep_game_settings = false;
        Self { game, net }
    }

    fn step(&mut self) -> Result<(), String> {
        self.net.tick(&mut self.game, &mut (), &egui::Context::default(), DT, false, true)
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
    }
}

fn play_and_leave(session: &mut Session, file: &std::path::Path, loaded: i64) {
    let mut friend = Friend::join(session, file, "Coins");
    until("the friend plays", || {
        session.step();
        friend.step().unwrap();
        friend.game.is_playing()
    });
    let line = format!("LOADED {ANN} {loaded}");
    assert!(session.said(&line), "wanted {line}: {}", session.log());
    friend.net.leave(&mut friend.game, &mut ());
    until("the friend is out", || {
        session.step();
        friend.step().unwrap();
        friend.net.over(&friend.game)
    });
    drop(friend);
    until("the host lets go", || {
        session.step();
        session.peers() == 0
    });
    assert!(session.host.is_playing(), "the others play on");
}

fn file(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("renge_saves_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("save.json")
}

#[test]
fn progress_follows_a_player_from_one_host_to_another() {
    let file = file("hosts");
    // (the second game takes a moment to save)
    let (mut first, mut second) = (Session::new("save(p)"), Session::new("task.wait(0.2) save(p)"));
    play_and_leave(&mut first, &file, 0);
    play_and_leave(&mut second, &file, 10);
    play_and_leave(&mut first, &file, 20);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_host_who_stops_saves_everyone_first() {
    let file = file("stop");
    let mut session = Session::new("");
    let mut friend = Friend::join(&session, &file, "Coins");
    until("the friend plays", || {
        session.step();
        friend.step().unwrap();
        friend.game.is_playing()
    });
    session.server.leave(&mut session.host, &mut ());
    let mut told = None;
    until("the session is over", || {
        session.step();
        if session.host.close_finished() {
            session.host.stop_play(&mut ());
        }
        if told.is_none() {
            told = friend.step().err();
        }
        if told.is_some() {
            // (as the app does)
            friend.net = Network::guest(session.door.join());
        }
        session.server.over(&session.host)
    });
    assert_eq!(told.as_deref(), Some("The host ended the game"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(&format!("Player_{ANN}")), "{text}");
    session.step();
    assert!(!session.host.is_playing(), "it doesn't start again");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn another_games_data_stays_out() {
    let file = file("other");
    let mut mine = Session::new("save(p)");
    play_and_leave(&mut mine, &file, 0);
    let mut session = Session::new("save(p)");
    let mut friend = Friend::join(&session, &file, "Another game");
    until("the friend plays", || {
        session.step();
        friend.step().unwrap();
        friend.game.is_playing()
    });
    assert!(session.said(&format!("LOADED {ANN} 0")), "{}", session.log());
    drop(friend);
    until("the host notices", || {
        session.step();
        session.peers() == 0
    });
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}
