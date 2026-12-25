//! A message link between two renge peers, over any [`Wire`].
//!
//! The game and the editor only touch queues, so a frame never waits on the
//! network. The Steam service thread (`steam.rs`) moves the queues over the
//! wire with a [`Pump`] per link.
//!
//! Framing: every wire message starts with a kind byte. Reliable messages are
//! cut into pieces (Steam takes at most 512 KiB a message) that arrive in
//! order; the last one is marked. Unreliable messages are one piece.
use renge_core::mech::{
    STEAM_CHUNK_BYTES, STEAM_CLOSE_FLUSH_MS, STEAM_QUEUE_BYTES, STEAM_QUEUE_MESSAGES, STEAM_RELIABLE_MAX_BYTES,
    STEAM_UNRELIABLE_MAX_BYTES, STEAM_UNRELIABLE_QUEUE,
};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const KIND_UNRELIABLE: u8 = 0;
const KIND_PART: u8 = 1;
const KIND_LAST: u8 = 2;

/// What a [`Wire`] did with a message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Yes,
    /// No room now: the same message goes again later.
    Full,
}

/// The transport below a link.
pub(crate) trait Wire {
    /// `Ok(true)` once messages can flow, `Err` when the connection is over.
    fn poll(&mut self) -> Result<bool, String>;
    fn send(&mut self, bytes: &[u8], reliable: bool) -> Result<Sent, String>;
    /// The next received message, if one is waiting.
    fn recv(&mut self) -> Result<Option<Vec<u8>>, String>;
    fn rtt(&mut self) -> Duration;
    /// Ends the connection, letting sent data arrive.
    fn close(&mut self);
}

#[derive(Default)]
struct State {
    reliable: VecDeque<Vec<u8>>,
    /// Queued reliable bytes, the message being cut into pieces included.
    reliable_bytes: usize,
    unreliable: VecDeque<Vec<u8>>,
    inbox: VecDeque<(Vec<u8>, bool)>,
    inbox_bytes: usize,
    connected: bool,
    rtt: Duration,
    /// Why the link ended.
    ended: Option<String>,
    /// The user's end is gone: flush, then close.
    dropped: bool,
    /// The pump has let go of the wire.
    finished: bool,
}

pub(crate) struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), changed: Condvar::new() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends the link; the first reason stays.
    pub(crate) fn end(&self, why: impl Into<String>) {
        let mut s = self.lock();
        s.ended.get_or_insert_with(|| why.into());
        s.finished = true;
        self.changed.notify_all();
    }

    pub(crate) fn dropped(&self) -> bool {
        self.lock().dropped
    }
}

/// One peer connection. Dropping it says goodbye to the peer.
pub struct Link {
    shared: Arc<Shared>,
    /// The peer's name and Steam ID, when known.
    peer: Arc<Mutex<Peer>>,
}

/// Who is on the other end of a [`Link`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub steam_id: u64,
    pub name: String,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link").field("peer", &self.peer()).finish_non_exhaustive()
    }
}

impl Link {
    /// A link and the state its pump drives.
    pub(crate) fn new(peer: Peer) -> (Self, Arc<Shared>) {
        let shared = Shared::new();
        (Self { shared: Arc::clone(&shared), peer: Arc::new(Mutex::new(peer)) }, shared)
    }

    pub(crate) fn peer_slot(&self) -> Arc<Mutex<Peer>> {
        Arc::clone(&self.peer)
    }

