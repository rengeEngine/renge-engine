//! Saved data that follows its player. The host's computer runs the game, so
//! DataStores are kept there. Someone who joins brings the data that is theirs
//! from their own save file ([`Keeper::bring`]), the host takes over what is
//! newer ([`welcome`]), and whatever the game saves of theirs while they play
//! goes back to their file at once.
//!
//! Data is a player's when their UserId is in its key, scope or store name, or
//! is the only user ID given to SetAsync.
use mlua::{Function, Lua};
use renge_core::mech::{SAVES_MAX_BYTES, SAVES_MIN_USER, SAVES_WRITE_EVERY_MS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The UserId of someone playing alone who was never signed in to Steam.
pub const NOBODY: i64 = 1;

/// The latest of one key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    ordered: bool,
    store: String,
    #[serde(default)]
    name: String,
    /// An ordered store's; a standard one's is in its key.
    #[serde(default)]
    scope: String,
    key: String,
    #[serde(default)]
    version: String,
    /// None: it was removed.
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    created: f64,
    updated: f64,
    #[serde(default)]
    ids: Value,
    #[serde(default)]
    metadata: Value,
}

/// Whether `user` is one of the whole numbers in `text`.
fn mentions(text: &str, user: i64) -> bool {
    let user = user.to_string();
    text.split(|c: char| !c.is_ascii_digit()).any(|n| n == user)
}

/// `text` with [`NOBODY`]'s number replaced; not one that ends a word, as in
/// "v1", unless `words`.
fn renamed(text: &str, to: i64, words: bool) -> String {
    let (from, to) = (NOBODY.to_string(), to.to_string());
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let digit = rest.starts_with(|c: char| c.is_ascii_digit());
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let word = !words && out.ends_with(char::is_alphabetic);
        out.push_str(if rest[..end] == from && !word { &to } else { &rest[..end] });
        rest = &rest[end..];
    }
    out
}

impl Record {
    fn names(&self, user: i64) -> bool {
        [&self.store, &self.scope, &self.key].into_iter().any(|t| mentions(t, user))
    }

    fn ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.ids.as_array().into_iter().flatten().filter_map(|v| v.as_f64()).map(|v| v as i64)
    }

    fn belongs(&self, user: i64) -> bool {
        let ids = || self.ids().next().is_some() && self.ids().all(|id| id == user);
        user >= SAVES_MIN_USER && (self.names(user) || ids())
    }

    fn same_key(&self, other: &Self) -> bool {
        (self.ordered, &self.store, &self.scope, &self.key) == (other.ordered, &other.store, &other.scope, &other.key)
    }
}

/// The object under `key`. (An empty Luau table is written as `[]`.)
fn object<'a>(of: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let v = of.entry(key).or_insert(Value::Null);
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut().expect("an object")
}

fn members(v: Option<&Value>) -> impl Iterator<Item = (&String, &Value)> {
    v.and_then(Value::as_object).into_iter().flatten()
}

