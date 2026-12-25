//! Links to another process on this computer, and bridges from them to Steam.
//!
//! Steam lets an account be in one lobby at a time and hands its connections
//! to one process, so a team test can't open its own beside the editing
//! session. The editor holds the Steam end; the player window it starts talks
//! to it over the loopback address, and a [`Bridge`] carries messages across.
use crate::link::{Link, Peer, Pump, Sent, Shared, Wire};
use crate::Listener;
use renge_core::mech::{
    LOCAL_LINK_BUFFER_BYTES, LOCAL_LINK_HELLO_MS, LOCAL_LINK_STEP_MS, STEAM_CHUNK_BYTES, STEAM_RELIABLE_MAX_BYTES,
};
use std::hash::{BuildHasher, Hasher};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// The secret both processes know, and who plays in the one being started
/// (`STEAM_ID NAME`): in the environment, which other users can't read.
pub const TOKEN_VAR: &str = "RENGE_LINK_TOKEN";
pub const PLAYER_VAR: &str = "RENGE_LINK_PLAYER";

/// In place of a frame's length: the Steam connection's round trip follows.
const RTT_FRAME: u32 = u32::MAX;
const LEFT: &str = "the other side left";

/// Where [`listen`] can be reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub port: u16,
    pub token: String,
}

/// The player this process was started for.
pub fn me() -> Option<Peer> {
    let v = std::env::var(PLAYER_VAR).ok()?;
    let (id, name) = v.split_once(' ')?;
    Some(Peer { steam_id: id.parse().ok()?, name: name.to_string() })
}

/// [`PLAYER_VAR`]'s value for `peer`.
pub fn player(peer: &Peer) -> String {
    format!("{} {}", peer.steam_id, peer.name.replace('\0', ""))
}

fn token() -> String {
    // (each RandomState is keyed by the system's random numbers)
    let word = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", word(), word())
}

/// Waits for other processes' [`connect`]s until the listener is dropped.
pub fn listen() -> Result<(Listener, Address), String> {
    let failed = |e: std::io::Error| format!("Couldn't open a local connection: {e}");
    let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
    socket.set_nonblocking(true).map_err(failed)?;
    let address = Address { port: socket.local_addr().map_err(failed)?.port(), token: token() };
    let (tx, rx) = channel();
    let listener = Listener::local(rx);
    let open = Arc::downgrade(&listener.status);
    let expected = address.token.clone();
    std::thread::spawn(move || accept(socket, open, expected, tx));
    Ok((listener, address))
}

fn accept<T>(socket: TcpListener, open: Weak<T>, token: String, links: Sender<Link>) {
    while open.strong_count() > 0 {
        match socket.accept() {
            Ok((stream, _)) => {
                let (token, links) = (token.clone(), links.clone());
                // (each on its own: one that says nothing holds up nobody)
                std::thread::spawn(move || {
                    if let Some(peer) = greeted(&stream, &token) {
                        if let Ok(link) = run(stream, peer, Arc::default()) {
                            let _ = links.send(link);
                        }
                    }
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(LOCAL_LINK_STEP_MS * 10)),
        }
    }
}

/// Who connected, if they know the token.
fn greeted(mut stream: &TcpStream, token: &str) -> Option<Peer> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(LOCAL_LINK_HELLO_MS))).ok()?;
    let mut len = [0; 2];
    stream.read_exact(&mut len).ok()?;
    let mut hello = vec![0; u16::from_le_bytes(len) as usize];
    stream.read_exact(&mut hello).ok()?;
    let hello = String::from_utf8(hello).ok()?;
    let rest = hello.strip_prefix(token)?;
    let (id, name) = rest.split_once(' ')?;
    Some(Peer { steam_id: id.parse().ok()?, name: name.to_string() })
}

/// Connects to a [`listen`]ing process as `peer`. `rtt` (microseconds) is what
/// the other end is told the connection takes.
pub fn connect(address: &Address, peer: &Peer, rtt: Arc<AtomicU64>) -> Result<Link, String> {
    let failed = |e: std::io::Error| format!("Couldn't reach the other window: {e}");
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, address.port)).map_err(failed)?;
    let hello = format!("{}{}", address.token, player(peer));
    let len = u16::try_from(hello.len()).map_err(|_| "That name is too long".to_string())?;
    stream.write_all(&len.to_le_bytes()).and_then(|()| stream.write_all(hello.as_bytes())).map_err(failed)?;
    run(stream, Peer::default(), rtt).map_err(failed)
}

