//! A game's own Esc menu: a ScreenGui with the attribute `EscMenu`, shown in
//! place of the built-in one (docs/EXPORT.md). The client finds it among the
//! player's GUIs; its buttons say what to do by their `MenuAction` attribute
//! or their name (gui_input.luau), and the player app does it (game_menu.rs).

use std::sync::atomic::{AtomicU64, Ordering};

use rbx_dom_weak::types::{Ref, Variant};
use renge_core::doc::Document;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EscMenu {
    pub gui: Option<Ref>,
    /// The last thing asked for. The number only grows, whichever client
    /// asks, so nothing is done twice.
    pub asked: u64,
    pub action: String,
}

static ASKED: AtomicU64 = AtomicU64::new(0);

impl EscMenu {
    pub fn ask(&mut self, action: String) {
        self.asked = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        self.action = action;
    }
}

/// The local player's ScreenGui that is the Esc menu.
pub fn find(d: &Document) -> Option<Ref> {
    let players = d.find_child(d.dom.root_ref(), "Players")?;
    let Some(Variant::Ref(player)) = d.prop(players, "LocalPlayer") else { return None };
    let guis = d.find_child(player, "PlayerGui")?;
    let is_menu = |r: &Ref| {
        let Some(i) = d.dom.get_by_ref(*r).filter(|i| i.class == "ScreenGui") else { return false };
        match i.properties.get(&rbx_dom_weak::ustr("Attributes")) {
            Some(Variant::Attributes(a)) => a.get("EscMenu") == Some(&Variant::Bool(true)),
            _ => false,
        }
    };
    d.dom.get_by_ref(guis)?.children().iter().copied().find(is_menu)
}
