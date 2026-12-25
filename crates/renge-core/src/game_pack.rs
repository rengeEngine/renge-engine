//! The files an exported game carries, in one that other programs can't open:
//! `Data/Game.pak` has its place, icon and settings, `Data/Engine.pak` the
//! engine's own pictures. Everything in one is compressed and encrypted, and
//! is read straight into memory.
//!
//! The key has to be in the game for the game to start, as it is with every
//! engine: this keeps people from opening or changing the files, and isn't
//! proof against someone who takes the program itself apart.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"RENGEPAK";
const VERSION: u32 = 1;
/// The magic, the version, the salt, and the index's place and length.
const HEADER: usize = 8 + 4 + 32 + 8 + 4;
const LEVEL: i32 = 12;
/// The index's nonce; the files' are their places in it.
const INDEX: u64 = u64::MAX;
/// What the keys are made from. A program that has it can read packs.
pub const KEY: &str = "Renge Engine 2026-12-24 exported game files";
/// No file of a game is larger, whatever a damaged index says.
const LARGEST: u64 = 4 << 30;

#[derive(Serialize, Deserialize)]
struct Entry {
    name: String,
    at: u64,
    len: u64,
    size: u64,
    squeezed: bool,
}

fn cipher(salt: &[u8; 32]) -> ChaCha20Poly1305 {
    // (every pack has a key of its own, so a nonce is never used twice)
    let key = blake3::derive_key(KEY, salt);
    ChaCha20Poly1305::new(Key::from_slice(&key))
}

fn nonce(n: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[..8].copy_from_slice(&n.to_le_bytes());
    *Nonce::from_slice(&bytes)
}

/// Writes a pack, a file at a time. [`Writer::finish`] makes it one.
pub struct Writer {
    file: std::io::BufWriter<File>,
    path: PathBuf,
    salt: [u8; 32],
    at: u64,
    index: Vec<Entry>,
}

impl Writer {
    pub fn create(path: &Path) -> Result<Self, String> {
        let mut salt = [0; 32];
        getrandom::getrandom(&mut salt).map_err(|e| e.to_string())?;
        let failed = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut file = std::io::BufWriter::new(File::create(path).map_err(failed)?);
        file.write_all(&[0; HEADER]).map_err(failed)?;
        Ok(Self { file, path: path.to_path_buf(), salt, at: HEADER as u64, index: Vec::new() })
    }

    fn put(&mut self, n: u64, plain: &[u8]) -> Result<u64, String> {
        let sealed = cipher(&self.salt).encrypt(&nonce(n), plain).map_err(|e| e.to_string())?;
        self.file.write_all(&sealed).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.at += sealed.len() as u64;
        Ok(sealed.len() as u64)
    }

    pub fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let small = zstd::bulk::compress(bytes, LEVEL).map_err(|e| e.to_string())?;
        // (photos are compressed already)
        let squeezed = small.len() < bytes.len() / 20 * 19;
        let at = self.at;
        let len = self.put(self.index.len() as u64, if squeezed { &small } else { bytes })?;
        self.index.push(Entry { name: name.into(), at, len, size: bytes.len() as u64, squeezed });
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        let index = serde_json::to_vec(&self.index).map_err(|e| e.to_string())?;
        let at = self.at;
        let len = self.put(INDEX, &index)?;
        let mut header = Vec::with_capacity(HEADER);
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&VERSION.to_le_bytes());
        header.extend_from_slice(&self.salt);
        header.extend_from_slice(&at.to_le_bytes());
        header.extend_from_slice(&(len as u32).to_le_bytes());
        let done = self.file.seek(SeekFrom::Start(0)).and_then(|_| self.file.write_all(&header)).and_then(|()| self.file.flush());
        done.map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// A pack opened to read from.
