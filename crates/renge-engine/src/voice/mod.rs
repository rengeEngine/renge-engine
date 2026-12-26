//! Voice chat: what one player's side of it needs (the microphone, the
//! codec, playing the others) and what the host decides. The network and the
//! DataModel are play_voice.rs's part, in renge-player.
//!
//! The microphone opens in one place, [`Client::step`], and only while the
//! game has voice on and this player switched it on; every session starts
//! with it off. Nothing here writes sound anywhere but to the network and
//! the speakers.
use renge_core::game_settings::VoiceSettings;
use renge_core::mech::*;
use renge_core::time::Instant;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

pub mod codec;
mod gate;
pub mod mic;
mod out;
pub mod relay;
mod speaker;
mod up;

pub use mic::Fake;
pub use out::Out;
pub use speaker::Meter;

pub type Frame = [f32; VOICE_FRAME];
const SILENCE: Frame = [0.0; VOICE_FRAME];
/// This player in [`State::spoke`] (no UserId).
const ME: i64 = i64::MIN;

/// 20 ms of a player's voice on the way to the host. Who speaks is not in
/// it: the host knows that from the connection.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Packet {
    pub seq: u16,
    #[serde(with = "bytes")]
    pub data: Vec<u8>,
}

/// 20 ms of a voice on the way from the host to one listener.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Heard {
    /// The speaker's UserId, by the host's word.
    pub user: i64,
    /// Where they are; None: heard the same wherever they are.
    pub at: Option<[f32; 3]>,
    pub voice: Packet,
}

/// Bytes as bytes, not as a list of numbers.
mod bytes {
    pub fn serialize<S: serde::Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("sound")
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                if v.len() != super::codec::PACKET {
                    return Err(E::invalid_length(v.len(), &self));
                }
                Ok(v.to_vec())
            }
        }
        d.deserialize_bytes(Visit)
    }
}

/// Whom this client hears and how loud, for the thread that plays sound.
#[derive(Default)]
struct Sound {
    speakers: HashMap<i64, speaker::Speaker>,
}

/// How a speaker is heard right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub right: f32,
}

#[derive(Default)]
struct State {
    /// The game has voice on.
    offered: bool,
    /// This player switched the microphone on.
    on: bool,
    settings: VoiceSettings,
    /// When the push-to-talk key was last seen held.
    key_held: Option<Instant>,
    muted: BTreeSet<i64>,
    fake: Option<Fake>,
    mic: Option<mic::Mic>,
    /// The device `mic` was opened for.
    opened: Option<String>,
    message: Option<String>,
    gate: gate::Gate,
    encoder: codec::Encoder,
    seq: u16,
    out: VecDeque<Packet>,
    /// When each player, this one too, was last heard to speak.
    spoke: HashMap<i64, f64>,
    /// Where the host last said a speaker is.
    at: HashMap<i64, Option<[f32; 3]>>,
    now: f64,
    /// Sound not yet pulled when no device pulls it.
    owed: f64,
}

/// One player's side of voice chat. The game's thread, the menu and the
/// thread that plays sound share it.
#[derive(Default)]
pub struct Client {
    state: Mutex<State>,
    sound: Mutex<Sound>,
    devices: Mutex<Devices>,
}

#[derive(Default)]
struct Devices {
    names: Vec<String>,
    asked: Option<Instant>,
}

/// What the menu and the marks on screen show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub offered: bool,
    pub on: bool,
    /// The microphone is open.
    pub live: bool,
    /// This player is heard right now.
    pub talking: bool,
    pub settings: VoiceSettings,
    pub key_down: bool,
    pub message: Option<String>,
    /// The others speaking now.
    pub speaking: Vec<i64>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("voice::Client")
    }
}

impl Client {
    // ---- What the player chooses ----

    /// Switches the microphone on or off. It never comes on where the game
    /// has no voice chat.
    pub fn set_on(&self, on: bool) {
        let mut s = lock(&self.state);
        s.on = on && s.offered;
        s.message = None;
        if !s.on {
            s.close();
        }
    }