fn number(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

/// Everything in a save file, as data_local.rs lays it out.
struct Saves(Map<String, Value>);

impl Saves {
    fn parse(text: &str) -> Option<Self> {
        match serde_json::from_str(text) {
            Ok(Value::Object(all)) => Some(Self(all)),
            _ => None,
        }
    }

    fn text(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_default()
    }

    /// The latest of every key, removed ones included.
    fn records(&self) -> Vec<Record> {
        let mut out = Vec::new();
        for (store, s) in members(self.0.get("standard")) {
            for (key, entry) in members(s.get("keys")) {
                let Some(versions) = entry.get("versions").and_then(Value::as_array) else { continue };
                let current = number(entry.get("current")) as usize;
                let Some(v) = (if current > 0 { versions.get(current - 1) } else { versions.last() }) else { continue };
                out.push(Record {
                    ordered: false,
                    store: store.clone(),
                    name: s.get("name").and_then(Value::as_str).unwrap_or(store).to_string(),
                    scope: String::new(),
                    key: key.clone(),
                    version: v.get("version").and_then(Value::as_str).unwrap_or_default().to_string(),
                    value: v.get("value").filter(|v| current > 0 && !v.is_null()).cloned(),
                    created: number(v.get("created")),
                    updated: number(v.get("updated")),
                    ids: v.get("was").or(v.get("ids")).cloned().unwrap_or_default(),
                    metadata: v.get("metadata").cloned().unwrap_or_default(),
                });
            }
        }
        let times = self.0.get("ordered_at");
        let ordered = |store: &str, scope: &str, key: &str, value: Option<Value>, updated: f64| Record {
            ordered: true,
            store: store.to_string(),
            name: store.to_string(),
            scope: scope.to_string(),
            key: key.to_string(),
            version: String::new(),
            value,
            created: 0.0,
            updated,
            ids: Value::Null,
            metadata: Value::Null,
        };
        for (store, scopes) in members(self.0.get("ordered")) {
            for (scope, keys) in members(Some(scopes)) {
                for (key, value) in members(Some(keys)) {
                    let at = times.and_then(|t| t.get(store)?.get(scope)?.get(key));
                    out.push(ordered(store, scope, key, Some(value.clone()), number(at)));
                }
            }
        }
        for (store, scopes) in members(times) {
            for (scope, keys) in members(Some(scopes)) {
                for (key, at) in members(Some(keys)) {
                    let there = self.0.get("ordered").and_then(|o| o.get(store)?.get(scope)?.get(key));
                    if there.is_none() {
                        out.push(ordered(store, scope, key, None, number(Some(at))));
                    }
                }
            }
        }
        out
    }

    fn of(&self, user: i64) -> Vec<Record> {
        self.records().into_iter().filter(|r| r.belongs(user)).collect()
    }

    /// Makes `r` the latest of its key. The versions before it stay.
    fn put(&mut self, r: &Record) {
        if r.ordered {
            let values = object(object(object(&mut self.0, "ordered"), &r.store), &r.scope);
            match &r.value {
                Some(v) => values.insert(r.key.clone(), v.clone()),
                None => values.remove(&r.key),
            };
            object(object(object(&mut self.0, "ordered_at"), &r.store), &r.scope).insert(r.key.clone(), json!(r.updated));
            return;
        }
        let store = object(object(&mut self.0, "standard"), &r.store);
        store.entry("name").or_insert_with(|| json!(r.name));
        store.entry("created").or_insert_with(|| json!(r.updated));
        if number(store.get("updated")) < r.updated {
            store.insert("updated".into(), json!(r.updated));
        }
        let entry = object(object(store, "keys"), &r.key);
        entry.entry("created").or_insert_with(|| json!(r.created));
        if !entry.get("versions").is_some_and(Value::is_array) {
            entry.insert("versions".into(), json!([]));
        }
        let versions = entry.get_mut("versions").and_then(Value::as_array_mut).expect("an array");
        let mut version = json!({
            "version": r.version, "created": r.created, "updated": r.updated,
            "ids": r.ids, "metadata": r.metadata, "deleted": r.value.is_none(),
        });
        for list in ["ids", "metadata"] {
            if version[list].is_null() {
                version[list] = json!([]);
            }
        }
        match &r.value {
            Some(v) => version["value"] = v.clone(),
            None => version["was"] = std::mem::replace(&mut version["ids"], json!([])),
        }
        versions.push(version);
        let count = versions.len();
        if r.value.is_some() {
            entry.insert("current".into(), json!(count));
        } else {
            entry.remove("current");
        }
    }

    /// Takes over what `user` brought where it is newer than what is here.
    /// Returns what is newer here, and whether anything was taken.
    fn merge(&mut self, user: i64, brought: Vec<Record>, now: f64) -> (Vec<Record>, bool) {
        let here = self.records();
        let mut newer: Vec<Record> = here.iter().filter(|r| r.belongs(user)).cloned().collect();
        let mut taken = false;
        for mut r in brought.into_iter().filter(|r| r.belongs(user) && r.updated.is_finite()) {
            // (their clock may be ahead)
            r.updated = r.updated.min(now);
            match here.iter().find(|h| h.same_key(&r)) {
                Some(h) if !h.belongs(user) || h.updated > r.updated => continue,
                Some(h) if h.updated == r.updated && h.value == r.value => {}
                None if r.value.is_none() => {}
                _ => {
                    self.put(&r);
                    taken = true;
                }
            }
            newer.retain(|n| !n.same_key(&r));
        }
        (newer, taken)
    }

    /// Gives `user` the data of the player without an account, unless they
    /// have some there. The old key stays too, as its number may have meant
    /// something else, but nobody is twice in a leaderboard.
    fn adopt(&mut self, user: i64) -> bool {
        let here = self.records();
        let mut any = false;
        for r in here.iter().filter(|r| r.value.is_some()) {
            let mut new = r.clone();
            let (scope, key) = r.key.split_once('/').filter(|_| !r.ordered).unwrap_or((&r.scope, &r.key));
            let (scope, key) = (renamed(scope, user, false), renamed(key, user, true));
            if r.ordered {
                (new.scope, new.key) = (scope, key);
            } else {
                new.key = format!("{scope}/{key}");
            }
            if let Some(ids) = new.ids.as_array_mut() {
                ids.iter_mut().filter(|v| v.as_f64() == Some(NOBODY as f64)).for_each(|v| *v = json!(user));
            }
            if new == *r || !r.same_key(&new) && here.iter().any(|h| h.same_key(&new)) {
                continue;
            }
            if r.ordered && r.key == NOBODY.to_string() {
                self.put(&Record { value: None, ..r.clone() });
            }
            self.put(&new);
            any = true;
        }
        any
    }
}

/// `records` as text, the newest first, as many as one player may bring.
fn pack(mut records: Vec<Record>) -> String {
    records.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    let mut out = String::from("[");
    for text in records.iter().filter_map(|r| serde_json::to_string(r).ok()) {
        if out.len() + text.len() + 2 > SAVES_MAX_BYTES {
            continue;
        }
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(&text);
    }
    out.push(']');
    out
}

/// What the game saved for the players whose data goes back to them.
#[derive(Default)]
pub struct Share {
    pub users: Vec<i64>,
    out: Vec<(i64, Record)>,
}

pub type Shared = Arc<Mutex<Share>>;

pub fn lock(share: &Shared) -> MutexGuard<'_, Share> {
    share.lock().unwrap_or_else(|e| e.into_inner())
}

