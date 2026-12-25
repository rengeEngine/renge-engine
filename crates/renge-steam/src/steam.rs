//! The Steam side of a session. One thread owns the lobbies and sockets, runs
//! Steam's callbacks and moves every link's queues.
use crate::link::{Link, Peer, Pump, Sent, Shared, Wire};
use crate::{connect_string, Friend, Mode, Status};
use renge_core::mech::{
    STEAM_ADMIT_WAIT_MS, STEAM_BUSY_STEP_MS, STEAM_CONNECT_TIMEOUT_MS, STEAM_IDLE_STEP_MS, STEAM_IDLE_TIMEOUT_MS,
    STEAM_LOBBY_MEMBERS, STEAM_SEND_BUFFER_BYTES, STEAM_SEND_RATE_MAX, STEAM_SEND_RATE_MIN,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use steamworks::networking_sockets::{ListenSocket, NetConnection, NetworkingSockets};
use steamworks::networking_types::{
    AppNetConnectionEnd, ConnectionRequest, ListenSocketEvent, NetConnectionEnd, NetworkingConfigEntry,
    NetworkingConfigValue, NetworkingConnectionState, NetworkingIdentity, SendFlags,
};
use steamworks::{
    CallbackHandle, Client, FriendFlags, FriendState, GameLobbyJoinRequested, GameRichPresenceJoinRequested, LobbyId,
    LobbyType, SteamError, SteamId,
};

/// Valve's public test app, which the editor and games without an app of
/// their own run as; Steam then shows their players in "Spacewar".
const TEST_APP_ID: u32 = renge_core::game_info::STEAM_TEST_APP;
/// Lobby data: what the session is, and the renge version that speaks it.
const LOBBY_MODE: &str = "renge_mode";
const LOBBY_VERSION: &str = "renge_version";
const LOBBY_NAME: &str = "name";
/// Both ends run the same message formats only at the same version.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Messages taken from Steam at a time.
const RECEIVE_BATCH: usize = 32;
const RTT_EVERY: Duration = Duration::from_millis(250);

/// The app an exported game runs as (`set_app_id`); 0 for the test app.
static APP_ID: AtomicU32 = AtomicU32::new(0);

/// Runs as the Steam app `id` from here on. The editor never calls this: it
/// is always the test app.
pub fn set_app_id(id: u32) {
    APP_ID.store(id, Ordering::Relaxed);
}

/// The app this process is on Steam: RENGE_STEAM_APP_ID (for checks), else
/// the exported game's, else the test app.
fn app_id() -> u32 {
    std::env::var("RENGE_STEAM_APP_ID")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&id| id != 0)
        .unwrap_or(match APP_ID.load(Ordering::Relaxed) {
            0 => TEST_APP_ID,
            id => id,
        })
}

enum Command {
    Host { mode: Mode, name: String, status: Weak<Mutex<Status>>, links: Sender<Link> },
    HostTest { lobby: LobbyId, status: Weak<Mutex<Status>>, links: Sender<Link> },
    JoinTest { lobby: LobbyId, host: SteamId, shared: Arc<Shared>, peer: Arc<Mutex<Peer>> },
    Join { lobby: LobbyId, mode: Mode, shared: Arc<Shared>, peer: Arc<Mutex<Peer>> },
    Probe { lobby: LobbyId, done: Box<dyn FnOnce(Result<Mode, String>) + Send> },
}

struct Service {
    client: Client,
    commands: Sender<Command>,
    /// Lobbies the user asked to join from Steam's own windows.
    requests: Arc<Mutex<VecDeque<u64>>>,
}

static SERVICE: Mutex<Option<Arc<Service>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn running() -> Option<Arc<Service>> {
    lock(&SERVICE).clone()
}

