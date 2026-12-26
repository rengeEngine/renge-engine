//! What exported games are made from: Renge Engine's player for each system
//! (docs/EXPORT.md). The app carries the ones for other systems in `players`
//! (tools/players.sh); one it came without is taken from a download of Renge
//! Engine for that system.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use flate2::read::{DeflateDecoder, GzDecoder};
use renge_core::paths;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub const ALL: [Self; 3] = [Self::Windows, Self::MacOs, Self::Linux];

    pub fn here() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
        }
    }

    /// The player, or the editor (which has the player in it).
    pub fn programs(self) -> [&'static str; 2] {
        match self {
            Self::Windows => ["renge-player.exe", "renge-engine.exe"],
            _ => ["renge-player", "renge-engine"],
        }
    }

    pub fn steam_library(self) -> &'static str {
        match self {
            Self::Windows => "steam_api64.dll",
            Self::MacOs => "libsteam_api.dylib",
            Self::Linux => "libsteam_api.so",
        }
    }

    /// Steam Audio, which the program does without if it isn't there.
    pub fn sound_library(self) -> &'static str {
        match self {
            Self::Windows => "phonon.dll",
            Self::MacOs => "libphonon.dylib",
            Self::Linux => "libphonon.so",
        }
    }

    /// The system a program is for, by how its file starts.
    fn of_program(start: &[u8]) -> Option<Self> {
        match start {
            [b'M', b'Z', ..] => Some(Self::Windows),
            [0x7f, b'E', b'L', b'F', ..] => Some(Self::Linux),
            [0xcf, 0xfa, 0xed, 0xfe, ..] | [0xca, 0xfe, 0xba, 0xbe, ..] => Some(Self::MacOs),
            _ => None,
        }
    }
}

/// What an export for one platform is made from. A file ending in `.gz` is
/// unpacked on the way.
#[derive(Debug, Clone)]
pub struct Template {
    pub program: PathBuf,
    pub steam: Option<PathBuf>,
    pub sound: Option<PathBuf>,
}

impl Template {
    pub fn in_folder(dir: &Path, platform: Platform) -> Option<Self> {
        let file = |name: &str| [dir.join(name), dir.join(format!("{name}.gz"))].into_iter().find(|p| p.is_file());
        let program = platform.programs().into_iter().find_map(file)?;
        Some(Self { program, steam: file(platform.steam_library()), sound: file(platform.sound_library()) })
    }

    /// This renge for its own platform, else the player that came with it for
    /// the other one, else one that was added.
    pub fn find(platform: Platform) -> Option<Self> {
        if platform == Platform::here() {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            return Self::in_folder(dir, platform).or_else(|| {
                let file = |name: &str| Some(dir.join(name)).filter(|p| p.is_file());
                let (steam, sound) = (file(platform.steam_library()), file(platform.sound_library()));
                Some(Self { program: exe.clone(), steam, sound })
            });
        }
        let ours = paths::resource(&format!("players/{}/{}.gz", platform.name(), platform.programs()[0]));
        if let Some(t) = ours.parent().and_then(|d| Self::in_folder(d, platform)) {
            return Some(t);
        }
        let dir = added(platform);
        let mut places = vec![dir.clone(), dir.join("Renge Engine.app/Contents/MacOS")];
        // (a package unpacked by hand has a folder of its own)
        if let Ok(inside) = std::fs::read_dir(&dir) {
            places.extend(inside.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
        places.iter().find_map(|d| Self::in_folder(d, platform))
    }

    /// The computers it runs on, where that isn't all of the platform's.
    pub fn chips(&self) -> Option<&'static str> {
        let mut start = [0; 20];
        open(&self.program).ok()?.read_exact(&mut start).ok()?;
        match (Platform::of_program(&start)?, start[4], start[18]) {
            (Platform::MacOs, 0x0c, _) => Some("Apple Silicon"),
            (Platform::MacOs, 0x07, _) => Some("Intel"),
            (Platform::Linux, _, 0xb7) => Some("ARM"),
            _ => None,
        }
    }
}

/// Where a player that was added is kept.
fn added(platform: Platform) -> PathBuf {
    paths::data().join("renge").join("templates").join(platform.name())
}

fn open(path: &Path) -> std::io::Result<Box<dyn Read>> {
    let file = File::open(path)?;
    Ok(if path.extension().is_some_and(|e| e == "gz") { Box::new(GzDecoder::new(file)) } else { Box::new(file) })
}

/// Copies a template's file, unpacked.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let copied = open(from).and_then(|mut r| std::io::copy(&mut r, &mut File::create(to)?));
    copied.map(drop).map_err(|e| format!("{}: {e}", from.display()))
}