    pub fn peer(&self) -> Peer {
        self.peer.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Queues one message. Never blocks. An unreliable message is dropped
    /// when the network can't keep up, and one too big for a datagram goes
    /// reliably. A full reliable queue is an error: the peer has stopped
    /// reading, and a hole in the ordered stream can't be repaired.
    pub fn send(&self, bytes: Vec<u8>, unreliable: bool) -> Result<(), String> {
        if bytes.len() > STEAM_RELIABLE_MAX_BYTES {
            return Err(format!("message size {} exceeds maximum {STEAM_RELIABLE_MAX_BYTES} bytes", bytes.len()));
        }
        let mut s = self.shared.lock();
        if let Some(why) = &s.ended {
            return Err(why.clone());
        }
        if unreliable && bytes.len() <= STEAM_UNRELIABLE_MAX_BYTES {
            if s.unreliable.len() < STEAM_UNRELIABLE_QUEUE {
                s.unreliable.push_back(bytes);
            }
            return Ok(());
        }
        if s.reliable.len() >= STEAM_QUEUE_MESSAGES {
            return Err("outbound reliable queue full".into());
        }
        if s.reliable_bytes + bytes.len() > STEAM_QUEUE_BYTES {
            return Err("outbound reliable queue byte budget full".into());
        }
        s.reliable_bytes += bytes.len();
        s.reliable.push_back(bytes);
        Ok(())
    }

    /// The next message: `Ok(None)` when none is waiting, `Err` once the link
    /// has ended and everything received was read.
    pub fn recv(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.take()?.map(|(bytes, _)| bytes))
    }

    /// [`Self::recv`], with whether it was sent unreliably.
    pub(crate) fn take(&self) -> Result<Option<(Vec<u8>, bool)>, String> {
        let mut s = self.shared.lock();
        if let Some((bytes, unreliable)) = s.inbox.pop_front() {
            s.inbox_bytes -= bytes.len();
            return Ok(Some((bytes, unreliable)));
        }
        match &s.ended {
            Some(why) => Err(why.clone()),
            None => Ok(None),
        }
    }

    /// Whether [`Self::recv`] has something to say.
    pub fn has_message(&self) -> bool {
        let s = self.shared.lock();
        !s.inbox.is_empty() || s.ended.is_some()
    }

    /// Whether the peer has accepted the connection.
    pub fn connected(&self) -> bool {
        self.shared.lock().connected
    }

    /// Waits for the peer to accept, `Err` when it doesn't.
    pub fn wait_connected(&self, timeout: Duration) -> Result<(), String> {
        let s = self.shared.lock();
        let (s, _) = self
            .shared
            .changed
            .wait_timeout_while(s, timeout, |s| !s.connected && s.ended.is_none())
            .unwrap_or_else(|e| e.into_inner());
        match &s.ended {
            Some(why) => Err(why.clone()),
            None if s.connected => Ok(()),
            None => Err("the host didn't answer".into()),
        }
    }

    pub fn rtt(&self) -> Duration {
        self.shared.lock().rtt
    }

    /// Free reliable queue slots and bytes.
    pub fn reliable_headroom(&self) -> (usize, usize) {
        let s = self.shared.lock();
        (STEAM_QUEUE_MESSAGES - s.reliable.len(), STEAM_QUEUE_BYTES - s.reliable_bytes)
    }
}

impl Drop for Link {
    /// Gives queued messages a moment to leave: the process may exit next.
    fn drop(&mut self) {
        let mut s = self.shared.lock();
        s.dropped = true;
        if s.connected && !s.finished {
            let flush = Duration::from_millis(STEAM_CLOSE_FLUSH_MS);
            drop(self.shared.changed.wait_timeout_while(s, flush, |s| !s.finished));
        }
    }
}

/// Moves one link's queues over its wire.
pub(crate) struct Pump<W: Wire> {
    wire: W,
    shared: Arc<Shared>,
    /// The reliable message on its way and how much of it has gone.
    sending: Option<(Vec<u8>, usize)>,
    /// Pieces of the reliable message coming in.
    partial: Vec<u8>,
    piece: Vec<u8>,
    close_by: Option<Instant>,
}

impl<W: Wire> Pump<W> {
    pub(crate) fn new(wire: W, shared: Arc<Shared>) -> Self {
        Self { wire, shared, sending: None, partial: Vec::new(), piece: Vec::new(), close_by: None }
    }