fn run(stream: TcpStream, peer: Peer, rtt: Arc<AtomicU64>) -> std::io::Result<Link> {
    stream.set_nonblocking(true)?;
    stream.set_nodelay(true)?;
    let (link, shared): (Link, Arc<Shared>) = Link::new(peer);
    std::thread::spawn(move || {
        let mut pump = Pump::new(TcpWire::new(stream, rtt), shared);
        while pump.step() {
            std::thread::sleep(Duration::from_millis(LOCAL_LINK_STEP_MS));
        }
    });
    Ok(link)
}

struct TcpWire {
    stream: Option<TcpStream>,
    out: Vec<u8>,
    input: Vec<u8>,
    /// Read from `input` so far.
    at: usize,
    ended: bool,
    tell: Arc<AtomicU64>,
    told: u64,
    rtt: Duration,
}

impl TcpWire {
    fn new(stream: TcpStream, tell: Arc<AtomicU64>) -> Self {
        Self { stream: Some(stream), out: Vec::new(), input: Vec::new(), at: 0, ended: false, tell, told: 0, rtt: Duration::ZERO }
    }

    fn flush(&mut self) -> Result<(), String> {
        let stream = self.stream.as_mut().ok_or(LEFT)?;
        let mut sent = 0;
        while sent < self.out.len() {
            match stream.write(&self.out[sent..]) {
                Ok(0) => break,
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => {
                    // (what it sent before leaving is still read)
                    self.ended = true;
                    sent = self.out.len();
                }
            }
        }
        self.out.drain(..sent);
        Ok(())
    }

    fn fill(&mut self) -> Result<(), String> {
        if self.at > 0 {
            self.input.drain(..self.at);
            self.at = 0;
        }
        let stream = self.stream.as_mut().ok_or(LEFT)?;
        let mut buffer = [0; 16 * 1024];
        while !self.ended && self.input.len() < LOCAL_LINK_BUFFER_BYTES {
            match stream.read(&mut buffer) {
                Ok(0) => self.ended = true,
                Ok(n) => self.input.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => self.ended = true,
            }
        }
        Ok(())
    }

    /// The next `n` bytes after `skip`, once they are here.
    fn peek(&self, skip: usize, n: usize) -> Option<&[u8]> {
        self.input.get(self.at + skip..self.at + skip + n)
    }

    fn frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        loop {
            let Some(len) = self.peek(0, 4) else { return Ok(None) };
            let len = u32::from_le_bytes(len.try_into().expect("four bytes"));
            if len == RTT_FRAME {
                let Some(us) = self.peek(4, 8) else { return Ok(None) };
                self.rtt = Duration::from_micros(u64::from_le_bytes(us.try_into().expect("eight bytes")));
                self.at += 12;
                continue;
            }
            let len = len as usize;
            if len > STEAM_CHUNK_BYTES + 1 {
                return Err("the other side sent something unexpected".into());
            }
            let Some(body) = self.peek(4, len) else { return Ok(None) };
            let body = body.to_vec();
            self.at += 4 + len;
            return Ok(Some(body));
        }
    }
}

impl Wire for TcpWire {
    fn poll(&mut self) -> Result<bool, String> {
        let rtt = self.tell.load(Ordering::Relaxed);
        if rtt != self.told {
            self.told = rtt;
            self.out.extend_from_slice(&RTT_FRAME.to_le_bytes());
            self.out.extend_from_slice(&rtt.to_le_bytes());
        }
        self.flush()?;
        Ok(true)
    }

    fn send(&mut self, bytes: &[u8], _reliable: bool) -> Result<Sent, String> {
        if self.out.len() >= LOCAL_LINK_BUFFER_BYTES {
            return Ok(Sent::Full);
        }
        self.out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        self.out.extend_from_slice(bytes);
        self.flush()?;
        Ok(Sent::Yes)
    }

    fn recv(&mut self) -> Result<Option<Vec<u8>>, String> {
        if let Some(message) = self.frame()? {
            return Ok(Some(message));
        }
        self.fill()?;
        match self.frame()? {
            Some(message) => Ok(Some(message)),
            None if self.ended => Err(LEFT.into()),
            None => Ok(None),
        }
    }

    fn rtt(&mut self) -> Duration {
        self.rtt
    }

    fn close(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_millis(LOCAL_LINK_HELLO_MS)));
            let _ = stream.write_all(&self.out);
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    }
}