/// Connects to the Steam client, the first time.
fn service() -> Result<Arc<Service>, String> {
    let mut slot = lock(&SERVICE);
    if let Some(service) = &*slot {
        return Ok(Arc::clone(service));
    }
    let client = Client::init_app(app_id()).map_err(|e| match e {
        steamworks::SteamAPIInitError::NoSteamClient(_) => {
            "Steam isn't running. Start Steam, sign in, and try again".to_string()
        }
        steamworks::SteamAPIInitError::VersionMismatch(_) => "Steam is out of date. Update it and try again".into(),
        steamworks::SteamAPIInitError::FailedGeneric(why) => format!("Steam didn't start: {why}"),
    })?;
    client.networking_utils().init_relay_network_access();
    let requests = Arc::new(Mutex::new(VecDeque::new()));
    let (commands, rx) = channel();
    let asked = Arc::clone(&requests);
    let lobby_asked = client.register_callback(move |e: GameLobbyJoinRequested| {
        lock(&asked).push_back(e.lobby_steam_id.raw());
    });
    let asked = Arc::clone(&requests);
    let invite_asked = client.register_callback(move |e: GameRichPresenceJoinRequested| {
        if let Some(lobby) = crate::launch_lobby(e.connect.split_whitespace().map(str::to_string)) {
            lock(&asked).push_back(lobby);
        }
    });
    let worker = Worker {
        sockets: client.networking_sockets(),
        client: client.clone(),
        rooms: Vec::new(),
        joins: Vec::new(),
        probes: Vec::new(),
        links: Vec::new(),
        _callbacks: [lobby_asked, invite_asked],
    };
    std::thread::Builder::new()
        .name("renge-steam".into())
        .spawn(move || worker.run(rx))
        .map_err(|e| format!("Steam didn't start: {e}"))?;
    let service = Arc::new(Service { client, commands, requests });
    *slot = Some(Arc::clone(&service));
    Ok(service)
}

/// Connects to the running Steam client; `Err` says what the user can do.
/// Steam shows the user as playing from here until renge exits.
pub fn start() -> Result<(), String> {
    service().map(drop)
}

/// The signed-in Steam user, once Steam was started.
pub fn me() -> Option<Peer> {
    let s = running()?;
    Some(Peer { steam_id: s.client.user().steam_id().raw(), name: s.client.friends().name() })
}

/// The user's friends: in renge first, then online, then by name.
pub fn friends() -> Vec<Friend> {
    let Some(s) = running() else { return Vec::new() };
    let app = s.client.utils().app_id();
    let mut out: Vec<Friend> = s
        .client
        .friends()
        .get_friends(FriendFlags::IMMEDIATE)
        .into_iter()
        .map(|f| Friend {
            steam_id: f.id().raw(),
            name: f.name(),
            online: f.state() != FriendState::Offline,
            here: f.game_played().is_some_and(|g| g.game.app_id() == app),
        })
        .collect();
    out.sort_by_cached_key(|f| (!f.here, !f.online, f.name.to_lowercase()));
    out
}

/// Sends a friend a Steam invite to a lobby.
pub fn invite(lobby: u64, friend: u64) {
    if let Some(s) = running() {
        s.client.friends().get_friend(SteamId::from_raw(friend)).invite_user_to_game(&connect_string(lobby));
    }
}

/// Whether Steam can draw its own windows over renge's.
pub fn overlay() -> bool {
    running().is_some_and(|s| s.client.utils().is_overlay_enabled())
}

/// Opens Steam's invite window (see [`overlay`]).
pub fn invite_dialog(lobby: u64) {
    if let Some(s) = running() {
        s.client.friends().activate_invite_dialog(LobbyId::from_raw(lobby));
    }
}

/// A lobby the user chose to join in Steam (an accepted invite, "Join Game").
pub fn take_join_request() -> Option<u64> {
    lock(&running()?.requests).pop_front()
}

fn command(c: Command) -> Result<(), String> {
    service()?.commands.send(c).map_err(|_| "The Steam connection has stopped. Restart Renge Engine".into())
}

pub(crate) fn host(mode: Mode, name: &str, status: Weak<Mutex<Status>>, links: Sender<Link>) -> Result<(), String> {
    command(Command::Host { mode, name: name.into(), status, links })
}

