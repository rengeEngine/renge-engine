//! Imported meshes, pictures, animations and sounds for the other players.
//!
//! A document names an imported file by an address made of its hash
//! (renge-core's custom_assets.rs). Whoever sends something that uses one
//! says so first, so the other side waits for the file rather than giving up
//! on it, and the file follows in pieces when the link has nothing better to
//! do. Loading it meanwhile is like loading from a slow server.
use rbx_dom_weak::types::Variant;
use renge_core::asset_import::IMPORT_PREFIX;
use renge_core::mech::{
    SHARED_ASSETS_MAX, SHARED_ASSETS_MAX_BYTES, SHARED_ASSET_BACKLOG_BYTES, SHARED_ASSET_MAX_BYTES,
    SHARED_ASSET_PIECE_BYTES, STEAM_QUEUE_BYTES,
};
use renge_core::{assets, custom_assets};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

/// The next part of a file. Pieces of one file come in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Piece {
    uri: String,
    size: u64,
    #[serde(serialize_with = "blob")]
    bytes: Vec<u8>,
}

fn blob<S: serde::Serializer>(v: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bytes(v)
}

/// What one peer was told of and what it still has to be sent.
#[derive(Default)]
pub(crate) struct Outbox {
    told: HashSet<String>,
    queue: VecDeque<(String, usize)>,
    /// When the paced sending began, and how much went out since.
    paced: Option<(Instant, usize)>,
}

impl Outbox {
    /// The imported files among `values` the peer hasn't heard of. They are
    /// to be announced ahead of the values.
    pub fn announce<'a>(&mut self, values: impl Iterator<Item = &'a Variant>) -> Vec<String> {
        let mut new = Vec::new();
        for uri in values.filter_map(custom_assets::import_uri) {
            // (one missing here is missing there too)
            let have = assets::generated_fetch(uri).is_some();
            if have && !self.told.contains(uri) {
                self.told.insert(uri.to_string());
                self.queue.push_back((uri.to_string(), 0));
                new.push(uri.to_string());
            }
        }
        new
    }

    /// The peer has this file: it sent it, or is about to.
    pub fn has(&mut self, uri: &str) {
        self.told.insert(uri.to_string());
    }

    #[cfg(test)]
    pub fn told(&self, uri: &str) -> bool {
        self.told.contains(uri)
    }

    #[cfg(test)]
    pub fn idle(&self) -> bool {
        self.queue.is_empty()
    }

    /// Sends pieces while the link is quiet, at most `rate` bytes a second.
    pub fn pump(
        &mut self,
        rate: Option<usize>,
        headroom: impl Fn() -> (usize, usize),
        mut send: impl FnMut(Piece) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.queue.is_empty() {
            self.paced = None;
            return Ok(());
        }
        // (files that are themselves on their way here go last)
        for _ in 0..self.queue.len() {
            let Some((uri, at)) = self.queue.front_mut() else { break };
            let Some(bytes) = assets::generated(uri) else {
                self.queue.rotate_left(1);
                continue;
            };
            loop {
                let (slots, room) = headroom();
                if slots == 0 || room.saturating_add(SHARED_ASSET_BACKLOG_BYTES) < STEAM_QUEUE_BYTES {
                    return Ok(());
                }
                if let Some(rate) = rate {
                    let (since, sent) = self.paced.get_or_insert((Instant::now(), 0));
                    if *sent as f64 > since.elapsed().as_secs_f64() * rate as f64 {
                        return Ok(());
                    }
                    *sent += SHARED_ASSET_PIECE_BYTES;
                }
                let end = (*at + SHARED_ASSET_PIECE_BYTES).min(bytes.len());
                send(Piece { uri: uri.clone(), size: bytes.len() as u64, bytes: bytes[*at..end].to_vec() })?;
                *at = end;
                if end == bytes.len() {
                    break;
                }
            }
            self.queue.pop_front();
        }
        Ok(())
    }
}