    pub fn settings(&self) -> VoiceSettings {
        lock(&self.state).settings.clone()
    }

    pub fn set_settings(&self, mut new: VoiceSettings) {
        new.volume = if new.volume.is_finite() { new.volume.clamp(0.0, 2.0) } else { 1.0 };
        let mut s = lock(&self.state);
        if s.settings.microphone != new.microphone {
            s.message = None;
        }
        s.settings = new;
    }

    /// The push-to-talk key is held.
    ///
    /// Told again and again while it is held: a view that is no longer drawn
    /// lets go of it.
    pub fn set_key_down(&self, down: bool) {
        lock(&self.state).key_held = down.then(Instant::now);
    }

    /// The player has read the message.
    pub fn clear_message(&self) {
        lock(&self.state).message = None;
    }

    /// Neither reads nor hears this player any more.
    pub fn set_muted(&self, user: i64, muted: bool) {
        let mut s = lock(&self.state);
        if !muted {
            s.muted.remove(&user);
        } else if s.muted.len() < VOICE_MUTED_MAX {
            s.muted.insert(user);
        }
    }

    pub fn is_muted(&self, user: i64) -> bool {
        lock(&self.state).muted.contains(&user)
    }

    pub fn muted(&self) -> Vec<i64> {
        lock(&self.state).muted.iter().copied().collect()
    }

    /// Uses `fake` in place of a microphone, whatever RENGE_FAKE_MIC says.
    pub fn use_fake(&self, fake: Fake) {
        lock(&self.state).fake = Some(fake);
    }

    pub fn view(&self) -> View {
        let s = lock(&self.state);
        let recent = |at: &f64| s.now - at < VOICE_SPEAKING_S;
        let mut speaking: Vec<i64> =
            s.spoke.iter().filter(|(id, at)| **id != ME && recent(at)).map(|(id, _)| *id).collect();
        speaking.sort_unstable();
        View {
            offered: s.offered,
            on: s.on,
            live: s.mic.as_ref().is_some_and(mic::Mic::live),
            talking: s.spoke.get(&ME).is_some_and(recent),
            settings: s.settings.clone(),
            key_down: s.key_down(),
            message: s.message.clone().or_else(|| s.mic.as_ref().and_then(mic::Mic::warning)),
            speaking,
        }
    }

    /// The microphones to choose from. Asked for in the background, and only
    /// when the menu shows them.
    pub fn devices(self: &Arc<Self>) -> Vec<String> {
        let mut d = lock(&self.devices);
        if d.asked.is_none_or(|t| t.elapsed().as_secs() >= 3) {
            d.asked = Some(Instant::now());
            let this = Arc::downgrade(self);
            let fake = lock(&self.state).fake.clone().or_else(Fake::from_env);
            let _ = std::thread::Builder::new().name("renge-mics".into()).spawn(move || {
                let names = mic::devices(fake);
                if let Some(this) = this.upgrade() {
                    lock(&this.devices).names = names;
                }
            });
        }
        d.names.clone()
    }

    // ---- The game's side ----

    /// One frame of the game: opens or closes the microphone and takes what
    /// was said. `offered`: the game has voice on for this player. `silenced`:
    /// the game muted them. `now` is the session's clock.
    pub fn step(&self, now: f64, offered: bool, silenced: bool) {
        let mut s = lock(&self.state);
        s.now = now;
        if offered && !s.offered && s.fake.is_none() && Fake::starts_on() {
            s.on = true;
        }
        s.offered = offered;
        if !offered {
            s.on = false;
            s.message = None;
        }
        // The one gate the microphone has.
        if !(s.offered && s.on) {
            s.close();
            return;
        }
        if s.mic.is_some() && s.opened != s.settings.microphone {
            s.close();
        }
        if s.mic.is_none() {
            let fake = s.fake.clone().or_else(Fake::from_env);
            s.opened = s.settings.microphone.clone();
            s.mic = Some(mic::Mic::open(s.opened.clone(), fake));
        }
        let mic = s.mic.as_ref().expect("opened above");
        let frames = mic.take();
        if let Some(why) = mic.failed() {
            s.close();
            s.on = false;
            s.message = Some(why);
            return;
        }
        if silenced || (s.settings.push_to_talk && !s.key_down()) {
            s.gate = gate::Gate::default();
            return;
        }
        let State { gate, encoder, seq, out, spoke, .. } = &mut *s;
        for frame in frames {
            gate.push(frame, |frame| {
                out.push_back(Packet { seq: *seq, data: encoder.encode(&frame) });
                *seq = seq.wrapping_add(1);
                spoke.insert(ME, now);
            });
        }
        while out.len() > VOICE_MIC_QUEUE {
            out.pop_front();
        }
    }

