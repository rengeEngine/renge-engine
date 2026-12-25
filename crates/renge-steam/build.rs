//! `cfg(steam)`: this target has Steam's library and the build wants it. Then
//! the library goes beside the binaries, where they look for it.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RENGE_STEAM_APP_ID");
    println!("cargo:rustc-check-cfg=cfg(steam)");
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let (os, arch) = (env("CARGO_CFG_TARGET_OS"), env("CARGO_CFG_TARGET_ARCH"));
    // (the same targets as Cargo.toml's steamworks dependency)
    let library = match (os.as_str(), arch.as_str()) {
        ("macos", _) => "libsteam_api.dylib",
        ("windows", "x86_64") => "steam_api64.dll",
        ("linux", "x86_64" | "aarch64") => "libsteam_api.so",
        _ => return,
    };
    if std::env::var_os("CARGO_FEATURE_STEAM").is_none() {
        return;
    }
    println!("cargo:rustc-cfg=steam");
    // OUT_DIR is target/<profile>/build/<this>/out; steamworks-sys unpacked
    // the library into its own out directory there.
    let out = PathBuf::from(env("OUT_DIR"));
    let (Some(build), Some(profile)) = (out.ancestors().nth(2), out.ancestors().nth(3)) else { return };
    match find(build, library) {
        Some(from) => {
            if let Err(e) = std::fs::copy(&from, profile.join(library)) {
                println!("cargo:warning=couldn't copy {library} beside the binaries: {e}");
            }
        }
        None => println!("cargo:warning={library} was not found: copy it beside the binaries"),
    }
}

/// The newest copy steamworks-sys left in the build directory.
fn find(build: &Path, library: &str) -> Option<PathBuf> {
    std::fs::read_dir(build)
        .ok()?
        .flatten()
        .filter(|d| d.file_name().to_string_lossy().starts_with("steamworks-sys-"))
        .map(|d| d.path().join("out").join(library))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .max()
        .map(|(_, p)| p)
}
