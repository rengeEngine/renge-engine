//! Multiplayer over Steam: what renge uses in place of Classic's servers.
//!
//! A session is a friends-only Steam lobby and a Steam peer-to-peer socket.
//! The host opens both ([`Listener::host`]); a player who is in the lobby may
//! connect ([`join`]), through Steam's relays, so no address or port is
//! exchanged. Steam authenticates and encrypts the connection. Nothing here
//! starts Steam until a session, a friend list or an invite asks for it.
//!
//! - `link.rs`: queues, framing and flow control, over any transport.
//! - `steam.rs`: the Steam client, lobbies, invites and sockets.
//! - `local.rs`: the same links inside one process, for tests.
//! - `relay.rs`: links to another process here, and bridges from them to Steam.
mod link;
pub mod local;
pub mod relay;
#[cfg(steam)]
mod steam;
#[cfg(not(steam))]
#[path = "no_steam.rs"]
mod steam;

pub use link::{Link, Peer};
pub use steam::{set_app_id, friends, invite, invite_dialog, me, overlay, probe, start, take_join_request};

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

/// What a session is for. A lobby says which, so an invite opens the right
/// thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Playing a place together.
    Play,
    /// Editing a place together.
    Edit,
    /// Playing the place an editing session shares, inside its lobby.
    Test,
}

impl Mode {
    #[cfg_attr(not(steam), allow(dead_code))]
    fn key(self) -> &'static str {
        match self {
            Mode::Play => "play",
            Mode::Edit => "edit",
            Mode::Test => "test",
        }
    }

    #[cfg_attr(not(steam), allow(dead_code))]
    fn from_key(key: &str) -> Option<Self> {
        [Mode::Play, Mode::Edit].into_iter().find(|m| m.key() == key)
    }

    /// The Steam socket port: a play session and an editing session of one
    /// user don't answer for each other.
    #[cfg_attr(not(steam), allow(dead_code))]
    fn port(self) -> i32 {
        match self {
            Mode::Play => 1,
            Mode::Edit => 2,
            Mode::Test => 3,
        }
    }
}

/// Where opening a session stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Opening,
    /// Open, as this lobby.
    Open(u64),
    Failed(String),
}

/// A Steam friend, for an invite list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub steam_id: u64,
    pub name: String,
    pub online: bool,
    /// Running renge now.
    pub here: bool,
}

/// An open session's front door. Dropping it closes the lobby and stops new
/// players; links already accepted stay.
pub struct Listener {
    links: Mutex<Receiver<Link>>,
    status: Arc<Mutex<Status>>,
}

impl Listener {
    /// Opens a session called `name`. Returns at once; see [`Self::status`].
    pub fn host(mode: Mode, name: &str) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status::Opening));
        if let Err(why) = steam::host(mode, name, Arc::downgrade(&status), tx) {
            *status.lock().unwrap_or_else(|e| e.into_inner()) = Status::Failed(why);
        }
        Self { links: Mutex::new(rx), status }
    }

    /// Lets the others in `lobby`, an editing session's, into a team test.
    pub fn test(lobby: u64) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status::Opening));
        if let Err(why) = steam::host_test(lobby, Arc::downgrade(&status), tx) {
            *status.lock().unwrap_or_else(|e| e.into_inner()) = Status::Failed(why);
        }
        Self { links: Mutex::new(rx), status }
    }

    fn local(links: Receiver<Link>) -> Self {
        Self { links: Mutex::new(links), status: Arc::new(Mutex::new(Status::Open(0))) }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The next player who connected. Never blocks.
    pub fn accept(&self) -> Option<Link> {
        self.links.lock().unwrap_or_else(|e| e.into_inner()).try_recv().ok()
    }
}

/// Joins a lobby and connects to its host. Returns at once: the link connects
/// or ends later.
pub fn join(lobby: u64, mode: Mode) -> Link {
    let (link, shared) = Link::new(Peer::default());
    if let Err(why) = steam::join(lobby, mode, Arc::clone(&shared), link.peer_slot()) {
        shared.end(why);
    }
    link
}

/// Joins the team test `host` runs in `lobby`, where this user already is.
pub fn join_test(lobby: u64, host: u64) -> Link {
    let (link, shared) = Link::new(Peer::default());
    if let Err(why) = steam::join_test(lobby, host, Arc::clone(&shared), link.peer_slot()) {
        shared.end(why);
    }
    link
}

/// The lobby in what a player pasted: its number, or a
/// `steam://joinlobby/APP/LOBBY/HOST` link.
pub fn parse_lobby(text: &str) -> Option<u64> {
    let text = text.trim();
    let id = match text.strip_prefix("steam://joinlobby/") {
        Some(rest) => rest.split('/').nth(1)?,
        None => text,
    };
    // A lobby's Steam ID: account type 8 (chat) in bits 52 to 55. Someone's
    // profile ID (type 1) isn't one.
    id.parse::<u64>().ok().filter(|id| (id >> 52) & 0xF == 8)
}

/// The lobby Steam started renge to join (`+connect_lobby LOBBY`).
pub fn launch_lobby(args: impl IntoIterator<Item = String>) -> Option<u64> {
    let mut args = args.into_iter();
    args.find(|a| a == "+connect_lobby")?;
    args.next().and_then(|id| parse_lobby(&id))
}

#[cfg_attr(not(steam), allow(dead_code))]
fn connect_string(lobby: u64) -> String {
    format!("+connect_lobby {lobby}")
}

#[cfg(test)]
mod tests;