    /// What this player said since the last time, for the host.
    pub fn take_packets(&self) -> Vec<Packet> {
        lock(&self.state).out.drain(..).collect()
    }

    /// Whether the microphone is open.
    pub fn live(&self) -> bool {
        lock(&self.state).mic.as_ref().is_some_and(mic::Mic::live)
    }

    /// A voice came from the host.
    pub fn receive(&self, h: Heard) {
        {
            let mut s = lock(&self.state);
            if s.muted.contains(&h.user) || !s.offered {
                return;
            }
            if h.user == ME || h.at.is_some_and(|p| p.iter().any(|v| !v.is_finite())) {
                return;
            }
            if s.spoke.len() > 256 {
                let now = s.now;
                s.spoke.retain(|_, at| now - *at < VOICE_SPEAKING_S);
                let State { at, spoke, .. } = &mut *s;
                at.retain(|id, _| spoke.contains_key(id));
            }
            let now = s.now;
            s.spoke.insert(h.user, now);
            s.at.insert(h.user, h.at);
        }
        let mut sound = lock(&self.sound);
        if sound.speakers.len() > 64 {
            sound.speakers.retain(|_, s| !s.silent());
        }
        if sound.speakers.len() <= 128 {
            sound.speakers.entry(h.user).or_default().push(h.voice.seq, &h.voice.data);
        }
    }

    /// Everyone there is sound of, with where the host last said they are.
    pub fn heard(&self) -> Vec<(i64, Option<[f32; 3]>)> {
        let users: Vec<i64> = lock(&self.sound).speakers.keys().copied().collect();
        let s = lock(&self.state);
        users.into_iter().map(|u| (u, s.at.get(&u).copied().flatten())).collect()
    }

    /// Sets how loud a speaker is on each side (before this player's own
    /// voice volume and mute).
    pub fn place(&self, user: i64, place: Place) {
        self.aim(user, place, None);
    }

    /// Has a speaker heard from `spot`, `level` loud there.
    pub fn place_in_space(&self, user: i64, level: f32, spot: crate::audio_dsp::Place) {
        self.aim(user, Place { left: level, right: level }, Some(spot));
    }

    fn aim(&self, user: i64, place: Place, spot: Option<crate::audio_dsp::Place>) {
        let k = {
            let s = lock(&self.state);
            if s.muted.contains(&user) { 0.0 } else { s.settings.volume }
        };
        if let Some(s) = lock(&self.sound).speakers.get_mut(&user) {
            let side = |v: f32| if v.is_finite() { (v * k).clamp(0.0, 4.0) } else { 0.0 };
            s.aim = [side(place.left), side(place.right)];
            s.spot = spot;
        }
    }

    /// Adds every voice that comes from somewhere, at 48 kHz.
    pub fn mix_in_space(&self, left: &mut [f32], right: &mut [f32]) {
        for s in lock(&self.sound).speakers.values_mut() {
            s.mix_in_space(left, right);
        }
    }

    /// Adds every other voice to `out`, stereo pairs at [`VOICE_RATE`].
    pub fn mix(&self, out: &mut [[f32; 2]]) {
        for s in lock(&self.sound).speakers.values_mut() {
            s.mix(out);
        }
    }

