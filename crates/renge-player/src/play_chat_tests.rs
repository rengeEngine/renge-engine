//! Text and voice chat between a host and a guest, each a whole game, with
//! the network's own encoding between them.
use super::*;
use rbx_dom_weak::types::{CFrame, Matrix3, Vector3};
use rbx_dom_weak::{ustr, InstanceBuilder};
use renge_engine::voice::{Fake, Meter};
use std::sync::Arc;

struct Room {
    host: Game,
    server: Network,
    guest: Guest,
    game: Game,
    ctx: egui::Context,
    last: std::time::Instant,
}

impl Room {
    fn new(voice: bool) -> Self {
        let mut host = Game::new(None);
        host.keep_game_settings = false;
        let ws = host.doc.workspace().unwrap();
        host.doc.dom.insert(
            ws,
            InstanceBuilder::new("Part")
                .with_name("Floor")
                .with_property("Anchored", true)
                .with_property("Size", Vector3::new(600.0, 2.0, 600.0))
                .with_property("CFrame", CFrame::new(Vector3::new(0.0, -1.0, 0.0), Matrix3::identity())),
        );
        if voice {
            let root = host.doc.dom.root_ref();
            let service = host.doc.find_child(root, "VoiceChatService").unwrap_or_else(|| {
                host.doc.dom.insert(root, InstanceBuilder::new("VoiceChatService"))
            });
            let props = &mut host.doc.dom.get_by_ref_mut(service).unwrap().properties;
            props.insert(ustr("Enabled"), Variant::Bool(true));
        }
        let (server, door) = Network::for_test(true);
        let Network::Guest(guest) = Network::guest(door.join()) else { unreachable!() };
        let mut game = Game::new(None);
        game.keep_game_settings = false;
        let ctx = egui::Context::default();
        let mut room = Self { host, server, guest, game, ctx, last: std::time::Instant::now() };
        room.until("both have a character", |r| {
            r.client("print(game.Players.LocalPlayer.Character.HumanoidRootPart.Name, #game.Players:GetPlayers() == 2)");
            r.host_client("print(game.Players.LocalPlayer.Character.HumanoidRootPart.Name, #game.Players:GetPlayers() == 2)");
            r.heard("HumanoidRootPart true").iter().filter(|n| **n > 0).count() == 2
        });
        room.clear();
        room
    }

    /// A step of both, in step with the clock (the microphone is).
    fn tick(&mut self) {
        let step = std::time::Duration::from_millis(16);
        if let Some(rest) = step.checked_sub(self.last.elapsed()) {
            std::thread::sleep(rest);
        }
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = std::time::Instant::now();
        self.server.tick(&mut self.host, &mut (), &self.ctx, dt, false, true).unwrap();
        self.guest
            .tick_with_keyboard(&mut self.game, &mut (), &PlayKeyboard::unfocused(), dt, true)
            .unwrap();
    }

