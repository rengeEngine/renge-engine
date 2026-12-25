//! Voice chat as scripts see it: VoiceChatService (Enabled, VoiceRange,
//! ShouldHearCallback) and the AudioDeviceInput every player has while it is
//! on (Muted, Volume, the access list; Active and IsSpeaking are the
//! host's). The voices themselves: [`crate::voice`].
use mlua::{Function, Lua, Value};
use rbx_dom_weak::types::{Enum, Ref, Variant};
use renge_core::doc::{enum_u32, Document};

use crate::runtime::*;
use crate::voice::relay::Hears;

const SERVICE: &str = "VoiceChatService";

/// The studs a voice carries (0: all the way) when the game has voice on.
pub fn offered(d: &Document) -> Option<f32> {
    let service = d.find_child(d.dom.root_ref(), SERVICE)?;
    if !matches!(d.prop(service, "Enabled"), Some(Variant::Bool(true))) {
        return None;
    }
    Some(match d.prop(service, "VoiceRange") {
        Some(Variant::Float32(v)) if v.is_finite() => v.max(0.0),
        _ => renge_core::mech::VOICE_RANGE,
    })
}

/// The Player with this UserId.
pub fn player(d: &Document, user: i64) -> Option<Ref> {
    let players = d.find_child(d.dom.root_ref(), "Players")?;
    let is = |r: &Ref| matches!(d.prop(*r, "UserId"), Some(Variant::Int64(u)) if u == user);
    d.dom.get_by_ref(players)?.children().iter().copied().find(is)
}

/// A player's AudioDeviceInput: the one under them that is theirs.
pub fn device(d: &Document, player: Ref) -> Option<Ref> {
    d.dom.get_by_ref(player)?.children().iter().copied().find(|c| {
        d.class_of(*c).is_some_and(|c| c == "AudioDeviceInput")
            && matches!(d.prop(*c, "Player"), Some(Variant::Ref(p)) if p == player)
    })
}

/// The game muted this player.
pub fn game_muted(d: &Document, device: Ref) -> bool {
    matches!(d.prop(device, "Muted"), Some(Variant::Bool(true)))
}

/// AudioDeviceInput.Volume.
pub fn volume(d: &Document, device: Ref) -> f32 {
    match d.prop(device, "Volume") {
        Some(Variant::Float32(v)) if v.is_finite() => v.clamp(0.0, 3.0),
        _ => 1.0,
    }
}

/// Where a player's voice comes from: their head.
pub fn mouth(d: &Document, player: Ref) -> Option<glam::Vec3> {
    let Some(Variant::Ref(character)) = d.prop(player, "Character") else { return None };
    let parts = d.dom.get_by_ref(character)?.children();
    let named = |n: &&str| parts.iter().copied().find(|c| d.dom.get_by_ref(*c).is_some_and(|i| i.name == **n));
    let part = ["Head", "HumanoidRootPart"].iter().find_map(named)?;
    let Some(Variant::CFrame(c)) = d.prop(part, "CFrame") else { return None };
    let at = glam::Vec3::new(c.position.x, c.position.y, c.position.z);
    at.is_finite().then_some(at)
}

/// Whether a player's voice is on: the game offers it and their microphone
/// is switched on (VoiceChatService:IsVoiceEnabledForUserIdAsync).
pub fn on_for(d: &Document, user: i64) -> bool {
    let device = || device(d, player(d, user)?);
    offered(d).is_some() && device().is_some_and(|v| matches!(d.prop(v, "Active"), Some(Variant::Bool(true))))
}

/// Server: the player's AudioDeviceInput, made when they have none.
pub fn ensure_device(lua: &Lua, player: Ref) -> mlua::Result<Ref> {
    if let Some(v) = device(world(lua)?.d(), player) {
        return Ok(v);
    }
    let v = ext::create_any(lua, "AudioDeviceInput")?;
    store_prop(lua, v, "Player", Variant::Ref(player))?;
    // (an empty list of who may not hear it: everyone may)
    store_prop(lua, v, "AccessType", Variant::Enum(Enum::from_u32(1)))?;
    set_parent(lua, v, player)?;
    Ok(v)
}

/// Whether the device's access list lets this player hear it.
pub fn may_hear(lua: &Lua, device: Ref, user: i64) -> bool {
    let only = world(lua).is_ok_and(|w| enum_u32(w.d().prop(device, "AccessType")) == Some(0));
    super::media::on_access_list(lua, device, user) == only
}

/// VoiceChatService.ShouldHearCallback, with what it takes to call it.
pub struct Rule {
    f: Function,
    ident: u8,
    owner: Option<Ref>,
}

pub fn rule(lua: &Lua) -> Option<Rule> {
    let service = {
        let w = world(lua).ok()?;
        let d = w.d();
        d.find_child(d.dom.root_ref(), SERVICE)?
    };
    let (f, ident, owner) = cache(lua).ok()?.callbacks.get(&(service, "ShouldHearCallback".to_string()))?.clone();
    Some(Rule { f, ident, owner })
}

impl Rule {
    /// false: no. true: wherever they are. nil: as far as a voice carries.
    pub fn ask(&self, lua: &Lua, speaker: Ref, listener: Ref) -> Result<Hears, String> {
        let slot = security::script_slot(lua, self.owner);
        let (id, before) = security::set_current_ctx(lua, self.ident, slot);
        let answer = (|| self.f.call::<Value>((inst_value(lua, speaker)?, inst_value(lua, listener)?)))();
        security::restore_current_ctx(lua, id, before);
        match answer {
            Ok(Value::Nil) => Ok(Hears::Near),
            Ok(Value::Boolean(true)) => Ok(Hears::Anywhere),
            Ok(Value::Boolean(false)) => Ok(Hears::No),
            Ok(v) => Err(format!(
                "VoiceChatService.ShouldHearCallback must return true, false or nil, not a {}",
                v.type_name()
            )),
            Err(e) => Err(format!("VoiceChatService.ShouldHearCallback: {}", error_message(&e))),
        }
    }
}

/// Server: writes Active or IsSpeaking, which scripts can't.
pub fn set_flag(lua: &Lua, device: Ref, name: &str, on: bool) -> mlua::Result<()> {
    store_prop(lua, device, name, Variant::Bool(on))
}