    /// `n` samples of a speaker at 48 kHz, for a wire of the game's (from
    /// their AudioDeviceInput), which then plays them in place of
    /// [`Client::mix`]. None: nothing was heard of them yet.
    pub fn pull(&self, user: i64, n: usize) -> Option<Vec<f32>> {
        lock(&self.sound).speakers.get_mut(&user).map(|s| s.pull(n))
    }

    /// The game's wires play this speaker.
    pub fn wired(&self, user: i64) -> bool {
        lock(&self.sound).speakers.get(&user).is_some_and(speaker::Speaker::wired)
    }

    /// Plays `dt` seconds to nobody: there is no device, and time still goes
    /// on (and is measured).
    pub fn play_unheard(&self, dt: f64) {
        let n = {
            let mut s = lock(&self.state);
            s.owed = (s.owed + dt.max(0.0) * VOICE_RATE as f64).min(VOICE_RATE as f64 / 4.0);
            let n = s.owed as usize;
            s.owed -= n as f64;
            n
        };
        let mut out = vec![[0.0; 2]; n];
        self.mix(&mut out);
        let mut out = vec![0.0; n * up::UP];
        self.mix_in_space(&mut out.clone(), &mut out);
    }

    /// What was played of each speaker since the last call, in numbers.
    pub fn meter(&self) -> Vec<Meter> {
        let mut all: Vec<Meter> =
            lock(&self.sound).speakers.iter_mut().map(|(id, s)| s.take_meter(*id)).filter(|m| m.seconds > 0.0).collect();
        all.sort_unstable_by_key(|m| m.user);
        all
    }
}

impl State {
    fn key_down(&self) -> bool {
        self.key_held.is_some_and(|t| t.elapsed().as_secs_f64() < VOICE_KEY_HOLD_S)
    }