/// Carries one player's messages between Steam and a local process. Dropping
/// it, or either side leaving, ends both.
pub struct Bridge {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Bridge {
    /// `rtt` is the one `local` was [`connect`]ed with.
    pub fn new(steam: Link, local: Link, rtt: Arc<AtomicU64>) -> Self {
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let bridge = Self { stop: Arc::clone(&stop), done: Arc::clone(&done) };
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                rtt.store(steam.rtt().as_micros() as u64, Ordering::Relaxed);
                match (carry(&steam, &local), carry(&local, &steam)) {
                    (Ok(false), Ok(false)) => std::thread::sleep(Duration::from_millis(LOCAL_LINK_STEP_MS)),
                    (Ok(_), Ok(_)) => {}
                    _ => break,
                }
            }
            drop((steam, local));
            done.store(true, Ordering::Relaxed);
        });
        bridge
    }

    pub fn over(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Moves what is waiting; whether anything was. A side that reads slowly
/// leaves the rest with the sender.
fn carry(from: &Link, to: &Link) -> Result<bool, String> {
    let mut moved = false;
    loop {
        let (slots, room) = to.reliable_headroom();
        if slots == 0 || room < STEAM_RELIABLE_MAX_BYTES {
            return Ok(moved);
        }
        let Some((bytes, unreliable)) = from.take()? else { return Ok(moved) };
        to.send(bytes, unreliable)?;
        moved = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn next(link: &Link) -> Result<Vec<u8>, String> {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Some(b) = link.recv()? {
                return Ok(b);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err("nothing came".into())
    }

    fn accepted(door: &Listener) -> Option<Link> {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Some(link) = door.accept() {
                return Some(link);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    #[test]
    fn a_player_window_talks_through_the_editor() {
        let (door, address) = listen().unwrap();
        let ping = Arc::new(AtomicU64::new(0));
        let ann = Peer { steam_id: 77, name: "Ann with spaces".into() };
        let local = connect(&address, &ann, Arc::clone(&ping)).unwrap();
        let window = accepted(&door).unwrap();
        assert_eq!(window.peer(), ann);
        let (steam, far) = crate::local::pair();
        let bridge = Bridge::new(steam, local, ping);
        // Order holds, and a message of many pieces comes whole.
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7) as u8).collect();
        far.send(b"first".to_vec(), false).unwrap();
        far.send(big.clone(), false).unwrap();
        window.send(big.clone(), false).unwrap();
        window.send(b"last".to_vec(), false).unwrap();
        assert_eq!(next(&window).unwrap(), b"first");
        assert!(next(&window).unwrap() == big);
        assert!(next(&far).unwrap() == big);
        assert_eq!(next(&far).unwrap(), b"last");
        far.send(b"quick".to_vec(), true).unwrap();
        assert_eq!(next(&window).unwrap(), b"quick");
        // One side leaving ends the other, after what it still said.
        far.send(b"bye".to_vec(), false).unwrap();
        drop(far);
        assert_eq!(next(&window).unwrap(), b"bye");
        assert!(next(&window).is_err_and(|e| e != "nothing came"));
        assert!(bridge.over());
    }

    #[test]
    fn a_window_hears_how_far_the_host_is() {
        let (door, address) = listen().unwrap();
        let ping = Arc::new(AtomicU64::new(0));
        let _local = connect(&address, &Peer::default(), Arc::clone(&ping)).unwrap();
        let window = accepted(&door).unwrap();
        ping.store(42_000, Ordering::Relaxed);
        let end = Instant::now() + Duration::from_secs(5);
        while window.rtt() != Duration::from_millis(42) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(window.rtt(), Duration::from_millis(42));
    }

    #[test]
    fn only_who_knows_the_token_gets_in() {
        let (door, address) = listen().unwrap();
        let wrong = Address { token: "0".repeat(32), ..address.clone() };
        let link = connect(&wrong, &Peer { steam_id: 5, name: "Eve".into() }, Arc::default()).unwrap();
        assert!(next(&link).is_err_and(|e| e != "nothing came"));
        assert!(door.accept().is_none());
        connect(&address, &Peer { steam_id: 6, name: "Bo".into() }, Arc::default()).unwrap();
        assert_eq!(accepted(&door).unwrap().peer().name, "Bo");
    }

    #[test]
    fn a_player_is_told_who_it_is() {
        let p = Peer { steam_id: 9, name: "Zoë B".into() };
        let v = player(&p);
        let (id, name) = v.split_once(' ').unwrap();
        assert_eq!((id, name), ("9", "Zoë B"));
    }
}
