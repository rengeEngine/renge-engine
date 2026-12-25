use super::*;
use crate::runtime::{RunMode, Runtime, World};
use renge_core::doc::Document;

const ANN: i64 = 22_202;
const BEN: i64 = 555_123;

/// A server with DataStores of its own, kept in memory.
fn server() -> Runtime {
    let rt = Runtime::new().unwrap();
    rt.enter(World::new(Document::new_place(), RunMode::Run));
    rt.bind_globals().unwrap();
    super::super::install_mode(&rt.lua, true).unwrap();
    rt
}

fn run(rt: &Runtime, code: &str) {
    rt.lua.load(format!("local dss = game:GetService('DataStoreService')\n{code}")).exec().unwrap();
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("renge_share_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn progress_goes_from_host_to_host_with_the_player() {
    let dir = folder("hosts");
    let file = dir.join("save.json");
    let play = |host: &Runtime, code: &str| {
        let mut keeper = Keeper::new(ANN, file.clone()).unwrap();
        let (share, newer) = welcome(&host.lua, ANN, &keeper.bring()).unwrap();
        newer.iter().for_each(|n| keeper.take(n));
        run(host, code);
        lock(&share).take(ANN).iter().for_each(|n| keeper.take(n));
        lock(&share).users.clear();
    };
    let (first, second) = (server(), server());
    play(&first, r#"
        dss:GetDataStore("Data_v1"):SetAsync("Player_22202", { coins = 5, tools = { "Rope" }, share = 0.1 })
        dss:GetDataStore("Data_v1"):SetAsync("Player_555123", { coins = 9 })
        dss:GetDataStore("Data_v1"):SetAsync("Round", 3)
        dss:GetDataStore("Byid"):SetAsync("abc", "mine", { 22202 })
        dss:GetDataStore("Byid"):SetAsync("both", "ours", { 22202, 555123 })
        dss:GetOrderedDataStore("Coins"):SetAsync("22202", 5)
    "#);
    play(&second, r#"
        local ds = dss:GetDataStore("Data_v1")
        local v = ds:GetAsync("Player_22202")
        assert(v.coins == 5 and v.tools[1] == "Rope" and v.share == 0.1)
        assert(ds:GetAsync("Player_555123") == nil and ds:GetAsync("Round") == nil, "only their own data")
        assert(dss:GetDataStore("Byid"):GetAsync("abc") == "mine" and dss:GetDataStore("Byid"):GetAsync("both") == nil)
        assert(dss:GetOrderedDataStore("Coins"):GetAsync("22202") == 5)
        ds:UpdateAsync("Player_22202", function(old) old.coins += 20 return old end)
        dss:GetOrderedDataStore("Coins"):IncrementAsync("22202", 20)
        dss:GetDataStore("Byid"):RemoveAsync("abc")
    "#);
    // Back at the first host, which still has what it saved.
    play(&first, r#"
        assert(dss:GetDataStore("Data_v1"):GetAsync("Player_22202").coins == 25)
        assert(dss:GetOrderedDataStore("Coins"):GetAsync("22202") == 25)
        assert(dss:GetDataStore("Byid"):GetAsync("abc") == nil, "removed at the other host")
        assert(dss:GetDataStore("Data_v1"):GetAsync("Round") == 3)
    "#);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_host_gives_back_what_the_player_lost() {
    let host = server();
    run(&host, r#"dss:GetDataStore("Data"):SetAsync("22202", 7)"#);
    let (_, newer) = welcome(&host.lua, ANN, "[]").unwrap();
    let back: Vec<Record> = serde_json::from_str(&newer.unwrap()).unwrap();
    assert_eq!(back.len(), 1);
    assert_eq!(number(back[0].value.as_ref()), 7.0);
}

#[test]
fn a_guest_changes_only_what_is_theirs() {
    let host = server();
    run(&host, r#"
        dss:GetDataStore("Data"):SetAsync("555123", "Ben's")
        dss:GetDataStore("Data"):SetAsync("Config", "the host's")
    "#);
    let later = now_ms() + 1e9;
    let forged = |key: &str, ids: Value| json!({
        "ordered": false, "store": "Data", "key": key, "value": "forged", "updated": later, "ids": ids,
    });
    let brought = json!([
        forged("global/555123", json!([])),
        forged("global/Config", json!([ANN])),
        forged("global/22202", json!([])),
    ]);
    let (share, _) = welcome(&host.lua, ANN, &brought.to_string()).unwrap();
    run(&host, r#"
        local ds = dss:GetDataStore("Data")
        assert(ds:GetAsync("555123") == "Ben's" and ds:GetAsync("Config") == "the host's")
        local v, info = ds:GetAsync("22202")
        assert(v == "forged" and info.UpdatedTime <= DateTime.now().UnixTimestampMillis, "not from the future")
        ds:SetAsync("555123", "more")
    "#);
    assert!(lock(&share).take(ANN).is_none(), "nothing of Ben's goes to Ann");
    assert!(welcome(&host.lua, ANN, "not json").is_err());
    assert!(welcome(&host.lua, 7, "[]").is_err());
}

#[test]
fn a_write_is_later_than_one_from_a_computer_whose_clock_is_ahead() {
    let mut saves = Saves(Map::new());
    let ahead = now_ms() + 3_600_000.0;
    let r = json!({ "ordered": false, "store": "D", "key": "global/22202", "value": 1, "updated": ahead });
    saves.put(&serde_json::from_value(r).unwrap());
    let host = server();
    host.lua.named_registry_value::<Function>(REPLACE).unwrap().call::<()>(saves.text()).unwrap();
    run(&host, r#"
        local ds = dss:GetDataStore("D")
        ds:SetAsync("22202", 2)
        local _, info = ds:GetAsync("22202")
        assert(info.UpdatedTime > DateTime.now().UnixTimestampMillis + 3000000)
    "#);
}

#[test]
fn whoever_played_alone_keeps_it_with_their_steam_account() {
    let dir = folder("adopt");
    assert_eq!(player_in(&dir, None), None);
    let host = server();
    run(&host, r#"
        dss:GetDataStore("PlayerData_v1"):SetAsync("Player_1", { coins = 4 }, { 1 })
        dss:GetDataStore("PlayerData_v1", "v1"):SetAsync("1", true)
        dss:GetDataStore("PlayerData_v1"):SetAsync("Player_10", "someone else")
        dss:GetOrderedDataStore("Top"):SetAsync("1", 4)
    "#);
    let all: String = host.lua.named_registry_value::<Function>(ALL).unwrap().call(()).unwrap();
    super::super::write_whole(&dir.join("save.json"), &all).unwrap();
    assert_eq!(player_in(&dir, Some(ANN)), Some(ANN));
    assert_eq!(player_in(&dir, None), Some(ANN), "without Steam too");
    let saves = Saves::parse(&std::fs::read_to_string(dir.join("save.json")).unwrap()).unwrap();
    let there = server();
    there.lua.named_registry_value::<Function>(REPLACE).unwrap().call::<()>(saves.text()).unwrap();
    run(&there, r#"
        local ds = dss:GetDataStore("PlayerData_v1")
        local v, info = ds:GetAsync("Player_22202")
        assert(v.coins == 4 and info:GetUserIds()[1] == 22202)
        assert(dss:GetDataStore("PlayerData_v1", "v1"):GetAsync("22202") == true)
        assert(ds:GetAsync("Player_10") == "someone else" and ds:GetAsync("Player_222020") == nil)
        local top = dss:GetOrderedDataStore("Top"):GetSortedAsync(false, 10):GetCurrentPage()
        assert(#top == 1 and top[1].key == "22202" and top[1].value == 4)
    "#);
    // Another account on this computer starts with nothing of theirs.
    assert_eq!(player_in(&dir, Some(BEN)), Some(BEN));
    let saves = Saves::parse(&std::fs::read_to_string(dir.join("save.json")).unwrap()).unwrap();
    assert!(saves.of(BEN).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_save_file_is_set_aside() {
    let dir = folder("damaged");
    let file = dir.join("save.json");
    super::super::write_whole(&file, "{ half").unwrap();
    let mut keeper = Keeper::new(ANN, file.clone()).unwrap();
    assert_eq!(keeper.bring(), "[]");
    keeper.take(&json!([{ "ordered": true, "store": "Top", "scope": "global", "key": "22202", "value": 3, "updated": 9 }]).to_string());
    drop(keeper);
    assert_eq!(std::fs::read_to_string(dir.join("save.json.damaged")).unwrap(), "{ half");
    assert_eq!(Keeper::new(ANN, file).unwrap().read().unwrap().of(ANN).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}
