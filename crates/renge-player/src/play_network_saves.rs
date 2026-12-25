//! Players bring their saved data to the host and get it back (renge-engine's
//! data_share.rs). A guest's first message is `ToHost::Hello`, and it becomes
//! a player once the host has it. One who leaves says so and stays connected
//! until the host has sent what the game saves when a player goes.
use super::*;
use renge_engine::runtime::domains::data::share::{self, Keeper, Shared};

/// Someone who connected and isn't a player yet.
pub(super) struct Arriving {
    link: Link,
    since: Instant,
}

/// The host's part.
#[derive(Default)]
pub(super) struct Saves {
    /// The exported game this is: saved data is shared between players of
    /// the same one.
    pub game: Option<String>,
    arriving: Vec<Arriving>,
    shared: Option<Shared>,
    /// The game is over: only what it saved is still on its way.
    pub ended: bool,
}

/// A player out of the game, who still gets what it saves of theirs.
pub(super) struct Going {
    since: Instant,
    /// The last thing saved.
    saved: Instant,
    goodbye: Option<Instant>,
}

impl Going {
    pub fn now() -> Self {
        let now = Instant::now();
        Self { since: now, saved: now, goodbye: None }
    }
}

/// What a guest said first.
type Hello = Option<(Option<String>, String)>;

impl Saves {
    pub fn of_game() -> Self {
        Self { game: renge_core::paths::game().map(str::to_string), ..Self::default() }
    }

    pub fn arrive(&mut self, link: Link) {
        self.arriving.push(Arriving { link, since: Instant::now() });
    }

    /// The next one whose hello came, or who takes too long to say it.
    pub fn admit(&mut self) -> Option<(Link, Hello)> {
        let mut i = 0;
        while let Some(a) = self.arriving.get(i) {
            let hello = match a.link.recv() {
                Ok(Some(data)) => match read_hello(&data) {
                    Ok(hello) => Some(hello),
                    Err(_) => {
                        self.arriving.remove(i);
                        continue;
                    }
                },
                Ok(None) if a.since.elapsed() < Duration::from_millis(mech::SAVES_JOIN_WAIT_MS) => {
                    i += 1;
                    continue;
                }
                Ok(None) => None,
                Err(_) => {
                    self.arriving.remove(i);
                    continue;
                }
            };
            return Some((self.arriving.remove(i).link, hello));
        }
        None
    }

    /// Puts what `user` brought in the game's DataStores. Returns the user
    /// when their data is shared from here on.
    pub fn welcome(&mut self, game: &mut Game, link: &Link, user: i64, hello: Hello) -> Option<i64> {
        let (theirs, brought) = hello?;
        if theirs.is_none() || theirs != self.game {
            return None;
        }
        game.server_front();
        let r = game.with_side(Side::Server, |rt, _, _| share::welcome(&rt.lua, user, &brought));
        game.shown_front();
        match r? {
            Ok((shared, newer)) => {
                self.shared = Some(shared);
                if let Some(newer) = newer {
                    let _ = send_saves(link, newer);
                }
                Some(user)
            }
            Err(e) => {
                game.warn(format!("A player's saved data was not taken: {e}"));
                None
            }
        }
    }

    /// Sends the players what the game saved of theirs. The ones who left get
    /// a goodbye once there is no more, and go when they have it.
    pub fn deliver(&mut self, peers: &mut Vec<Peer>) {
        let quiet = Duration::from_millis(mech::SAVES_LEAVE_QUIET_MS);
        let wait = Duration::from_millis(mech::SAVES_LEAVE_WAIT_MS);
        let mut shared = self.shared.as_ref().map(share::lock);
        peers.retain_mut(|peer| {
            let PeerLink::Steam(link) = &peer.link else { return true };
            let saved = peer.user.and_then(|user| shared.as_mut()?.take(user));
            if self.ended && peer.going.is_none() {
                peer.going = Some(Going::now());
            }
            let Some(going) = &mut peer.going else {
                // (a link that failed is noticed when it is next read)
                saved.map(|saved| send_saves(link, saved));
                return true;
            };
            if let Some(at) = going.goodbye {
                // Their end closes when they have read it.
                let open = loop {
                    match link.recv() {
                        Ok(Some(_)) => {}
                        Ok(None) => break true,
                        Err(_) => break false,
                    }
                };
                return open && at.elapsed() < wait;
            }
            if let Some(saved) = saved {
                going.saved = Instant::now();
                if send_saves(link, saved).is_err() {
                    return false;
                }
            }
            if self.ended || peer.user.is_none() || going.saved.elapsed() >= quiet || going.since.elapsed() >= wait {
                let mut update = Update::empty();
                update.goodbye = true;
                going.goodbye = Some(Instant::now());
                return send_update(link, update).is_ok();
            }
            true
        });
        if let Some(shared) = shared.as_mut() {
            shared.users = peers.iter().filter_map(|p| p.user).collect();
        }
    }
}

fn read_hello(data: &[u8]) -> Result<(Option<String>, String), String> {
    // (room for the message around the data)
    let limit = 2 * mech::SAVES_MAX_BYTES;
    if data.len() > limit {
        return Err("too much saved data".into());
    }
    match decode_within::<ToHost>(data, limit)? {
        ToHost::Hello { game, saves } => Ok((game, saves)),
        _ => Err("no hello".into()),
    }
}

fn send_saves(link: &Link, saves: String) -> Result<(), String> {
    let mut update = Update::empty();
    update.saves = Some(saves);
    send_update(link, update)
}

/// The UserId of whoever plays this exported game.
pub(crate) fn own_user() -> Option<i64> {
    share::player(renge_steam::me().and_then(|me| identity(&me, &[])).map(|(_, id)| id))
}

/// The guest's part.
#[derive(Default)]
pub(super) struct GuestSaves {
    pub keeper: Option<Keeper>,
    pub game: Option<String>,
    said_hello: bool,
    leaving: Option<Instant>,
    pub goodbye: bool,
}

impl GuestSaves {
    /// For the exported game this process is, if it is one.
    pub fn of_game() -> Self {
        let keeper = own_user().and_then(Keeper::of_game);
        Self { keeper, game: renge_core::paths::game().map(str::to_string), ..Self::default() }
    }

    pub fn tick(&mut self, link: &GuestLink) -> Result<(), String> {
        if let Some(keeper) = &mut self.keeper {
            keeper.tick();
        }
        if !self.said_hello && !link.is_local() {
            self.said_hello = true;
            let saves = self.keeper.as_ref().map_or_else(|| "[]".into(), Keeper::bring);
            link.send(ToHost::Hello { game: self.game.clone(), saves }, false)?;
        }
        Ok(())
    }

    pub fn leave(&mut self, link: &GuestLink) {
        if self.leaving.is_none() {
            self.leaving = Some(Instant::now());
            let sent = link.send(ToHost::Leave, false).is_ok();
            // (nothing to wait for)
            self.goodbye |= !sent || self.keeper.is_none();
        }
    }

    pub fn leaving(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn left(&self) -> bool {
        self.leaving.is_some_and(|since| {
            self.goodbye || since.elapsed() >= Duration::from_millis(mech::SAVES_LEAVE_GIVE_UP_MS)
        })
    }
}
