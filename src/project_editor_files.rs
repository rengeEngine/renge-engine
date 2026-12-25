//! What a project folder needs to be written in another editor, Neovim first:
//!
//! - `.nvim.lua` sets up luau-lsp for the folder (Neovim's `exrc`);
//! - `types/engine.d.luau` tells it about the engine's classes and globals
//!   (`assets/luau/`, made from luau-lsp's own, MIT, its notice in the file);
//! - `stylua.toml` formats scripts the way ours are;
//! - `.luaurc` turns strict types on for every script, when the place's own
//!   Scripts and LocalScripts ask for them.
//!
//! See docs/NEOVIM.md.

use std::path::Path;

use rbx_dom_weak::types::Variant;
use renge_core::doc::Document;

const NVIM: &str = include_str!("../assets/luau/nvim.lua");
const STYLUA: &str = include_str!("../assets/luau/stylua.toml");
const TYPES: &[u8] = include_bytes!("../assets/luau/engine.d.luau.gz");
const LUAURC: &str = "{\n\t\"languageMode\": \"strict\"\n}\n";

/// Whether every Script and LocalScript of the place starts strict.
fn strict(doc: &Document) -> bool {
    let mut any = false;
    for i in doc.dom.descendants() {
        if !matches!(i.class.as_str(), "Script" | "LocalScript") {
            continue;
        }
        let Some(Variant::String(s)) = i.properties.get(&rbx_dom_weak::ustr("Source")) else { return false };
        if !s.lines().take_while(|l| l.starts_with("--")).any(|l| l.trim_end() == "--!strict") {
            return false;
        }
        any = true;
    }
    any
}

/// The files, by their path in the project folder.
pub fn files(doc: &Document) -> Vec<(&'static str, Vec<u8>)> {
    let mut types = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(TYPES), &mut types).expect("bundled types");
    let mut out = vec![
        (".nvim.lua", NVIM.as_bytes().to_vec()),
        ("stylua.toml", STYLUA.as_bytes().to_vec()),
        ("types/engine.d.luau", types),
    ];
    if strict(doc) {
        out.push((".luaurc", LUAURC.as_bytes().to_vec()));
    }
    out
}

/// Writes them into `dir`, leaving any that are already there.
pub fn write(doc: &Document, dir: &Path) -> Result<(), String> {
    for (name, bytes) in files(doc) {
        let p = dir.join(name);
        if p.exists() {
            continue;
        }
        let parent = p.parent().unwrap_or(dir);
        std::fs::create_dir_all(parent)
            .and_then(|_| std::fs::write(&p, bytes))
            .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}
