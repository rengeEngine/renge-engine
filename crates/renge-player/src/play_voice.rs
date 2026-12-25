//! Voice chat in a Play session. The host decides who hears whom
//! ([`Game::host_voice`]); every client has its own microphone and speakers
//! ([`Game::client_voice`]). Sound goes from a client to the host as
//! `ToHost::Voice` and on to the listeners as `Update::voice`, never on the
//! ordered stream: a voice that comes late is of no use.
use super::*;
use renge_engine::runtime::domains::voice_chat as vc;
use renge_engine::voice::relay::Hears;
use renge_engine::voice::{Heard, Packet, Place};

/// A player, for the host's round.
struct Member {
    slot: usize,
    player: Ref,
    user: i64,
    live: bool,
    muted: Vec<i64>,
    said: Vec<Packet>,
    at: Option<Vec3>,
}

impl PlaySession {
    /// The voice chat of the client in front, when it runs in this program.
    pub(crate) fn own_voice(&self) -> Option<std::sync::Arc<renge_engine::voice::Client>> {
        let w = self.client.as_ref()?.world.as_ref()?;
        w.play_peer.is_none().then(|| w.voice.clone())
    }
}

impl Game {
    /// Host: takes what everyone said since the last step to those who may
    /// hear it. Who said it comes from the connection it came in on.
    pub(super) fn host_voice(&mut self) {
        let Some(s) = self.play.as_mut() else { return };
        let (now, count, active) = (s.time, s.client_count, s.active_client);
        let Some(server) = s.server.as_mut().and_then(|c| c.world.as_mut()) else { return };
        let was = server.voice_relay.on;
        let range = vc::offered(&self.doc);
        if range.is_none() && !was {
            return;
        }
        server.voice_relay.on = range.is_some();
        let mut members = Vec::with_capacity(count);
        for slot in 0..count {
            self.swap_client(slot);
            let Some(s) = self.play.as_mut() else { return };
            let player = s.player;
            let Some(w) = s.client.as_mut().and_then(|c| c.world.as_mut()) else { continue };
            let (live, muted, said) = match w.play_peer.as_mut() {
                Some(p) => (p.voice_live, p.voice_muted.clone(), std::mem::take(&mut p.said)),
                None => (w.voice.live(), w.voice.muted(), w.voice.take_packets()),
            };
            let Some(Variant::Int64(user)) = self.doc.prop(player, "UserId") else { continue };
            members.push(Member { slot, player, user, live, muted, said, at: vc::mouth(&self.doc, player) });
        }
        self.swap_client(active);
        let out = self
            .with_side(Side::Server, |rt, _, _| match relay(&rt.lua, now, range, members) {
                Ok(out) => {
                    rt.dispatch();
                    out
                }
                Err(e) => {
                    say_once(&rt.lua, format!("Voice chat: {e}"));
                    Vec::new()
                }
            })
            .unwrap_or_default();
        for (slot, heard) in out {
            self.swap_client(slot);
            let world = self.play.as_mut().and_then(|s| s.client.as_mut()).and_then(|c| c.world.as_mut());
            let Some(w) = world else { continue };
            match w.play_peer.as_mut() {
                Some(p) => {
                    p.voices.extend(heard);
                    // (a connection that doesn't take them gets the newest)
                    let over = p.voices.len().saturating_sub(mech::VOICE_MAX_HEARD * mech::VOICE_JITTER_MAX);
                    p.voices.drain(..over);
                }
                None => heard.into_iter().for_each(|h| w.voice.receive(h)),
            }
        }
        self.swap_client(active);
    }