impl Share {
    /// What was saved of `user`'s since the last time, if anything.
    pub fn take(&mut self, user: i64) -> Option<String> {
        let records: Vec<Record> = self.out.extract_if(.., |(u, _)| *u == user).map(|(_, r)| r).collect();
        // (in the order they were saved)
        (!records.is_empty()).then(|| serde_json::to_string(&records).unwrap_or_default())
    }
}

/// The functions data_local.rs asks whether anyone's data is shared, and
/// tells what it wrote.
pub(super) fn install(lua: &Lua) -> mlua::Result<(Function, Function)> {
    let shared = Shared::default();
    lua.set_app_data(shared.clone());
    let to = shared.clone();
    let sharing = lua.create_function(move |_, ()| Ok(!lock(&shared).users.is_empty()))?;
    let share = lua.create_function(move |_, text: mlua::LuaString| {
        let Ok(r) = serde_json::from_slice::<Record>(&text.as_bytes()) else { return Ok(()) };
        let mut share = lock(&to);
        let owners: Vec<i64> = share.users.iter().copied().filter(|&u| r.belongs(u)).collect();
        share.out.extend(owners.into_iter().map(|u| (u, r.clone())));
        Ok(())
    })?;
    Ok((sharing, share))
}

const ALL: &str = "renge_saves_all";
const REPLACE: &str = "renge_saves_replace";