/// Files a peer said it would send.
#[derive(Default)]
pub(crate) struct Inbox {
    coming: HashMap<String, Vec<u8>>,
    held: usize,
}

impl Inbox {
    pub fn expect(&mut self, uris: Vec<String>) -> Result<(), String> {
        for uri in uris {
            if self.coming.len() >= SHARED_ASSETS_MAX {
                return Err("Too many files at once".into());
            }
            if !uri.starts_with(IMPORT_PREFIX) || self.coming.contains_key(&uri) {
                continue;
            }
            if assets::generated(&uri).is_none() {
                assets::await_generated(&uri);
            }
            self.coming.insert(uri, Vec::new());
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn idle(&self) -> bool {
        self.coming.is_empty()
    }

    pub fn take(&mut self, piece: Piece) -> Result<(), String> {
        let file = self.coming.get_mut(&piece.uri).ok_or("A file came unannounced")?;
        let size = usize::try_from(piece.size).unwrap_or(usize::MAX);
        self.held += piece.bytes.len();
        if size > SHARED_ASSET_MAX_BYTES || file.len() + piece.bytes.len() > size || self.held > SHARED_ASSETS_MAX_BYTES {
            return Err("A file is too large".into());
        }
        file.extend_from_slice(&piece.bytes);
        if file.len() < size {
            return Ok(());
        }
        let bytes = self.coming.remove(&piece.uri).unwrap_or_default();
        self.held -= bytes.len();
        let done = custom_assets::accept(&piece.uri, bytes);
        assets::forget_awaited(&piece.uri);
        done
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        for uri in self.coming.keys() {
            assets::forget_awaited(uri);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::types::ContentId;

    /// What a peer sends is only taken as announced, whole and unchanged.
    #[test]
    fn files_arrive_in_pieces_and_are_checked() {
        let bytes: Vec<u8> = (0..SHARED_ASSET_PIECE_BYTES * 2 + 5).map(|i| (i * 7 % 251) as u8).collect();
        let uri = custom_assets::register("share-test.bin", bytes.clone());
        let value = Variant::ContentId(ContentId::from(uri.clone()));
        let mut out = Outbox::default();
        assert_eq!(out.announce([&value, &value].into_iter()), [uri.clone()]);
        assert!(out.announce([&value].into_iter()).is_empty());
        let mut pieces = Vec::new();
        // A busy link carries no files.
        out.pump(None, || (10, 0), |p| Ok(pieces.push(p))).unwrap();
        assert!(pieces.is_empty());
        out.pump(None, || (10, STEAM_QUEUE_BYTES), |p| Ok(pieces.push(p))).unwrap();
        assert_eq!(pieces.len(), 3);

        assets::unregister_generated(&uri);
        let mut inbox = Inbox::default();
        assert!(inbox.take(pieces[0].clone()).is_err(), "unannounced");
        inbox.expect(vec![uri.clone()]).unwrap();
        assert!(matches!(assets::generated_fetch(&uri), Some(assets::Fetch::Pending)));
        let mut game = crate::game::Game::new(None);
        game.poll_assets();
        let drawn = game.asset_gen;
        for p in &pieces {
            inbox.take(p.clone()).unwrap();
        }
        game.poll_assets();
        assert!(game.asset_gen > drawn, "what waited for it is drawn again");
        assert_eq!(*assets::generated(&uri).unwrap(), bytes);

        assets::unregister_generated(&uri);
        inbox.expect(vec![uri.clone()]).unwrap();
        pieces[1].bytes[0] ^= 1;
        assert!(pieces.iter().map(|p| inbox.take(p.clone())).any(|r| r.is_err()), "damaged");
        assert!(assets::generated_fetch(&uri).is_none());

        // A peer that leaves takes its promises with it.
        inbox.expect(vec![uri.clone()]).unwrap();
        drop(inbox);
        assert!(assets::generated_fetch(&uri).is_none());
    }
}