    /// The client in front: its microphone, and where the voices it hears
    /// come from.
    pub(super) fn client_voice(&mut self, now: f64) {
        let audible = self.active_client_audible();
        let (camera, camera_right) = self.active_client_cam_pos_right();
        let listener = self.audio_listener();
        let Some(s) = self.play.as_mut() else { return };
        let Some(w) = s.client.as_ref().and_then(|c| c.world.as_ref()) else { return };
        let Some(d) = s.other_doc.as_ref().filter(|_| w.play_peer.is_none()) else { return };
        let voice = w.voice.clone();
        let range = vc::offered(d);
        let me = s.map.s2c.get(&s.player).copied().filter(|p| d.exists(*p));
        let silenced = me.and_then(|p| vc::device(d, p)).is_some_and(|v| vc::game_muted(d, v));
        if range.is_some() && !std::mem::replace(&mut s.game.voice_ready, true) && self.keep_game_settings {
            voice.set_settings(renge_core::game_settings::load().voice);
        }
        voice.step(now, range.is_some(), silenced);
        let dt = now - std::mem::replace(&mut s.game.voice_at, now);
        let heard = voice.heard();
        if heard.is_empty() {
            return;
        }
        let audio = s.game.audio.get_or_insert_with(renge_engine::audio::Audio::new);
        audio.set_local_muted(!audible);
        let gain = audio.effective_gain();
        // They listen from their character's head (the camera may be far
        // above it) and look with the camera, unless the game chose a
        // listener (SoundService:SetListener).
        let (mut ear, right) = renge_engine::audio_scene::listener_frame(d, camera, camera_right, listener);
        if !matches!(listener, Some((1..=3, ..))) {
            ear = me.and_then(|p| vc::mouth(d, p)).unwrap_or(camera);
        }
        for (user, at) in heard {
            let player = vc::player(d, user);
            let volume = player.and_then(|p| vc::device(d, p)).map_or(1.0, |v| vc::volume(d, v));
            if voice.wired(user) {
                // (the game's wires say from where, and the graph has the
                // master volume)
                voice.place(user, Place { left: volume, right: volume });
                continue;
            }
            let place = at.map_or(Place { left: 1.0, right: 1.0 }, |at| {
                let at = player.and_then(|p| vc::mouth(d, p)).unwrap_or(Vec3::from_array(at));
                place(at - ear, right, range.unwrap_or(0.0))
            });
            let k = gain * volume;
            voice.place(user, Place { left: place.left * k, right: place.right * k });
        }
        if !audio.play_voices(&voice) {
            voice.play_unheard(dt.clamp(0.0, 0.25));
        }
        if meter_on() && now - s.game.voice_metered >= 1.0 {
            s.game.voice_metered = now;
            let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let clock = clock.map_or(0.0, |t| t.as_secs_f64());
            for m in voice.meter() {
                eprintln!(
                    "voice {clock:.1}: {} hears {} for {:.2} s, left {:.3}, right {:.3}, {:.0} Hz",
                    s.client_tag, m.user, m.seconds, m.left, m.right, m.pitch
                );
            }
        }
    }

    /// Guest: what goes to the host after a step: whether the microphone is
    /// on and who is muted, when that changed, and what was said.
    pub(super) fn guest_voice(&mut self) -> (Option<(bool, Vec<i64>)>, Vec<Packet>) {
        let Some(s) = self.play.as_mut() else { return Default::default() };
        let Some(w) = s.client.as_ref().and_then(|c| c.world.as_ref()) else { return Default::default() };
        let state = (w.voice.live(), w.voice.muted());
        let news = (state != s.game.voice_told).then(|| {
            s.game.voice_told.clone_from(&state);
            state
        });
        (news, w.voice.take_packets())
    }

    /// Guest: voices from the host.
    pub(super) fn receive_voices(&mut self, voices: Vec<Heard>) {
        let Some(w) = self.play.as_ref().and_then(|s| s.client.as_ref()).and_then(|c| c.world.as_ref()) else {
            return;
        };
        for h in voices.into_iter().take(mech::VOICE_PER_MESSAGE) {
            w.voice.receive(h);
        }
    }
}

/// How loud a voice is on each side, that far away.
fn place(away: Vec3, right: Vec3, range: f32) -> Place {
    let distance = away.length();
    let gain = if range <= 0.0 {
        1.0
    } else {
        renge_engine::audio_dsp::rolloff(2, distance, mech::VOICE_NEAR.min(range * 0.5), range, 1.0)
    };
    // (right beside someone there is no side)
    let near = (distance / mech::VOICE_NEAR).min(1.0);
    let side = away.normalize_or_zero().dot(right) * near;
    let angle = (side.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let k = gain * std::f32::consts::SQRT_2;
    Place { left: angle.cos() * k, right: angle.sin() * k }
}

/// RENGE_VOICE_METER=1 prints once a second what each client plays, in
/// numbers.
fn meter_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RENGE_VOICE_METER").is_some_and(|v| v == "1"))
}

/// Says what is wrong with the game's rule, once and not at every packet.
fn say_once(lua: &mlua::Lua, what: String) {
    let Ok(mut w) = renge_engine::runtime::world(lua) else { return };
    if w.voice_relay.fault.as_ref() != Some(&what) {
        w.output.push((Level::Warn, what.clone()));
        w.voice_relay.fault = Some(what);
    }
}