    /// Sends and receives what it can; false once the link is over.
    pub(crate) fn step(&mut self) -> bool {
        match self.try_step() {
            Ok(true) => true,
            Ok(false) => {
                self.wire.close();
                self.shared.end("the link was closed");
                false
            }
            Err(why) => {
                self.wire.close();
                self.shared.end(why);
                false
            }
        }
    }

    fn try_step(&mut self) -> Result<bool, String> {
        let dropped = self.shared.dropped();
        let ready = match self.wire.poll() {
            Ok(ready) => ready,
            // (what arrived before the end can still be read)
            Err(why) => {
                let _ = self.receive();
                return Err(why);
            }
        };
        if !ready {
            return Ok(!dropped);
        }
        let rtt = self.wire.rtt();
        {
            let mut s = self.shared.lock();
            s.rtt = rtt;
            if !s.connected {
                s.connected = true;
                self.shared.changed.notify_all();
            }
        }
        if !dropped {
            self.receive()?;
        }
        let idle = self.send_reliable()?;
        self.send_unreliable()?;
        if !dropped {
            return Ok(true);
        }
        let by = *self.close_by.get_or_insert_with(|| Instant::now() + Duration::from_millis(STEAM_CLOSE_FLUSH_MS));
        Ok(!idle && Instant::now() < by)
    }

    /// True when nothing reliable is left to send.
    fn send_reliable(&mut self) -> Result<bool, String> {
        loop {
            if self.sending.is_none() {
                let Some(next) = self.shared.lock().reliable.pop_front() else { return Ok(true) };
                self.sending = Some((next, 0));
            }
            let (bytes, at) = self.sending.as_mut().expect("set above");
            let end = (*at + STEAM_CHUNK_BYTES).min(bytes.len());
            let last = end == bytes.len();
            self.piece.clear();
            self.piece.push(if last { KIND_LAST } else { KIND_PART });
            self.piece.extend_from_slice(&bytes[*at..end]);
            if self.wire.send(&self.piece, true)? == Sent::Full {
                return Ok(false);
            }
            self.shared.lock().reliable_bytes -= end - *at;
            *at = end;
            if last {
                self.sending = None;
            }
        }
    }

    fn send_unreliable(&mut self) -> Result<(), String> {
        loop {
            let Some(bytes) = self.shared.lock().unreliable.pop_front() else { return Ok(()) };
            self.piece.clear();
            self.piece.push(KIND_UNRELIABLE);
            self.piece.extend_from_slice(&bytes);
            // (no room: this one is lost, as on a congested network)
            self.wire.send(&self.piece, false)?;
        }
    }

    /// Takes messages in until the reader falls behind; the rest waits in the
    /// wire, which holds the sender back.
    fn receive(&mut self) -> Result<(), String> {
        loop {
            {
                let s = self.shared.lock();
                if s.inbox_bytes >= STEAM_QUEUE_BYTES || s.inbox.len() >= STEAM_QUEUE_MESSAGES {
                    return Ok(());
                }
            }
            let Some(message) = self.wire.recv()? else { return Ok(()) };
            let Some((&kind, body)) = message.split_first() else { return Err("the peer sent an empty message".into()) };
            match kind {
                KIND_UNRELIABLE => {
                    let mut s = self.shared.lock();
                    if s.inbox.iter().filter(|(_, unreliable)| *unreliable).count() < STEAM_UNRELIABLE_QUEUE {
                        s.inbox_bytes += body.len();
                        s.inbox.push_back((body.to_vec(), true));
                    }
                }
                KIND_PART | KIND_LAST => {
                    if self.partial.len() + body.len() > STEAM_RELIABLE_MAX_BYTES {
                        return Err("the peer sent a message that is too large".into());
                    }
                    self.partial.extend_from_slice(body);
                    if kind == KIND_LAST {
                        let whole = std::mem::take(&mut self.partial);
                        let mut s = self.shared.lock();
                        s.inbox_bytes += whole.len();
                        s.inbox.push_back((whole, false));
                    }
                }
                _ => return Err("the peer speaks another Renge Engine version".into()),
            }
        }
    }
}