pub(super) fn bind(lua: &Lua, all: Function, replace: Function) -> mlua::Result<()> {
    lua.set_named_registry_value(ALL, all)?;
    lua.set_named_registry_value(REPLACE, replace)
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// Host: `user` is about to join with `brought`. From here on their data goes
/// to the returned [`Share`]. Also returns what they don't have yet.
pub fn welcome(lua: &Lua, user: i64, brought: &str) -> Result<(Shared, Option<String>), String> {
    let e = |e: mlua::Error| e.to_string();
    let shared = lua.app_data_ref::<Shared>().ok_or("no DataStores here")?.clone();
    if user < SAVES_MIN_USER {
        return Err("no UserId of their own".into());
    }
    let brought: Vec<Record> = serde_json::from_str(brought).map_err(|e| e.to_string())?;
    let all: String = lua.named_registry_value::<Function>(ALL).and_then(|f| f.call(())).map_err(e)?;
    let mut saves = Saves::parse(&all).ok_or("the save file can't be read")?;
    let (newer, taken) = saves.merge(user, brought, now_ms());
    if taken {
        lua.named_registry_value::<Function>(REPLACE).and_then(|f| f.call::<()>(saves.text())).map_err(e)?;
    }
    let mut share = lock(&shared);
    share.out.retain(|(u, _)| *u != user);
    if !share.users.contains(&user) {
        share.users.push(user);
    }
    drop(share);
    Ok((shared, (!newer.is_empty()).then(|| pack(newer))))
}

/// A guest's own save file, while someone else's computer runs the game.
pub struct Keeper {
    user: i64,
    file: PathBuf,
    waiting: Vec<Record>,
    since: Instant,
}

impl Keeper {
    /// This exported game's. None in the editor, where data belongs to the
    /// place being worked on.
    pub fn of_game(user: i64) -> Option<Self> {
        renge_core::paths::game()?;
        Self::new(user, super::saves_dir().join(super::GAME_SAVE))
    }

    pub fn new(user: i64, file: PathBuf) -> Option<Self> {
        (user >= SAVES_MIN_USER).then(|| Self { user, file, waiting: Vec::new(), since: Instant::now() })
    }

    /// An unreadable file is None, a missing one is empty.
    fn read(&self) -> Option<Saves> {
        match std::fs::read_to_string(&self.file) {
            Ok(text) => Saves::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Saves(Map::new())),
            Err(_) => None,
        }
    }

    /// What the player takes to the host.
    pub fn bring(&self) -> String {
        pack(self.read().map(|s| s.of(self.user)).unwrap_or_default())
    }

    /// Something the host sent.
    pub fn take(&mut self, records: &str) {
        let Ok(records) = serde_json::from_str::<Vec<Record>>(records) else { return };
        if self.waiting.is_empty() {
            self.since = Instant::now();
        }
        self.waiting.extend(records.into_iter().filter(|r| r.belongs(self.user)));
    }

    /// Writes what came, once in a while.
    pub fn tick(&mut self) {
        if !self.waiting.is_empty() && self.since.elapsed() >= Duration::from_millis(SAVES_WRITE_EVERY_MS) {
            self.write();
        }
    }

    fn write(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        if waiting.is_empty() {
            return;
        }
        // (a damaged file is set aside, not written over)
        let mut saves = self.read().unwrap_or_else(|| {
            let _ = std::fs::rename(&self.file, self.file.with_extension("json.damaged"));
            Saves(Map::new())
        });
        waiting.iter().for_each(|r| saves.put(r));
        if super::write_whole(&self.file, &saves.text()).is_err() {
            // (the disk is full, or busy: again later)
            self.waiting = waiting;
            self.since = Instant::now();
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.write();
    }
}

/// The UserId of whoever plays this exported game: `steam`'s, or the one who
/// played last when Steam isn't running, so their data is theirs either way.
pub fn player(steam: Option<i64>) -> Option<i64> {
    renge_core::paths::game()?;
    player_in(&super::saves_dir(), steam)
}

fn player_in(dir: &std::path::Path, steam: Option<i64>) -> Option<i64> {
    let file = dir.join("player.json");
    let last = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("user_id")?.as_i64());
    let Some(user) = steam.filter(|&u| u >= SAVES_MIN_USER) else { return last };
    if last.is_none() {
        let save = dir.join(super::GAME_SAVE);
        if let Some(mut saves) = std::fs::read_to_string(&save).ok().and_then(|t| Saves::parse(&t)) {
            if saves.adopt(user) && super::write_whole(&save, &saves.text()).is_err() {
                // (tried again next time)
                return Some(user);
            }
        }
    }
    if last != Some(user) {
        let _ = super::write_whole(&file, &json!({ "user_id": user }).to_string());
    }
    Some(user)
}

#[cfg(test)]
#[path = "data_share_tests.rs"]
mod tests;
