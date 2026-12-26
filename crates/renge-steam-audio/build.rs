//! Puts Valve's Steam Audio library beside the binaries, where lib.rs looks
//! for it. It isn't in the repository: the first build takes the one file this
//! platform needs out of Valve's release (15 to 19 MB of a 181 MB zip) and
//! checks it against the hash below. Later builds have it.
//!
//! RENGE_STEAM_AUDIO_LIB=/path/to/library uses a file that is already there
//! instead (a build without a network). Without the library everything still
//! builds and runs, with plain left/right panning.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

const RELEASE: &str = "https://github.com/ValveSoftware/steam-audio/releases/download/v4.8.1/steamaudio_4.8.1.zip";

struct Library {
    name: &'static str,
    /// Where its packed (deflated) bytes are in the zip, and how many.
    at: u64,
    packed: u64,
    sha256: &'static str,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RENGE_STEAM_AUDIO_LIB");
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let library = match (env("CARGO_CFG_TARGET_OS").as_str(), env("CARGO_CFG_TARGET_ARCH").as_str()) {
        // (Apple Silicon and Intel in one)
        ("macos", _) => Library {
            name: "libphonon.dylib",
            at: 84_021_841,
            packed: 15_020_404,
            sha256: "7cedf26c7e1fdb378971989236c52af6723246226381f14da855a028f142f92c",
        },
        ("linux", "x86_64") => Library {
            name: "libphonon.so",
            at: 51_490_462,
            packed: 17_117_008,
            sha256: "faf7c4d69e0f104366f6553cda38d3f946f761f7db223baf12663f6fbf2387da",
        },
        ("windows", "x86_64") => Library {
            name: "phonon.dll",
            at: 119_554_693,
            packed: 18_897_092,
            sha256: "ca3dbc01dbc24492717011e80f6a51404ca143ae344ca660971d2c983f1e058d",
        },
        // Valve has none for the others.
        _ => return,
    };
    // OUT_DIR is target/<profile>/build/<this>/out.
    let out = PathBuf::from(env("OUT_DIR"));
    let (Some(profile), Some(target)) = (out.ancestors().nth(3), out.ancestors().nth(4)) else { return };
    let beside = profile.join(library.name);
    // (missing: this runs again)
    println!("cargo:rerun-if-changed={}", beside.display());
    if let Err(e) = put(&library, &beside, &target.join("steam-audio")) {
        println!("cargo:warning=no Steam Audio, so sounds are only panned left and right: {e}");
    }
}

fn put(library: &Library, beside: &Path, kept: &Path) -> Result<(), String> {
    if let Some(given) = std::env::var_os("RENGE_STEAM_AUDIO_LIB") {
        return std::fs::copy(&given, beside).map(drop).map_err(|e| format!("{}: {e}", given.display()));
    }
    if right(library, beside) {
        return Ok(());
    }
    // (kept for the other profiles)
    let ours = kept.join(library.name);
    if !right(library, &ours) {
        std::fs::create_dir_all(kept).map_err(|e| e.to_string())?;
        fetch(library, &ours)?;
    }
    std::fs::copy(&ours, beside).map(drop).map_err(|e| e.to_string())
}

fn right(library: &Library, file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|bytes| hash(&bytes) == library.sha256)
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn fetch(library: &Library, to: &Path) -> Result<(), String> {
    let part = to.with_extension("part");
    let range = format!("{}-{}", library.at, library.at + library.packed - 1);
    let done = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "--connect-timeout", "20", "-r", &range, "-o"])
        .arg(&part)
        .arg(RELEASE)
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    if !done.success() {
        return Err(format!("curl couldn't fetch {RELEASE}"));
    }
    let packed = std::fs::read(&part).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&part);
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(&packed[..]), &mut bytes)
        .map_err(|e| format!("{} in {RELEASE}: {e}", library.name))?;
    if hash(&bytes) != library.sha256 {
        return Err(format!("{} in {RELEASE} is not the file it should be", library.name));
    }
    std::fs::write(to, bytes).map_err(|e| e.to_string())
}