    fn close(&mut self) {
        self.mic = None;
        self.out.clear();
        self.gate = gate::Gate::default();
        self.spoke.remove(&ME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Runs `step` on a wall clock until `done`.
    fn run(c: &Client, start: Instant, offered: bool, mut done: impl FnMut() -> bool) {
        while !done() {
            assert!(start.elapsed().as_secs() < 30, "nothing happened: {:?}", c.view());
            c.step(start.elapsed().as_secs_f64(), offered, false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_microphone_needs_the_game_and_the_player() {
        let c = Client::default();
        c.use_fake(Fake::Tone(440.0));
        let start = Instant::now();
        // The game has voice; the player did nothing.
        c.step(0.0, true, false);
        assert!(lock(&c.state).mic.is_none());
        // The player wants it; the game has none.
        c.step(0.0, false, false);
        c.set_on(true);
        c.step(0.0, false, false);
        assert!(!c.view().on && lock(&c.state).mic.is_none());
        // Both.
        c.step(0.0, true, false);
        c.set_on(true);
        run(&c, start, true, || c.view().talking);
        assert!(c.view().live);
        assert!(!c.take_packets().is_empty());
        // The game turns it off: closed at once, and it stays off after.
        c.step(1.0, false, false);
        assert!(lock(&c.state).mic.is_none() && c.take_packets().is_empty());
        c.step(1.0, true, false);
        assert!(!c.view().on && lock(&c.state).mic.is_none());
        // Off by the player.
        c.set_on(true);
        run(&c, start, true, || c.live());
        c.set_on(false);
        assert!(lock(&c.state).mic.is_none() && !c.view().talking);
    }

    #[test]
    fn push_to_talk_and_a_game_mute_send_nothing() {
        let c = Client::default();
        c.use_fake(Fake::Tone(440.0));
        c.set_settings(VoiceSettings { push_to_talk: true, ..Default::default() });
        c.step(0.0, true, false);
        c.set_on(true);
        let start = Instant::now();
        run(&c, start, true, || c.live() && start.elapsed().as_millis() > 200);
        assert!(c.take_packets().is_empty());
        run(&c, start, true, || {
            c.set_key_down(true);
            c.view().talking
        });
        assert!(!c.take_packets().is_empty());
        // Nobody says that it is still held.
        let until = start.elapsed().as_secs_f64() + VOICE_KEY_HOLD_S + 0.1;
        run(&c, start, true, || start.elapsed().as_secs_f64() > until);
        c.take_packets();
        run(&c, start, true, || start.elapsed().as_secs_f64() > until + 0.2);
        assert!(c.take_packets().is_empty());
        c.set_key_down(true);
        for _ in 0..20 {
            c.step(start.elapsed().as_secs_f64(), true, true);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.take_packets().is_empty());
        assert!(c.live(), "the player's own switch stays on");
    }

    #[test]
    fn a_fault_switches_the_microphone_off_with_a_message() {
        let c = Client::default();
        c.use_fake(Fake::Unplug(0.1));
        c.step(0.0, true, false);
        c.set_on(true);
        let start = Instant::now();
        run(&c, start, true, || c.view().message.is_some());
        let v = c.view();
        assert_eq!(v.message.as_deref(), Some("The microphone was unplugged."));
        assert!(!v.on && !v.live && !v.talking);
        // Trying again clears it.
        c.use_fake(Fake::Tone(300.0));
        c.set_on(true);
        assert!(c.view().message.is_none());
        run(&c, start, true, || c.live());
    }

    #[test]
    fn one_client_hears_another_until_it_mutes_them() {
        let (a, b) = (Client::default(), Client::default());
        a.use_fake(Fake::Tone(440.0));
        a.step(0.0, true, false);
        b.step(0.0, true, false);
        a.set_on(true);
        let start = Instant::now();
        let mut last = 0.0;
        let mut talk = |seconds: f64, volume: Place| {
            let until = start.elapsed().as_secs_f64() + seconds;
            while start.elapsed().as_secs_f64() < until {
                let now = start.elapsed().as_secs_f64();
                a.step(now, true, false);
                b.step(now, true, false);
                for voice in a.take_packets() {
                    b.receive(Heard { user: 7, at: None, voice });
                }
                b.place(7, volume);
                b.play_unheard(now - last);
                last = now;
                std::thread::sleep(Duration::from_millis(5));
            }
            b.meter()
        };
        talk(0.5, Place { left: 1.0, right: 0.5 });
        let m = talk(1.0, Place { left: 1.0, right: 0.5 });
        assert_eq!(m.len(), 1, "{m:?}");
        assert_eq!(m[0].user, 7);
        assert!((m[0].pitch - 440.0).abs() < 20.0, "{m:?}");
        assert!((m[0].left - 0.212).abs() < 0.03, "{m:?}");
        assert!((m[0].right - 0.106).abs() < 0.02, "{m:?}");
        assert_eq!(b.view().speaking, [7]);
        b.set_muted(7, true);
        talk(0.5, Place { left: 1.0, right: 1.0 });
        assert!(talk(0.3, Place { left: 1.0, right: 1.0 }).is_empty());
        assert!(b.view().speaking.is_empty());
        b.set_muted(7, false);
        b.set_settings(VoiceSettings { volume: 0.5, ..Default::default() });
        talk(0.4, Place { left: 1.0, right: 1.0 });
        let m = talk(0.5, Place { left: 1.0, right: 1.0 });
        assert!((m[0].left - 0.106).abs() < 0.02, "{m:?}");
    }

    #[test]
    fn made_up_packets_do_no_harm() {
        let c = Client::default();
        c.step(0.0, true, false);
        for k in 0..2000i64 {
            c.receive(Heard {
                user: k,
                at: Some([f32::NAN; 3]).filter(|_| k % 3 == 0),
                voice: Packet { seq: (k * 977) as u16, data: vec![k as u8; (k % 200) as usize] },
            });
        }
        c.place(5, Place { left: f32::NAN, right: f32::INFINITY });
        let mut out = vec![[0.0; 2]; 16_000];
        c.mix(&mut out);
        assert!(out.iter().flatten().all(|s| s.is_finite()));
        assert!(lock(&c.sound).speakers.len() <= 129);
    }
}
