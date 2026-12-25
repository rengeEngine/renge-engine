//! Links between two ends of this process: the same queues, framing and
//! pumps as over Steam, on in-memory wires. For tests, which can't sign in to
//! two Steam accounts.
use crate::link::{Link, Peer, Pump, Sent, Wire};
use crate::Listener;
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::time::Duration;

/// Messages one direction holds before the sender must wait.
const DEPTH: usize = 8;

struct MemoryWire {
    tx: Option<SyncSender<Vec<u8>>>,
    rx: Receiver<Vec<u8>>,
}

impl Wire for MemoryWire {
    fn poll(&mut self) -> Result<bool, String> {
        Ok(true)
    }

    fn send(&mut self, bytes: &[u8], _reliable: bool) -> Result<Sent, String> {
        match self.tx.as_ref().map(|tx| tx.try_send(bytes.to_vec())) {
            Some(Ok(())) => Ok(Sent::Yes),
            Some(Err(TrySendError::Full(_))) => Ok(Sent::Full),
            // (its goodbye is behind what it sent: `recv` reports it)
            Some(Err(TrySendError::Disconnected(_))) | None => Ok(Sent::Yes),
        }
    }

    fn recv(&mut self) -> Result<Option<Vec<u8>>, String> {
        match self.rx.try_recv() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err("the peer left".into()),
        }
    }

    fn rtt(&mut self) -> Duration {
        Duration::ZERO
    }

    fn close(&mut self) {
        self.tx = None;
    }
}

fn run(wire: MemoryWire, peer: Peer) -> Link {
    let (link, shared) = Link::new(peer);
    std::thread::spawn(move || {
        let mut pump = Pump::new(wire, shared);
        while pump.step() {
            std::thread::sleep(Duration::from_micros(200));
        }
    });
    link
}

/// Two ends of one link.
pub fn pair() -> (Link, Link) {
    let (a_tx, a_rx) = sync_channel(DEPTH);
    let (b_tx, b_rx) = sync_channel(DEPTH);
    let peer = |name: &str, steam_id| Peer { steam_id, name: name.into() };
    (
        run(MemoryWire { tx: Some(a_tx), rx: b_rx }, peer("Guest", 2)),
        run(MemoryWire { tx: Some(b_tx), rx: a_rx }, peer("Host", 1)),
    )
}

/// Joins the [`Listener`] made with it, as a guest joins a lobby.
#[derive(Clone)]
pub struct Door(Sender<Link>);

impl Door {
    pub fn join(&self) -> Link {
        self.join_as(Peer { steam_id: 2, name: "Guest".into() })
    }

    pub fn join_as(&self, guest: Peer) -> Link {
        let (host, link) = pair();
        *host.peer_slot().lock().unwrap_or_else(|e| e.into_inner()) = guest;
        let _ = self.0.send(host);
        link
    }
}

/// A listener without a lobby, and the door into it.
pub fn listener() -> (Listener, Door) {
    let (tx, rx) = channel();
    (Listener::local(rx), Door(tx))
}