    fn run(&mut self, seconds: f64) {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < seconds {
            self.tick();
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = std::time::Instant::now();
        while !done(self) {
            assert!(start.elapsed().as_secs() < 60, "waited for: {what}\nhost: {:#?}\nguest: {:#?}", text(&self.host), text(&self.game));
            self.tick();
        }
    }

    fn clear(&mut self) {
        self.host.log.clear();
        self.game.log.clear();
    }

    fn server(&mut self, code: &str) {
        if let Some(e) = self.host.run_luau(Side::Server, code) {
            panic!("server: {e}\n{code}");
        }
    }

    /// Runs on the guest's client (errors only count when it is there).
    fn client(&mut self, code: &str) {
        let _ = self.game.run_luau(Side::Client, code);
    }

    fn host_client(&mut self, code: &str) {
        let _ = self.host.run_luau(Side::Client, code);
    }

    /// How often a line with `what` in it was printed: on the host, on the
    /// guest.
    fn heard(&self, what: &str) -> [usize; 2] {
        [&self.host, &self.game].map(|g| text(g).iter().filter(|l| l.contains(what)).count())
    }

    fn voices(&self) -> [Arc<renge_engine::voice::Client>; 2] {
        [&self.host, &self.game].map(|g| g.play.as_ref().unwrap().own_voice().unwrap())
    }

    /// What each plays over `seconds`.
    fn listen(&mut self, seconds: f64) -> [Vec<Meter>; 2] {
        self.voices().iter().for_each(|v| drop(v.meter()));
        self.run(seconds);
        self.voices().map(|v| v.meter())
    }
}

fn text(g: &Game) -> Vec<String> {
    g.log.iter().map(|l| l.text.clone()).collect()
}

const LISTEN: &str = r#"
local T = game:GetService("TextChatService")
T.MessageReceived:Connect(function(m)
    print(`GOT <{m.Text}> from {m.TextSource and m.TextSource.UserId == game.Players.LocalPlayer.UserId and "me" or m.TextSource and "other" or "system"} in {m.TextChannel.Name} {m.Status.Name}`)
end)"#;

fn say(what: &str) -> String {
    format!(r#"game:GetService("TextChatService").TextChannels.RBXGeneral:SendAsync("{what}")"#)
}

#[test]
fn messages_cross_both_ways_with_the_hosts_word_on_who_wrote_them() {
    let mut r = Room::new(false);
    r.host_client(LISTEN);
    r.client(LISTEN);
    r.host_client(&say("from the host"));
    r.client(&say("from the guest"));
    r.until("both messages on both sides", |r| {
        r.heard("GOT <from the host>") == [1, 1] && r.heard("GOT <from the guest>") == [1, 1]
    });
    assert_eq!(r.heard("<from the host> from me"), [1, 0]);
    assert_eq!(r.heard("<from the guest> from me"), [0, 1]);
    // A message that says it is somebody else's is still its sender's.
    r.clear();
    let mut m = forged(&r, "made up");
    r.guest.link.send(ToHost::Action(vec![wire::GuestAction::Text(m.clone())]), false).unwrap();
    r.until("the made-up message", |r| r.heard("GOT <made up>")[0] == 1);
    assert_eq!(r.heard("<made up> from other"), [1, 0]);
    // One that is far too long goes nowhere, and nobody is thrown out.
    m.raw_text = "x".repeat(200_000);
    r.guest.link.send(ToHost::Action(vec![wire::GuestAction::Text(m)]), false).unwrap();
    r.client(&say("still here"));
    r.until("the next message", |r| r.heard("GOT <still here>") == [1, 1]);
    assert_eq!(r.heard("xxxxx"), [0, 0]);
}

/// A message as a changed client could send it.
fn forged(r: &Room, text: &str) -> renge_engine::runtime::domains::players_chat::Outgoing {
    let s = r.game.play.as_ref().unwrap();
    let doc = if s.showing == Side::Client { &r.game.doc } else { s.other_doc.as_ref().unwrap() };
    let channel = doc.dom.descendants().find(|i| i.name == "RBXGeneral").unwrap().referent();
    renge_engine::runtime::domains::players_chat::Outgoing {
        kind: "msg".into(),
        channel: s.map.c2s.get(&channel).copied(),
        raw_text: text.into(),
        metadata: String::new(),
        id: "made-up".into(),
        target_uid: user(&r.host),
    }
}

#[test]
fn a_flood_stops_at_the_host() {
    let mut r = Room::new(false);
    r.host_client(LISTEN);
    r.client(LISTEN);
    r.client(
        r#"for i = 1, 40 do
            task.spawn(function()
                game:GetService("TextChatService").TextChannels.RBXGeneral:SendAsync("flood")
            end)
        end"#,
    );
    r.until("some of it", |r| r.heard("GOT <flood>")[0] > 0);
    r.run(1.5);
    let got = r.heard("GOT <flood>")[0];
    assert!((5..=12).contains(&got), "{got} of 40");
}

#[test]
fn a_channel_is_for_its_members_and_a_mute_silences_a_player() {
    let mut r = Room::new(false);
    r.host_client(LISTEN);
    r.client(LISTEN);
    r.server(
        r#"local T = game:GetService("TextChatService")
        local c = Instance.new("TextChannel")
        c.Name = "Hosts"
        c.Parent = T.TextChannels
        for _, p in game.Players:GetPlayers() do
            if p.Name == "Player1" then c:AddUserAsync(p.UserId) end
        end"#,
    );
    r.run(0.5);
    let to = |what: &str| {
        format!(r#"local c = game:GetService("TextChatService").TextChannels:FindFirstChild("Hosts") if c then c:SendAsync("{what}") end"#)
    };
    r.host_client(&to("members only"));
    r.client(&to("let me in"));
    r.until("the member's message", |r| r.heard("GOT <members only>")[0] == 1);
    r.run(0.5);
    assert_eq!(r.heard("GOT <members only>"), [1, 0]);
    assert_eq!(r.heard("GOT <let me in> from other"), [0, 0]);
    // The guest mutes the host.
    let host = user(&r.host);
    r.voices()[1].set_muted(host, true);
    r.host_client(&say("quiet"));
    r.client(&say("loud"));
    r.until("the guest's message", |r| r.heard("GOT <loud>") == [1, 1]);
    r.run(0.3);
    assert_eq!(r.heard("GOT <quiet>"), [1, 0]);
}

fn user(g: &Game) -> i64 {
    let s = g.play.as_ref().unwrap();
    let doc = s.other_doc.as_ref().filter(|_| s.showing == Side::Server).unwrap_or(&g.doc);
    let players = doc.find_child(doc.dom.root_ref(), "Players").unwrap();
    let Some(Variant::Ref(me)) = doc.prop(players, "LocalPlayer") else { panic!("no LocalPlayer") };
    let Some(Variant::Int64(id)) = doc.prop(me, "UserId") else { panic!("no UserId") };
    id
}

/// Puts the two characters `studs` apart.
fn apart(r: &mut Room, studs: f32) {
    r.server(&format!(
        r#"for _, p in game.Players:GetPlayers() do
            local root = p.Character.HumanoidRootPart
            root.Anchored = true
            root.CFrame = CFrame.new(p.Name == "Player1" and 0 or {studs}, 5, 0)
        end"#
    ));
    r.run(0.6);
}

#[test]
fn a_guest_is_heard_by_the_host_until_something_stops_it() {
    let mut r = Room::new(true);
    let [host, guest] = r.voices();
    guest.use_fake(Fake::Tone(440.0));
    apart(&mut r, 6.0);
    // The game has voice; nobody switched a microphone on.
    r.run(0.4);
    assert!(guest.view().offered && !guest.view().live && host.meter().is_empty());
    guest.set_on(true);
    r.until("the host hears the guest", |_| !host.view().speaking.is_empty());
    let id = user(&r.game);
    assert_eq!(host.view().speaking, [id]);
    let near = r.listen(1.5);
    assert_eq!(near[0].len(), 1, "{near:?}");
    assert_eq!(near[0][0].user, id);
    assert!((near[0][0].pitch - 440.0).abs() < 25.0, "{near:?}");
    let loud = |m: &Meter| (m.left * m.left + m.right * m.right).sqrt();
    let level = loud(&near[0][0]);
    assert!((0.2..0.34).contains(&level), "{near:?}");
    assert!(near[1].is_empty(), "nobody hears themselves: {near:?}");
    // The host set who is talking, for scripts to see.
    r.server(
        r#"for _, p in game.Players:GetPlayers() do
            local d = p:FindFirstChildOfClass("AudioDeviceInput")
            print("VOICE", p.Name, d.Active, d.IsSpeaking, d.Player == p)
        end"#,
    );
    assert_eq!(r.heard("VOICE Player1 false false true")[0], 1, "{:#?}", text(&r.host));
    assert_eq!(r.heard("true true true")[0], 1, "{:#?}", text(&r.host));
    // Farther away: quieter. Out of range: nothing.
    apart(&mut r, 45.0);
    let far = r.listen(1.0);
    let share = loud(&far[0][0]) / level;
    assert!((0.12..0.4).contains(&share), "{share} {far:?}");
    apart(&mut r, 120.0);
    assert!(r.listen(0.8)[0].is_empty());
    // The game's rule: a radio carries anywhere, and "no" is no.
    r.server(r#"game:GetService("VoiceChatService").ShouldHearCallback = function(speaker, listener)
        print("RULE", speaker.Name ~= listener.Name)
        return true
    end"#);
    r.run(0.6);
    let radio = r.listen(1.0);
    assert!((loud(&radio[0][0]) / level - 1.0).abs() < 0.15, "{radio:?}");
    assert!(r.heard("RULE true")[0] > 0);
    r.server(r#"game:GetService("VoiceChatService").ShouldHearCallback = function() return false end"#);
    r.run(0.6);
    assert!(r.listen(0.8)[0].is_empty());
    // A rule that fails lets nobody hear, and says so once.
    r.clear();
    r.server(r#"game:GetService("VoiceChatService").ShouldHearCallback = function() error("oops") end"#);
    r.run(0.6);
    assert!(r.listen(0.8)[0].is_empty());
    assert_eq!(r.heard("ShouldHearCallback")[0], 1, "{:#?}", text(&r.host));
    r.server(r#"game:GetService("VoiceChatService").ShouldHearCallback = nil"#);
    apart(&mut r, 6.0);
    assert!(!r.listen(0.8)[0].is_empty());
    // The game mutes the guest.
    let muted = |on: bool| {
        format!(
            r#"for _, p in game.Players:GetPlayers() do
                if p.Name ~= "Player1" then p:FindFirstChildOfClass("AudioDeviceInput").Muted = {on} end
            end"#
        )
    };
    r.server(&muted(true));
    r.run(0.6);
    assert!(r.listen(0.8)[0].is_empty());
    assert!(guest.live(), "their own switch is theirs");
    r.server(&muted(false));
    r.run(0.6);
    assert!(!r.listen(0.8)[0].is_empty());
    // The host's player mutes them.
    host.set_muted(id, true);
    r.run(0.6);
    assert!(r.listen(0.8)[0].is_empty());
    host.set_muted(id, false);
    r.run(0.6);
    assert!(!r.listen(0.8)[0].is_empty());
    // The game switches voice off: the microphone closes and stays closed.
    r.server(r#"game:GetService("VoiceChatService").Enabled = false"#);
    r.until("the microphone closes", |_| !guest.live());
    r.server(r#"game:GetService("VoiceChatService").Enabled = true"#);
    r.run(0.6);
    assert!(!guest.view().on && !guest.live() && r.listen(0.5)[0].is_empty());
}

#[test]
fn a_guest_hears_the_host_and_mutes_them_at_the_source() {
    let mut r = Room::new(true);
    let [host, guest] = r.voices();
    host.use_fake(Fake::Tone(700.0));
    apart(&mut r, 6.0);
    host.set_on(true);
    r.until("the guest hears the host", |_| !guest.view().speaking.is_empty());
    let id = user(&r.host);
    let got = r.listen(1.5);
    assert_eq!((got[1][0].user, got[0].len()), (id, 0), "{got:?}");
    assert!((got[1][0].pitch - 700.0).abs() < 35.0, "{got:?}");
    // A mute reaches the host, which then sends nothing.
    guest.set_muted(id, true);
    r.run(0.6);
    assert!(r.listen(0.6)[1].is_empty());
    let told = r.host.play.as_ref().unwrap().game.voice_told.clone();
    assert!(told.1.is_empty(), "(the host's own state is not sent)");
    // The access list and the volume are the game's.
    guest.set_muted(id, false);
    r.server(
        r#"for _, p in game.Players:GetPlayers() do
            if p.Name == "Player1" then
                p:FindFirstChildOfClass("AudioDeviceInput").Volume = 0.5
            end
        end"#,
    );
    r.run(0.6);
    let half = r.listen(1.0);
    assert!((half[1][0].left / got[1][0].left - 0.5).abs() < 0.12, "{half:?} {got:?}");
    r.server(
        r#"local all = {}
        for _, p in game.Players:GetPlayers() do table.insert(all, p.UserId) end
        for _, p in game.Players:GetPlayers() do
            p:FindFirstChildOfClass("AudioDeviceInput"):SetUserIdAccessList(all)
        end"#,
    );
    r.run(0.6);
    assert!(r.listen(0.6)[1].is_empty(), "the list says who may not hear");
}

#[test]
fn a_wire_takes_a_voice_into_the_games_own_audio() {
    let mut r = Room::new(true);
    let [host, guest] = r.voices();
    guest.use_fake(Fake::Tone(440.0));
    apart(&mut r, 6.0);
    guest.set_on(true);
    r.until("the host hears the guest", |_| !host.view().speaking.is_empty());
    let id = user(&r.game);
    assert!(!host.wired(id));
    r.host_client(
        r#"for _, p in game.Players:GetPlayers() do
            if p == game.Players.LocalPlayer then continue end
            local meter = Instance.new("AudioAnalyzer")
            meter.Name = "VoiceMeter"
            local wire = Instance.new("Wire")
            wire.SourceInstance = p:FindFirstChildOfClass("AudioDeviceInput")
            wire.TargetInstance = meter
            wire.Parent = meter
            meter.Parent = workspace
        end"#,
    );
    r.until("the wire carries the voice", |r| {
        r.host_client("print('LEVEL', workspace.VoiceMeter.RmsLevel > 0.05)");
        r.heard("LEVEL true")[0] > 0
    });
    assert!(host.wired(id));
    r.host_client("workspace.VoiceMeter:Destroy()");
    r.until("it plays as usual again", |_| !host.wired(id));
    assert!(!r.listen(0.8)[0].is_empty());
}

#[test]
fn packets_a_guest_makes_up_harm_nobody() {
    let mut r = Room::new(true);
    let [host, _] = r.voices();
    apart(&mut r, 6.0);
    let packet = |n: usize| renge_engine::voice::Packet { seq: n as u16, data: vec![n as u8; 164] };
    // Far more than anyone can say, without a microphone and in any order.
    for k in 0..300usize {
        r.guest.link.send(ToHost::Voice((0..50).map(|n| packet(k * n)).collect()), false).unwrap();
    }
    r.guest.link.send(ToHost::VoiceState(true, (0..100_000).collect()), false).unwrap();
    r.run(1.0);
    let s = r.host.play.as_ref().unwrap();
    assert_eq!(s.client_count, 2, "still here");
    assert!(host.meter().iter().all(|m| m.left.is_finite()));
    // One that isn't the size of a packet can't be read: that guest leaves,
    // and the game goes on.
    let short = renge_engine::voice::Packet { seq: 0, data: vec![1; 3] };
    r.guest.link.send(ToHost::Voice(vec![short]), false).unwrap();
    for _ in 0..60 {
        r.server.tick(&mut r.host, &mut (), &r.ctx, 1.0 / 60.0, false, true).unwrap();
    }
    assert_eq!(r.host.play.as_ref().unwrap().client_count, 1);
}