pub struct Reader {
    file: Mutex<File>,
    path: PathBuf,
    cipher: ChaCha20Poly1305,
    index: Vec<Entry>,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let bad = |why: &str| format!("{}: {why}", path.display());
        let mut file = File::open(path).map_err(|e| bad(&e.to_string()))?;
        let whole = file.metadata().map_err(|e| bad(&e.to_string()))?.len();
        let mut head = [0; HEADER];
        file.read_exact(&mut head).map_err(|_| bad("not a game file"))?;
        let (magic, rest) = head.split_at(8);
        let (version, rest) = rest.split_at(4);
        let (salt, rest) = rest.split_at(32);
        let (at, len) = rest.split_at(8);
        if magic != MAGIC {
            return Err(bad("not a game file"));
        }
        if version != VERSION.to_le_bytes() {
            return Err(bad("made for another version of this game"));
        }
        let cipher = cipher(salt.try_into().expect("32 bytes"));
        let at = u64::from_le_bytes(at.try_into().expect("8 bytes"));
        let len = u64::from(u32::from_le_bytes(len.try_into().expect("4 bytes")));
        let index = sealed(&mut file, whole, at, len).ok().and_then(|b| cipher.decrypt(&nonce(INDEX), &b[..]).ok());
        let index = index.and_then(|b| serde_json::from_slice(&b).ok()).ok_or_else(|| bad("damaged"))?;
        Ok(Self { file: Mutex::new(file), path: path.to_path_buf(), cipher, index })
    }

    /// A file's bytes. `None` when there is no file with this name.
    pub fn read(&self, name: &str) -> Option<Result<Vec<u8>, String>> {
        let n = self.index.iter().position(|e| e.name == name)?;
        Some(self.entry(n).map_err(|why| format!("{}: {name}: {why}", self.path.display())))
    }

    fn entry(&self, n: usize) -> Result<Vec<u8>, String> {
        let e = &self.index[n];
        let bytes = {
            let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
            let whole = file.metadata().map_err(|e| e.to_string())?.len();
            sealed(&mut file, whole, e.at, e.len)?
        };
        let plain = self.cipher.decrypt(&nonce(n as u64), &bytes[..]).map_err(|_| "damaged")?;
        let plain = if e.squeezed {
            let size = usize::try_from(e.size.min(LARGEST)).map_err(|e| e.to_string())?;
            zstd::bulk::decompress(&plain, size).map_err(|e| e.to_string())?
        } else {
            plain
        };
        if plain.len() as u64 != e.size { Err("damaged".into()) } else { Ok(plain) }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.iter().map(|e| e.name.as_str())
    }
}

/// Whether a file is a pack, of any version and whole or not.
pub fn is_pack(path: &Path) -> bool {
    let mut magic = [0; 8];
    File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == *MAGIC
}

/// `len` bytes at `at`, if the file is that long.
fn sealed(file: &mut File, whole: u64, at: u64, len: u64) -> Result<Vec<u8>, String> {
    if at.checked_add(len).is_none_or(|end| end > whole) {
        return Err("damaged".into());
    }
    let mut bytes = vec![0; len as usize];
    file.seek(SeekFrom::Start(at)).and_then(|_| file.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    Ok(bytes)
}

static ENGINE: OnceLock<Reader> = OnceLock::new();

/// The engine's files come from this pack from now on (an exported game's).
pub fn use_engine(pack: Reader) {
    let _ = ENGINE.set(pack);
}

/// A file that ships with the engine: out of the game's pack, or loose beside
/// the program ([`crate::paths::resource`]).
pub fn resource(name: &str) -> Option<Vec<u8>> {
    match ENGINE.get() {
        Some(pack) => pack.read(name)?.map_err(|e| log::warn!("{e}")).ok(),
        None => std::fs::read(crate::paths::resource(name)).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("renge-pack-{}-{name}.pak", std::process::id()))
    }

    fn pack(path: &Path) -> Vec<u8> {
        let mut w = Writer::create(path).unwrap();
        w.add("level", "print('hello') ".repeat(500).as_bytes()).unwrap();
        w.add("empty", b"").unwrap();
        w.add("photo", &blake3::hash(b"noise").as_bytes()[..]).unwrap();
        w.finish().unwrap();
        std::fs::read(path).unwrap()
    }

    #[test]
    fn files_come_back_and_nothing_shows_from_outside() {
        let path = file("whole");
        let bytes = pack(&path);
        let r = Reader::open(&path).unwrap();
        assert_eq!(r.names().collect::<Vec<_>>(), ["level", "empty", "photo"]);
        assert_eq!(r.read("level").unwrap().unwrap(), "print('hello') ".repeat(500).as_bytes());
        assert_eq!(r.read("empty").unwrap().unwrap(), b"");
        assert_eq!(r.read("photo").unwrap().unwrap(), blake3::hash(b"noise").as_bytes());
        assert!(r.read("other").is_none());
        assert!(bytes.len() < 1500, "compressed");
        for text in ["print", "hello", "level", "photo"] {
            assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()), "{text} can be read");
        }
        assert_ne!(bytes, pack(&path), "two exports share no key");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_changed_or_cut_file_is_refused() {
        let path = file("changed");
        let bytes = pack(&path);
        for at in [0, 9, 20, 47, 53, bytes.len() - 1] {
            let mut b = bytes.clone();
            b[at] ^= 1;
            std::fs::write(&path, &b).unwrap();
            assert!(Reader::open(&path).is_err(), "byte {at}");
        }
        let mut b = bytes.clone();
        b[HEADER] ^= 1;
        std::fs::write(&path, &b).unwrap();
        assert!(Reader::open(&path).unwrap().read("level").unwrap().is_err());
        for len in [0, 10, HEADER, bytes.len() - 1] {
            std::fs::write(&path, &bytes[..len]).unwrap();
            assert!(Reader::open(&path).is_err(), "{len} bytes");
            assert_eq!(is_pack(&path), len > 8);
        }
        std::fs::remove_file(path).unwrap();
    }
}