/// Copies the program of an export, if it can read the game's files.
pub fn copy_program(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", from.display());
    let mut program = Vec::new();
    open(from).and_then(|mut r| r.read_to_end(&mut program)).map_err(failed)?;
    let key = renge_core::game_pack::KEY.as_bytes();
    if !program.windows(key.len()).any(|w| w == key) {
        return Err("Renge Engine for this system is an older one. Add the version you are using now.".into());
    }
    std::fs::write(to, program).map_err(|e| format!("{}: {e}", to.display()))
}

/// Takes the player for `platform` out of a download of Renge Engine for it:
/// the .zip or .tar.gz, or a program out of one.
pub fn add(file: &Path, platform: Platform) -> Result<(), String> {
    add_to(file, platform, &added(platform))
}

fn add_to(file: &Path, platform: Platform, dir: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", file.display());
    let mut found = Found { platform, program: None, steam: None, sound: None, other: None };
    let mut start = [0; 4];
    let mut opened = File::open(file).map_err(failed)?;
    let _ = opened.read_exact(&mut start);
    opened.rewind().map_err(failed)?;
    if start.starts_with(b"PK") {
        each_in_zip(&mut opened, &mut |name, r| found.look(name, r)).map_err(failed)?;
    } else if start.starts_with(&[0x1f, 0x8b]) {
        each_in_tar(&mut GzDecoder::new(opened), &mut |name, r| found.look(name, r)).map_err(failed)?;
    } else {
        // (a program by itself, with the rest beside it)
        for path in [file.to_path_buf(), file.with_file_name(platform.steam_library()), file.with_file_name(platform.sound_library())] {
            if let Ok(mut r) = File::open(&path) {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                found.look(&name, &mut r).map_err(failed)?;
            }
        }
    }
    let wants = platform.name();
    let Some((rank, program)) = found.program else {
        return Err(match found.other {
            Some(other) => format!("That is Renge Engine for {}. Choose the one for {wants}.", other.name()),
            None => format!("No Renge Engine for {wants} in {}.", file.display()),
        });
    };
    let Some(steam) = found.steam else {
        return Err(format!("{} has no {}, which the game needs to start.", file.display(), platform.steam_library()));
    };
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let name = platform.programs()[rank];
    let sound = found.sound.map(|sound| (platform.sound_library(), sound));
    for (name, bytes) in [(platform.steam_library(), steam)].into_iter().chain(sound).chain([(name, program)]) {
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, dir.join(name))).map_err(failed)?;
    }
    // (an earlier one's player would be used before this editor)
    if rank == 1 {
        let _ = std::fs::remove_file(dir.join(platform.programs()[0]));
    }
    Ok(())
}

/// The files wanted from a package, as they come by.
struct Found {
    platform: Platform,
    /// With its place in `Platform::programs`.
    program: Option<(usize, Vec<u8>)>,
    steam: Option<Vec<u8>>,
    sound: Option<Vec<u8>>,
    /// A program for another system.
    other: Option<Platform>,
}

impl Found {
    fn look(&mut self, name: &str, r: &mut dyn Read) -> std::io::Result<()> {
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let (name, packed) = name.strip_suffix(".gz").map_or((name, false), |n| (n, true));
        let program = Platform::ALL.iter().find_map(|p| p.programs().iter().position(|n| *n == name));
        let steam = name == self.platform.steam_library();
        let sound = name == self.platform.sound_library();
        if program.is_none() && !steam && !sound || program.is_some_and(|rank| self.program.as_ref().is_some_and(|(have, _)| *have <= rank)) {
            return Ok(());
        }
        let mut bytes = Vec::new();
        if packed {
            GzDecoder::new(r).read_to_end(&mut bytes)?;
        } else {
            r.read_to_end(&mut bytes)?;
        }
        match program {
            Some(rank) => match Platform::of_program(&bytes) {
                Some(p) if p == self.platform => self.program = Some((rank, bytes)),
                other => self.other = self.other.or(other),
            },
            None if sound => self.sound = Some(bytes),
            None => self.steam = Some(bytes),
        }
        Ok(())
    }
}

type Each<'a> = &'a mut dyn FnMut(&str, &mut dyn Read) -> std::io::Result<()>;

fn broken(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("not a whole {what} file"))
}