pub(crate) fn join(lobby: u64, mode: Mode, shared: Arc<Shared>, peer: Arc<Mutex<Peer>>) -> Result<(), String> {
    command(Command::Join { lobby: LobbyId::from_raw(lobby), mode, shared, peer })
}

pub(crate) fn host_test(lobby: u64, status: Weak<Mutex<Status>>, links: Sender<Link>) -> Result<(), String> {
    command(Command::HostTest { lobby: LobbyId::from_raw(lobby), status, links })
}

pub(crate) fn join_test(lobby: u64, host: u64, shared: Arc<Shared>, peer: Arc<Mutex<Peer>>) -> Result<(), String> {
    command(Command::JoinTest { lobby: LobbyId::from_raw(lobby), host: SteamId::from_raw(host), shared, peer })
}

/// Asks what a lobby is for. `done` runs on the Steam thread.
pub fn probe(lobby: u64, done: impl FnOnce(Result<Mode, String>) + Send + 'static) {
    match service() {
        Ok(s) => {
            let _ = s.commands.send(Command::Probe { lobby: LobbyId::from_raw(lobby), done: Box::new(done) });
        }
        Err(why) => done(Err(why)),
    }
}

/// A session this user hosts.
struct Room {
    mode: Mode,
    name: String,
    /// The [`crate::Listener`]'s: gone when it was dropped.
    status: Weak<Mutex<Status>>,
    links: Sender<Link>,
    creating: Option<Receiver<Result<LobbyId, SteamError>>>,
    open: Option<(LobbyId, ListenSocket)>,
    /// Connections whose lobby entry hasn't arrived yet.
    waiting: Vec<(ConnectionRequest, Instant)>,
}

/// A lobby on its way in.
struct Join {
    entered: Receiver<Result<LobbyId, ()>>,
    lobby: LobbyId,
    mode: Mode,
    shared: Arc<Shared>,
    peer: Arc<Mutex<Peer>>,
    by: Instant,
}

struct Probe {
    entered: Receiver<Result<LobbyId, ()>>,
    lobby: LobbyId,
    done: Option<Box<dyn FnOnce(Result<Mode, String>) + Send>>,
    by: Instant,
}

struct Worker {
    client: Client,
    sockets: NetworkingSockets,
    rooms: Vec<Room>,
    joins: Vec<Join>,
    probes: Vec<Probe>,
    /// Every connected link, and the lobby a guest leaves with it.
    links: Vec<(Pump<SteamWire>, Option<LobbyId>)>,
    _callbacks: [CallbackHandle; 2],
}