/// The host's round, in the server's world. Returns what each slot hears.
fn relay(
    lua: &mlua::Lua,
    now: f64,
    range: Option<f32>,
    members: Vec<Member>,
) -> mlua::Result<Vec<(usize, Vec<Heard>)>> {
    use renge_engine::runtime::world;
    let set = |device: Ref, name: &str, on: bool| -> mlua::Result<()> {
        let was = matches!(world(lua)?.d().prop(device, name), Some(Variant::Bool(true)));
        if was != on {
            vc::set_flag(lua, device, name, on)?;
        }
        Ok(())
    };
    let Some(range) = range else {
        // The game switched voice off.
        for m in &members {
            let device = vc::device(world(lua)?.d(), m.player);
            if let Some(device) = device {
                set(device, "Active", false)?;
                set(device, "IsSpeaking", false)?;
            }
        }
        return Ok(Vec::new());
    };
    // (out of the world while the game's rule runs in it)
    let mut relay = std::mem::take(&mut world(lua)?.voice_relay);
    let rule = vc::rule(lua);
    let mut fault = None;
    let mut out: Vec<(usize, Vec<Heard>)> = members.iter().map(|m| (m.slot, Vec::new())).collect();
    let here: HashSet<i64> = members.iter().map(|m| m.user).collect();
    relay.keep(|id| here.contains(&id));
    let places: Vec<Option<Vec3>> = members.iter().map(|m| relay.place(m.user, m.at)).collect();
    let result = (|| {
        for (i, m) in members.iter().enumerate() {
            let device = vc::ensure_device(lua, m.player)?;
            let game_muted = vc::game_muted(world(lua)?.d(), device);
            let said: Vec<&Packet> =
                m.said.iter().filter(|p| relay.accept(m.user, now, p) && !game_muted).collect();
            if !said.is_empty() {
                relay.spoke(m.user, now);
                for (k, l) in members.iter().enumerate() {
                    if k == i || l.muted.contains(&m.user) || !vc::may_hear(lua, device, l.user) {
                        continue;
                    }
                    let hears = match &rule {
                        None => Hears::Near,
                        Some(rule) => relay.rule(m.user, l.user, now, || {
                            rule.ask(lua, m.player, l.player).unwrap_or_else(|e| {
                                fault = Some(e);
                                Hears::No
                            })
                        }),
                    };
                    let at = match (hears, places[i].zip(places[k])) {
                        (Hears::No, _) => continue,
                        (Hears::Near, Some((a, b))) if range > 0.0 => {
                            if a.distance(b) > range * mech::VOICE_RANGE_SLACK {
                                continue;
                            }
                            Some(a)
                        }
                        // (nobody without a character has a place)
                        _ => None,
                    };
                    let away = at.zip(places[k]).map_or(0.0, |(a, b)| a.distance(b));
                    if relay.room(m.user, l.user, now, away) {
                        out[k].1.extend(said.iter().map(|p| Heard {
                            user: m.user,
                            at: at.map(|a| a.to_array()),
                            voice: (*p).clone(),
                        }));
                    }
                }
            }
            set(device, "Active", m.live)?;
            set(device, "IsSpeaking", relay.speaking(m.user, now))?;
        }
        Ok(())
    })();
    world(lua)?.voice_relay = relay;
    if let Some(e) = fault {
        say_once(lua, e);
    }
    result.map(|()| out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_is_quieter_with_distance_and_comes_from_its_side() {
        let at = |x: f32, z: f32| place(Vec3::new(x, 0.0, z), Vec3::X, 80.0);
        let near = at(0.0, -5.0);
        assert!((near.left - 1.0).abs() < 1e-3 && (near.right - 1.0).abs() < 1e-3, "{near:?}");
        let far = at(0.0, -44.0);
        assert!((far.left - 0.25).abs() < 1e-3, "{far:?}");
        let side = at(20.0, 0.0);
        assert!(side.right > 0.9 && side.left < 1e-3, "{side:?}");
        let side = at(-20.0, 0.0);
        assert!(side.left > 0.9 && side.right < 1e-3, "{side:?}");
        assert_eq!(at(0.0, 80.0), Place { left: 0.0, right: 0.0 });
        let flat = place(Vec3::new(0.0, 0.0, 5000.0), Vec3::X, 0.0);
        assert!((flat.left - 1.0).abs() < 1e-3, "{flat:?}");
    }
}