fn each_in_tar(r: &mut dyn Read, each: Each) -> std::io::Result<()> {
    let mut head = [0; 512];
    loop {
        r.read_exact(&mut head)?;
        if head.iter().all(|b| *b == 0) {
            return Ok(());
        }
        let text = |at: std::ops::Range<usize>| {
            let field = &head[at];
            let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
            String::from_utf8_lossy(&field[..end]).trim().to_string()
        };
        let size = u64::from_str_radix(&text(124..136), 8).map_err(|_| broken("tar"))?;
        let mut inside = r.take(size);
        if matches!(head[156], 0 | b'0') {
            each(&text(0..100), &mut inside)?;
        }
        let left = inside.limit() + size.next_multiple_of(512) - size;
        std::io::copy(&mut r.take(left), &mut std::io::sink())?;
    }
}

/// The directory of a zip: each file's name, method, packed size and place.
fn zip_files(f: &mut File) -> std::io::Result<Vec<(String, u16, u32, u32)>> {
    let len = f.metadata()?.len();
    // (the end record is last, before a comment of up to 64 KB)
    f.seek(SeekFrom::Start(len.saturating_sub(65_557)))?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail)?;
    let u16_at = |b: &[u8], i: usize| b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let read = |f: &mut File| -> Option<Vec<_>> {
        let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (count, size, at) = (u16_at(&tail, end + 10)?, u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?);
        let mut dir = Vec::new();
        f.seek(SeekFrom::Start(at.into())).ok()?;
        f.take(size.into()).read_to_end(&mut dir).ok()?;
        let (mut files, mut i) = (Vec::new(), 0);
        for _ in 0..count {
            let [name, extra, comment] = [28, 30, 32].map(|k| u16_at(&dir, i + k).map(usize::from));
            let (name, next) = (dir.get(i + 46..i + 46 + name?)?, i + 46 + name? + extra? + comment?);
            files.push((String::from_utf8_lossy(name).into_owned(), u16_at(&dir, i + 10)?, u32_at(&dir, i + 20)?, u32_at(&dir, i + 42)?));
            i = next;
        }
        Some(files)
    };
    read(f).ok_or_else(|| broken("zip"))
}

fn each_in_zip(f: &mut File, each: Each) -> std::io::Result<()> {
    for (name, method, size, at) in zip_files(f)? {
        let mut head = [0; 30];
        f.seek(SeekFrom::Start(at.into()))?;
        f.read_exact(&mut head)?;
        let skip = u16::from_le_bytes([head[26], head[27]]) as i64 + u16::from_le_bytes([head[28], head[29]]) as i64;
        f.seek(SeekFrom::Current(skip))?;
        let packed = Read::take(&mut *f, size.into());
        match method {
            0 => each(&name, &mut { packed })?,
            8 => each(&name, &mut DeflateDecoder::new(packed))?,
            _ => {}
        }
    }
    Ok(())
}

/// Whether `file` is a zip of an export with this file in it.
pub fn zip_has(file: &Path, inside: &str) -> bool {
    File::open(file).and_then(|mut f| zip_files(&mut f)).is_ok_and(|files| files.iter().any(|f| f.0.ends_with(inside)))
}

