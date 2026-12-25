//! `UserGameSettings:GetOptions`, `GetOption` and `SetOption`: the options of
//! the built-in Settings page, for a game's own menu.

use mlua::{Lua, Table, Value};
use renge_core::renge_settings::{self as rs, OptKind, Shown};

use crate::runtime::domains::services::{master_volume, set_ugs};

/// "automatic", a preset's name in small letters, or "custom".
fn quality() -> String {
    if rs::performance_value("quality") == "automatic" {
        return "automatic".into();
    }
    rs::preset().map_or("custom".into(), |n| rs::PRESETS[n].to_lowercase())
}

fn choices<'a>(lua: &Lua, items: impl Iterator<Item = (String, &'a str)>) -> mlua::Result<Table> {
    let list = lua.create_table()?;
    for (value, name) in items {
        let t = lua.create_table()?;
        t.set("Value", value)?;
        t.set("Name", name)?;
        list.push(t)?;
    }
    Ok(list)
}

pub(super) fn all(lua: &Lua) -> mlua::Result<Table> {
    let list = lua.create_table()?;
    let q = rs::opt("quality");
    let t = lua.create_table()?;
    t.set("Key", "quality")?;
    t.set("Name", "Quality")?;
    t.set("Group", "Quality")?;
    t.set("Description", "Automatic changes the quality to keep the game smooth.")?;
    t.set("Value", quality())?;
    let presets = rs::PRESETS.iter().map(|n| (n.to_lowercase(), *n));
    t.set("Choices", choices(lua, std::iter::once(("automatic".to_string(), "Automatic")).chain(presets))?)?;
    t.set("Fixed", rs::overridden_by(q).is_some())?;
    t.set("NeedsRestart", false)?;
    list.push(t)?;
    let t = lua.create_table()?;
    t.set("Key", "volume")?;
    t.set("Name", "Volume")?;
    t.set("Group", "Sound")?;
    t.set("Description", "How loud the whole game is.")?;
    t.set("Value", (master_volume(lua)? * 100.0).round())?;
    t.set("Min", 0)?;
    t.set("Max", 100)?;
    t.set("Suffix", "%")?;
    t.set("Fixed", false)?;
    t.set("NeedsRestart", false)?;
    list.push(t)?;
    let t = lua.create_table()?;
    t.set("Key", "fullscreen")?;
    t.set("Name", "Fullscreen")?;
    t.set("Group", "Display")?;
    t.set("Description", "Fills the whole screen with the game.")?;
    let on = {
        let share = crate::gui::share();
        share.fullscreen_req.unwrap_or(share.fullscreen)
    };
    t.set("Value", if on { "on" } else { "off" })?;
    t.set("Choices", choices(lua, [("off".to_string(), "Off"), ("on".to_string(), "On")].into_iter())?)?;
    t.set("Fixed", false)?;
    t.set("NeedsRestart", false)?;
    list.push(t)?;
    for (group, keys) in rs::PLAYER_OPTIONS {
        for key in keys {
            let o = rs::opt(key);
            let t = lua.create_table()?;
            t.set("Key", *key)?;
            t.set("Name", o.label)?;
            t.set("Group", group)?;
            t.set("Description", o.desc)?;
            t.set("Fixed", rs::overridden_by(o).is_some())?;
            t.set("NeedsRestart", rs::restart_pending(o))?;
            match (o.kind, rs::shown(o)) {
                (OptKind::Choice(items), Shown::Choice(now)) => {
                    t.set("Value", items[now].0)?;
                    t.set("Choices", choices(lua, items.iter().map(|(id, name)| (id.to_string(), *name)))?)?;
                }
                (OptKind::IntRange { min, max, suffix }, Shown::Int(now)) => {
                    t.set("Value", now)?;
                    t.set("Min", min)?;
                    t.set("Max", max)?;
                    t.set("Suffix", suffix)?;
                }
                _ => continue,
            }
            list.push(t)?;
        }
    }
    Ok(list)
}

pub(super) fn set(lua: &Lua, settings: &Value, key: &str, value: &Value) -> mlua::Result<()> {
    let wrong = || mlua::Error::runtime(format!("{key} can't be set to {}", value.to_string().unwrap_or_default()));
    let text = match value {
        Value::String(s) => Some(s.to_string_lossy()),
        _ => None,
    };
    // (whole numbers come as integers)
    let number = || value.as_f64().or_else(|| value.as_i64().map(|n| n as f64)).filter(|n| n.is_finite()).ok_or_else(wrong);
    let settings = || crate::runtime::opt_inst(settings).ok_or_else(|| mlua::Error::runtime("Call SetOption with a colon"));
    if key == "volume" {
        let volume = (number()? / 100.0).clamp(0.0, 1.0);
        return set_ugs(lua, settings()?, "MasterVolume", &Value::Number(volume));
    }
    if key == "fullscreen" {
        let on = match text.as_deref() {
            Some("on") => true,
            Some("off") => false,
            _ => return Err(wrong()),
        };
        return set_ugs(lua, settings()?, "Fullscreen", &Value::Boolean(on));
    }
    if key == "quality" {
        let text = text.ok_or_else(wrong)?;
        if text == "automatic" {
            rs::set_choice("quality", "automatic", "automatic");
        } else {
            rs::set_preset(rs::PRESETS.iter().position(|n| n.to_lowercase() == text).ok_or_else(wrong)?);
        }
        rs::flush();
        return Ok(());
    }
    if !rs::PLAYER_OPTIONS.iter().any(|(_, keys)| keys.contains(&key)) {
        return Err(mlua::Error::runtime(format!("There is no option called {key}")));
    }
    match rs::opt(key).kind {
        OptKind::Choice(items) => {
            let text = text.filter(|t| items.iter().any(|(id, _)| id == t)).ok_or_else(wrong)?;
            rs::set_performance(key, &text);
        }
        OptKind::IntRange { min, max, .. } => {
            rs::set_int(key, (number()?.round().max(0.0) as u64).clamp(min, max));
        }
        _ => return Err(wrong()),
    }
    rs::flush();
    Ok(())
}