impl Worker {
    fn run(mut self, commands: Receiver<Command>) {
        loop {
            let idle = self.rooms.is_empty() && self.joins.is_empty() && self.probes.is_empty() && self.links.is_empty();
            let step = if idle { STEAM_IDLE_STEP_MS } else { STEAM_BUSY_STEP_MS };
            match commands.recv_timeout(Duration::from_millis(step)) {
                Ok(c) => self.start(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.client.run_callbacks();
            self.step_rooms();
            self.step_joins();
            self.step_probes();
            let client = &self.client;
            self.links.retain_mut(|(pump, lobby)| {
                let on = pump.step();
                if let (false, Some(lobby)) = (on, lobby) {
                    client.matchmaking().leave_lobby(*lobby);
                }
                on
            });
        }
    }

    fn start(&mut self, c: Command) {
        match c {
            Command::Host { mode, name, status, links } => {
                let (tx, rx) = channel();
                self.client.matchmaking().create_lobby(LobbyType::FriendsOnly, STEAM_LOBBY_MEMBERS, move |r| {
                    let _ = tx.send(r);
                });
                self.rooms.push(Room { mode, name, status, links, creating: Some(rx), open: None, waiting: Vec::new() });
            }
            Command::HostTest { lobby, status, links } => {
                let opened = match self.sockets.create_listen_socket_p2p(Mode::Test.port(), options()) {
                    Ok(socket) => {
                        let mode = Mode::Test;
                        let open = Some((lobby, socket));
                        self.rooms.push(Room { mode, name: String::new(), status: status.clone(), links, creating: None, open, waiting: Vec::new() });
                        Status::Open(lobby.raw())
                    }
                    Err(_) => Status::Failed("Steam couldn't open a connection socket".into()),
                };
                if let Some(slot) = status.upgrade() {
                    *lock(&slot) = opened;
                }
            }
            Command::JoinTest { lobby, host, shared, peer } => {
                let friends = self.client.friends();
                *lock(&peer) = Peer { steam_id: host.raw(), name: friends.get_friend(host).name() };
                // (who is testing comes from the session's host: only someone
                // in the lobby is connected to)
                if !self.client.matchmaking().lobby_members(lobby).contains(&host) {
                    shared.end("They left the session");
                    return;
                }
                match self.sockets.connect_p2p(NetworkingIdentity::new_steam_id(host), Mode::Test.port(), options()) {
                    Ok(c) => self.links.push((Pump::new(SteamWire::new(c, self.client.networking_sockets()), shared), None)),
                    Err(_) => shared.end("Steam couldn't connect to them"),
                }
            }
            Command::Join { lobby, mode, shared, peer } => {
                let (entered, by) = self.enter(lobby);
                self.joins.push(Join { entered, lobby, mode, shared, peer, by });
            }
            Command::Probe { lobby, done } => {
                let (entered, by) = self.enter(lobby);
                self.probes.push(Probe { entered, lobby, done: Some(done), by });
            }
        }
    }

    fn enter(&self, lobby: LobbyId) -> (Receiver<Result<LobbyId, ()>>, Instant) {
        let (tx, rx) = channel();
        self.client.matchmaking().join_lobby(lobby, move |r| {
            let _ = tx.send(r);
        });
        (rx, Instant::now() + Duration::from_millis(STEAM_CONNECT_TIMEOUT_MS as u64))
    }

    /// The mode of a lobby this user is in, if this version can join it.
    fn mode_of(&self, lobby: LobbyId) -> Result<Mode, String> {
        let data = |key| self.client.matchmaking().lobby_data(lobby, key);
        let Some(mode) = data(LOBBY_MODE).and_then(|m| Mode::from_key(&m)) else {
            return Err("That Steam lobby isn't a Renge Engine session".into());
        };
        match data(LOBBY_VERSION) {
            Some(v) if v == VERSION => Ok(mode),
            v => Err(format!(
                "The host runs Renge Engine {}, this is {VERSION}. Both need the same version",
                v.as_deref().unwrap_or("(unknown)")
            )),
        }
    }

    fn step_rooms(&mut self) {
        let Self { client, sockets, rooms, links, .. } = self;
        let matchmaking = client.matchmaking();
        rooms.retain_mut(|room| {
            let status = room.status.upgrade();
            let set = |s: Status| {
                if let Some(slot) = &status {
                    *lock(slot) = s;
                }
            };
            if let Some(creating) = &room.creating {
                // (a dropped listener waits for its lobby, to close it)
                match creating.try_recv() {
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) | Ok(Err(_)) => {
                        set(Status::Failed("Steam couldn't create a lobby. Check that Steam is online".into()));
                        return false;
                    }
                    Ok(Ok(lobby)) => {
                        room.creating = None;
                        if status.is_none() {
                            matchmaking.leave_lobby(lobby);
                            return false;
                        }
                        let Ok(socket) = sockets.create_listen_socket_p2p(room.mode.port(), options()) else {
                            matchmaking.leave_lobby(lobby);
                            set(Status::Failed("Steam couldn't open a connection socket".into()));
                            return false;
                        };
                        matchmaking.set_lobby_data(lobby, LOBBY_VERSION, VERSION);
                        matchmaking.set_lobby_data(lobby, LOBBY_NAME, &room.name.replace('\0', ""));
                        // (the mode last: a lobby without one isn't ready)
                        matchmaking.set_lobby_data(lobby, LOBBY_MODE, room.mode.key());
                        // "Join Game" in a friend's list.
                        client.friends().set_rich_presence("connect", Some(&connect_string(lobby.raw())));
                        room.open = Some((lobby, socket));
                        set(Status::Open(lobby.raw()));
                    }
                }
            }
            let Some((lobby, socket)) = &room.open else { return false };
            if status.is_none() {
                // (a team test's lobby is the editing session's)
                if room.mode != Mode::Test {
                    client.friends().set_rich_presence("connect", None);
                    matchmaking.leave_lobby(*lobby);
                }
                return false;
            }
            while let Some(event) = socket.try_receive_event() {
                match event {
                    ListenSocketEvent::Connecting(request) => {
                        room.waiting.push((request, Instant::now() + Duration::from_millis(STEAM_ADMIT_WAIT_MS)));
                    }
                    ListenSocketEvent::Connected(event) => {
                        let id = event.remote().steam_id();
                        let peer = id.map(|id| Peer { steam_id: id.raw(), name: client.friends().get_friend(id).name() });
                        let (link, shared) = Link::new(peer.unwrap_or_default());
                        let wire = SteamWire::new(event.take_connection(), client.networking_sockets());
                        links.push((Pump::new(wire, shared), None));
                        let _ = room.links.send(link);
                    }
                    // (each link watches its own connection)
                    ListenSocketEvent::Disconnected(_) => {}
                }
            }
            if !room.waiting.is_empty() {
                // Only who is in the lobby may connect: Steam lets friends and
                // invited players into it, and nobody else.
                let members = matchmaking.lobby_members(*lobby);
                for (request, by) in std::mem::take(&mut room.waiting) {
                    if request.remote().steam_id().is_some_and(|id| members.contains(&id)) {
                        let _ = request.accept();
                    } else if Instant::now() < by {
                        room.waiting.push((request, by));
                    } else {
                        request.reject(goodbye(), None);
                    }
                }
            }
            true
        });
    }

    fn step_joins(&mut self) {
        for join in std::mem::take(&mut self.joins) {
            match join.entered.try_recv() {
                Ok(Ok(lobby)) => match self.connect(lobby, &join) {
                    Ok(pump) => self.links.push((pump, Some(lobby))),
                    Err(why) => {
                        self.client.matchmaking().leave_lobby(lobby);
                        join.shared.end(why);
                    }
                },
                Ok(Err(())) => join.shared.end(NOT_JOINED),
                Err(TryRecvError::Empty) if Instant::now() < join.by => self.joins.push(join),
                Err(_) => {
                    self.client.matchmaking().leave_lobby(join.lobby);
                    join.shared.end("Steam didn't answer");
                }
            }
        }
    }

    fn connect(&self, lobby: LobbyId, join: &Join) -> Result<Pump<SteamWire>, String> {
        if join.shared.dropped() {
            return Err("cancelled".into());
        }
        let mode = self.mode_of(lobby)?;
        if mode != join.mode {
            return Err(match mode {
                Mode::Play => "That session is for playing, not editing".into(),
                Mode::Edit | Mode::Test => "That session is for editing, not playing".into(),
            });
        }
        let host = self.client.matchmaking().lobby_owner(lobby);
        if host == self.client.user().steam_id() {
            return Err("That is your own session".into());
        }
        *lock(&join.peer) = Peer { steam_id: host.raw(), name: self.client.friends().get_friend(host).name() };
        let connection = self
            .sockets
            .connect_p2p(NetworkingIdentity::new_steam_id(host), mode.port(), options())
            .map_err(|_| "Steam couldn't connect to the host".to_string())?;
        Ok(Pump::new(SteamWire::new(connection, self.client.networking_sockets()), Arc::clone(&join.shared)))
    }

    fn step_probes(&mut self) {
        for mut probe in std::mem::take(&mut self.probes) {
            let answer = match probe.entered.try_recv() {
                Ok(Ok(lobby)) => {
                    let mode = self.mode_of(lobby);
                    // Out again before anyone joins it for real.
                    self.client.matchmaking().leave_lobby(lobby);
                    mode
                }
                Ok(Err(())) => Err(NOT_JOINED.into()),
                Err(TryRecvError::Empty) if Instant::now() < probe.by => {
                    self.probes.push(probe);
                    continue;
                }
                Err(_) => {
                    self.client.matchmaking().leave_lobby(probe.lobby);
                    Err("Steam didn't answer".into())
                }
            };
            if let Some(done) = probe.done.take() {
                done(answer);
            }
        }
    }
}

const NOT_JOINED: &str = "Steam couldn't join that session. It may have ended, or be full, or you may need an invite";

fn goodbye() -> NetConnectionEnd {
    NetConnectionEnd::App(AppNetConnectionEnd::generic_normal())
}

fn options() -> Vec<NetworkingConfigEntry> {
    [
        (NetworkingConfigValue::SendBufferSize, STEAM_SEND_BUFFER_BYTES),
        (NetworkingConfigValue::SendRateMin, STEAM_SEND_RATE_MIN),
        (NetworkingConfigValue::SendRateMax, STEAM_SEND_RATE_MAX),
        (NetworkingConfigValue::TimeoutInitial, STEAM_CONNECT_TIMEOUT_MS),
        (NetworkingConfigValue::TimeoutConnected, STEAM_IDLE_TIMEOUT_MS),
    ]
    .into_iter()
    .map(|(key, value)| NetworkingConfigEntry::new_int32(key, value))
    .collect()
}

/// One Steam peer-to-peer connection.
struct SteamWire {
    /// None once closed.
    connection: Option<NetConnection>,
    sockets: NetworkingSockets,
    inbox: VecDeque<Vec<u8>>,
    rtt: Duration,
    rtt_at: Option<Instant>,
}

impl SteamWire {
    fn new(connection: NetConnection, sockets: NetworkingSockets) -> Self {
        Self { connection: Some(connection), sockets, inbox: VecDeque::new(), rtt: Duration::ZERO, rtt_at: None }
    }
}

const LEFT: &str = "the other side left";
const LOST: &str = "the connection was lost";

impl Wire for SteamWire {
    fn poll(&mut self) -> Result<bool, String> {
        let info = self.connection.as_ref().ok_or(LOST)?.info().map_err(|_| LOST)?;
        match info.state() {
            Ok(NetworkingConnectionState::Connected) => Ok(true),
            Ok(NetworkingConnectionState::Connecting | NetworkingConnectionState::FindingRoute) => Ok(false),
            Ok(NetworkingConnectionState::ClosedByPeer) => Err(LEFT.into()),
            _ => Err(LOST.into()),
        }
    }

