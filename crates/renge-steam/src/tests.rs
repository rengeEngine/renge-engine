use super::*;
use renge_core::mech::{STEAM_CHUNK_BYTES, STEAM_QUEUE_MESSAGES, STEAM_RELIABLE_MAX_BYTES, STEAM_UNRELIABLE_MAX_BYTES};
use std::time::{Duration, Instant};

fn next(link: &Link) -> Vec<u8> {
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(bytes) = link.recv().expect("link ended") {
            return bytes;
        }
        assert!(Instant::now() < by, "no message");
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// A body whose pieces differ, so a swapped or lost piece shows.
fn body(len: usize) -> Vec<u8> {
    (0..len as u32).map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8).collect()
}

#[test]
fn reliable_messages_keep_their_bounds_and_order_at_any_size() {
    let (a, b) = local::pair();
    let sizes = [0, 1, STEAM_CHUNK_BYTES - 1, STEAM_CHUNK_BYTES, STEAM_CHUNK_BYTES + 1, 5 * 1024 * 1024 + 3, 7];
    for &n in &sizes {
        a.send(body(n), false).unwrap();
    }
    for &n in &sizes {
        assert!(next(&b) == body(n), "a {n} byte message changed");
    }
    b.send(b"back".to_vec(), false).unwrap();
    assert_eq!(next(&a), b"back");
}

#[test]
fn an_unreliable_message_too_big_for_a_datagram_still_arrives() {
    let (a, b) = local::pair();
    let big = body(STEAM_UNRELIABLE_MAX_BYTES + 1);
    a.send(big.clone(), true).unwrap();
    assert_eq!(next(&b), big);
}

#[test]
fn a_peer_that_stops_reading_fills_the_queue_and_recovers() {
    let (a, b) = local::pair();
    let mut sent = 0u32;
    let by = Instant::now() + Duration::from_secs(20);
    // The other side's inbox, the wire and this queue fill in turn.
    while a.send(sent.to_be_bytes().to_vec(), false).is_ok() {
        sent += 1;
        assert!(Instant::now() < by, "the queue has no end");
        if sent % 256 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(sent as usize >= STEAM_QUEUE_MESSAGES);
    for i in 0..sent {
        assert_eq!(next(&b), i.to_be_bytes());
    }
    let by = Instant::now() + Duration::from_secs(5);
    while a.reliable_headroom().0 != STEAM_QUEUE_MESSAGES {
        assert!(Instant::now() < by, "the queue never emptied");
        std::thread::yield_now();
    }
    a.send(b"on".to_vec(), false).unwrap();
    assert_eq!(next(&b), b"on");
}

#[test]
fn a_message_over_the_limit_is_refused_and_the_link_lives() {
    let (a, b) = local::pair();
    assert!(a.send(vec![0; STEAM_RELIABLE_MAX_BYTES + 1], false).is_err());
    a.send(b"ok".to_vec(), false).unwrap();
    assert_eq!(next(&b), b"ok");
}

#[test]
fn leaving_delivers_what_was_sent_then_ends_the_other_side() {
    let (a, b) = local::pair();
    a.wait_connected(Duration::from_secs(5)).unwrap();
    a.send(b"last words".to_vec(), false).unwrap();
    drop(a);
    assert_eq!(next(&b), b"last words");
    let by = Instant::now() + Duration::from_secs(5);
    while b.recv().is_ok() {
        assert!(Instant::now() < by, "the other side never heard");
        std::thread::yield_now();
    }
    assert!(b.send(b"hello?".to_vec(), false).is_err());
}

#[test]
fn a_listener_takes_each_player_once() {
    let (listener, door) = local::listener();
    assert!(listener.accept().is_none());
    let guests = [door.join(), door.join()];
    let hosts = [listener.accept().unwrap(), listener.accept().unwrap()];
    assert!(listener.accept().is_none());
    for (i, (host, guest)) in hosts.iter().zip(&guests).enumerate() {
        guest.send(vec![i as u8], false).unwrap();
        assert_eq!(next(host), [i as u8]);
    }
}

#[test]
fn lobbies_are_read_from_a_number_a_link_and_steams_launch_arguments() {
    let lobby = 109_775_241_867_291_234;
    assert_eq!(parse_lobby(" 109775241867291234\n"), Some(lobby));
    assert_eq!(parse_lobby("steam://joinlobby/480/109775241867291234/76561197960287930"), Some(lobby));
    // A profile ID is not a lobby.
    assert_eq!(parse_lobby("76561197960287930"), None);
    assert_eq!(parse_lobby("hello"), None);
    let args = |a: &str| launch_lobby(a.split(' ').map(str::to_string));
    assert_eq!(args("Renge Engine +connect_lobby 109775241867291234"), Some(lobby));
    assert_eq!(args("Renge Engine +connect_lobby"), None);
    assert_eq!(args("Renge Engine place.renge"), None);
    assert_eq!(launch_lobby(connect_string(lobby).split(' ').map(str::to_string)), Some(lobby));
}