/// Zips a folder. `run` are the names of the programs in it: a zip keeps what
/// may be run, which a folder made on Windows can't.
pub fn zip(folder: &Path, to: &Path, run: &[&str]) -> Result<(), String> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    while let Some(dir) = folders.pop() {
        for e in std::fs::read_dir(&dir).map_err(|e| failed(&dir, e))?.flatten() {
            let path = e.path();
            if path.is_dir() { folders.push(path) } else { files.push(path) }
        }
    }
    files.sort();
    let mut out = std::io::BufWriter::new(File::create(to).map_err(|e| failed(to, e))?);
    let (mut at, mut dir) = (0u32, Vec::new());
    let count = u16::try_from(files.len()).map_err(|_| "too many files for a zip")?;
    let big = || "too large for a zip".to_string();
    for path in &files {
        let bytes = std::fs::read(path).map_err(|e| failed(path, e))?;
        let mut crc = flate2::Crc::new();
        crc.update(&bytes);
        let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = packed.write_all(&bytes).and_then(|()| packed.finish()).map_err(|e| failed(path, e))?;
        let inside = path.strip_prefix(folder.parent().unwrap_or(folder)).unwrap_or(path);
        let name = inside.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let runs = path.file_name().is_some_and(|n| run.iter().any(|r| n == *r));
        // Version 2.0, names in UTF-8, deflated, 1 January 2026.
        let mut about = vec![20, 0, 0, 8, 8, 0, 0, 0, 0x21, 0x5c];
        for n in [crc.sum(), packed.len().try_into().map_err(|_| big())?, bytes.len().try_into().map_err(|_| big())?] {
            about.extend_from_slice(&n.to_le_bytes());
        }
        about.extend_from_slice(&(name.len() as u16).to_le_bytes());
        about.extend_from_slice(&[0, 0]);
        dir.extend_from_slice(b"PK\x01\x02\x14\x03");
        dir.extend_from_slice(&about);
        dir.extend_from_slice(&[0; 6]);
        dir.extend_from_slice(&((if runs { 0o100_755u32 } else { 0o100_644 }) << 16).to_le_bytes());
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
        for part in [&b"PK\x03\x04"[..], &about, name.as_bytes(), &packed] {
            out.write_all(part).map_err(|e| failed(to, e))?;
            at = u32::try_from(part.len()).ok().and_then(|n| at.checked_add(n)).ok_or_else(big)?;
        }
    }
    let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    end.extend_from_slice(&at.to_le_bytes());
    end.extend_from_slice(&[0, 0]);
    out.write_all(&dir).and_then(|()| out.write_all(&end)).and_then(|()| out.flush()).map_err(|e| failed(to, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELF: &[u8] = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0\x3e\0 the player";
    const MAC: &[u8] = b"\xcf\xfa\xed\xfe\x0c\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0 the player";

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("renge-players-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        w.write_all(bytes).unwrap();
        w.finish().unwrap()
    }

    fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, bytes) in files {
            let mut head = [0; 512];
            head[..name.len()].copy_from_slice(name.as_bytes());
            head[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
            head[156] = b'0';
            out.extend_from_slice(&head);
            out.extend_from_slice(bytes);
            out.resize(out.len().next_multiple_of(512), 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    #[test]
    fn a_player_is_taken_out_of_a_linux_download() {
        let d = dir("tar");
        let file = d.join("renge-engine-linux-x86_64.tar.gz");
        let files: [(&str, &[u8]); 5] = [
            ("r/README.md", b"hi"),
            ("r/renge-engine", b"\x7fELF the editor"),
            ("r/renge-player", ELF),
            ("r/libsteam_api.so", b"steam"),
            ("r/libphonon.so", b"sound"),
        ];
        std::fs::write(&file, gz(&tar(&files))).unwrap();
        add_to(&file, Platform::Linux, &d.join("Linux")).unwrap();
        let t = Template::in_folder(&d.join("Linux"), Platform::Linux).unwrap();
        assert_eq!(std::fs::read(&t.program).unwrap(), ELF);
        assert_eq!(std::fs::read(t.steam.unwrap()).unwrap(), b"steam");
        assert_eq!(std::fs::read(t.sound.unwrap()).unwrap(), b"sound");
        let wrong = add_to(&file, Platform::MacOs, &d.join("macOS")).unwrap_err();
        assert!(wrong.contains("for Linux") && !d.join("macOS").exists(), "{wrong}");
        // (cut short)
        let whole = std::fs::read(&file).unwrap();
        std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        assert!(add_to(&file, Platform::Linux, &d.join("again")).is_err() && !d.join("again").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_zip_gives_back_what_went_in() {
        let d = dir("zip");
        let app = d.join("Ré Game");
        std::fs::create_dir_all(app.join("players/macOS")).unwrap();
        std::fs::write(app.join("players/macOS/renge-player.gz"), gz(MAC)).unwrap();
        std::fs::write(app.join("players/macOS/libsteam_api.dylib.gz"), gz(b"steam")).unwrap();
        std::fs::write(app.join("Ré Game"), ELF).unwrap();
        let file = d.join("a.zip");
        zip(&app, &file, &["Ré Game"]).unwrap();
        assert!(zip_has(&file, "Ré Game/Ré Game") && !zip_has(&file, "other"));
        // An app for one system has the players of the others.
        add_to(&file, Platform::MacOs, &d.join("mac")).unwrap();
        let t = Template::in_folder(&d.join("mac"), Platform::MacOs).unwrap();
        assert!(t.sound.is_none(), "one from before Steam Audio");
        assert_eq!((std::fs::read(&t.program).unwrap(), t.chips()), (MAC.to_vec(), Some("Apple Silicon")));
        if cfg!(unix) {
            let out = std::process::Command::new("unzip").arg("-q").arg(&file).arg("-d").arg(d.join("out")).status();
            if out.is_ok_and(|s| s.success()) {
                #[cfg(unix)]
                for (name, mode) in [("Ré Game", 0o755), ("players/macOS/renge-player.gz", 0o644)] {
                    use std::os::unix::fs::PermissionsExt;
                    let made = d.join("out/Ré Game").join(name).metadata().unwrap();
                    assert_eq!(made.permissions().mode() & 0o777, mode, "{name}");
                }
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