    fn send(&mut self, bytes: &[u8], reliable: bool) -> Result<Sent, String> {
        // (the queues batch already: nothing gains from waiting for more)
        let flags = if reliable { SendFlags::RELIABLE_NO_NAGLE } else { SendFlags::UNRELIABLE_NO_NAGLE };
        match self.connection.as_ref().ok_or(LOST)?.send_message(bytes, flags) {
            Ok(_) | Err(SteamError::Ignored) => Ok(Sent::Yes),
            Err(SteamError::LimitExceeded) => Ok(Sent::Full),
            Err(_) => Err(LOST.into()),
        }
    }

    fn recv(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.inbox.is_empty() {
            let batch = self.connection.as_mut().ok_or(LOST)?.receive_messages(RECEIVE_BATCH).map_err(|_| LOST)?;
            self.inbox.extend(batch.iter().map(|m| m.data().to_vec()));
        }
        Ok(self.inbox.pop_front())
    }

    fn rtt(&mut self) -> Duration {
        if self.rtt_at.is_none_or(|at| at.elapsed() >= RTT_EVERY) {
            self.rtt_at = Some(Instant::now());
            if let Some(Ok((info, _))) = self.connection.as_ref().map(|c| self.sockets.get_realtime_connection_status(c, 0)) {
                self.rtt = Duration::from_millis(info.ping().max(0) as u64);
            }
        }
        self.rtt
    }

    fn close(&mut self) {
        if let Some(connection) = self.connection.take() {
            // No reason text: steamworks 0.13.1 frees it before Steam reads it.
            connection.close(goodbye(), None, true);
        }
    }
}
