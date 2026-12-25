//! What the host decides about voices: how much it takes from one player,
//! who hears whom, and how many voices one listener gets at a time. Players
//! are known by UserId, which comes from their connection.
use super::{codec, Packet};
use glam::Vec3;
use renge_core::mech::*;
use std::collections::HashMap;

/// Whether a listener may hear a speaker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hears {
    No,
    /// As far as the voice carries.
    Near,
    /// Wherever both are, at full volume: a radio.
    Anywhere,
}

struct Talker {
    left: f64,
    at: f64,
    /// When their last sound came.
    spoke: f64,
}

#[derive(Default)]
pub struct Relay {
    talkers: HashMap<i64, Talker>,
    /// (speaker, listener): the game's answer and until when it holds.
    rules: HashMap<(i64, i64), (Hears, f64)>,
    /// Listener: the voices they get, with when and how far away last.
    streams: HashMap<i64, Vec<(i64, f64, f32)>>,
    /// Where each player was last (they may have no character for a while).
    seen: HashMap<i64, Vec3>,
    /// The game has voice on, as of the last step.
    pub on: bool,
    /// The game's rule last failed with this, so that it is said once.
    pub fault: Option<String>,
}

impl Relay {
    /// Whether to take `packet` from `user` at `now`: it must be the size a
    /// packet has, and not come faster than sound does.
    pub fn accept(&mut self, user: i64, now: f64, packet: &Packet) -> bool {
        let t = self.talkers.entry(user).or_insert(Talker { left: VOICE_FRAMES_BURST, at: now, spoke: f64::MIN });
        t.left = (t.left + (now - t.at).max(0.0) * VOICE_FRAMES_PER_S).min(VOICE_FRAMES_BURST);
        t.at = now;
        if t.left < 1.0 || packet.data.len() != codec::PACKET {
            return false;
        }
        t.left -= 1.0;
        true
    }

    /// Notes that `user` is heard speaking.
    pub fn spoke(&mut self, user: i64, now: f64) {
        if let Some(t) = self.talkers.get_mut(&user) {
            t.spoke = now;
        }
    }

    pub fn speaking(&self, user: i64, now: f64) -> bool {
        self.talkers.get(&user).is_some_and(|t| now - t.spoke < VOICE_SPEAKING_S)
    }

    /// The game's answer for this pair: `ask`ed for at most every
    /// [`VOICE_RULE_S`].
    pub fn rule(&mut self, speaker: i64, listener: i64, now: f64, ask: impl FnOnce() -> Hears) -> Hears {
        match self.rules.get(&(speaker, listener)) {
            Some((hears, until)) if now < *until => *hears,
            _ => {
                let hears = ask();
                self.rules.insert((speaker, listener), (hears, now + VOICE_RULE_S));
                hears
            }
        }
    }

    /// Whether `listener` gets this voice as well: at most
    /// [`VOICE_MAX_HEARD`] at once, and a nearer one takes the farthest's
    /// place.
    pub fn room(&mut self, speaker: i64, listener: i64, now: f64, distance: f32) -> bool {
        let streams = self.streams.entry(listener).or_default();
        streams.retain(|(_, at, _)| now - at < VOICE_SPEAKING_S);
        if let Some(s) = streams.iter_mut().find(|s| s.0 == speaker) {
            *s = (speaker, now, distance);
            return true;
        }
        if streams.len() >= VOICE_MAX_HEARD {
            let Some(far) = (0..streams.len()).max_by(|a, b| streams[*a].2.total_cmp(&streams[*b].2)) else {
                return false;
            };
            if streams[far].2 <= distance {
                return false;
            }
            streams.swap_remove(far);
        }
        streams.push((speaker, now, distance));
        true
    }

    /// Where a player is, or last was.
    pub fn place(&mut self, user: i64, now: Option<Vec3>) -> Option<Vec3> {
        if let Some(at) = now {
            self.seen.insert(user, at);
        }
        self.seen.get(&user).copied()
    }

    /// Forgets players who left.
    pub fn keep(&mut self, here: impl Fn(i64) -> bool) {
        self.talkers.retain(|id, _| here(*id));
        self.rules.retain(|(a, b), _| here(*a) && here(*b));
        self.streams.retain(|id, _| here(*id));
        self.seen.retain(|id, _| here(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet() -> Packet {
        Packet { seq: 0, data: vec![0; codec::PACKET] }
    }

    #[test]
    fn a_flood_and_wrong_sizes_are_refused() {
        let mut r = Relay::default();
        // A steady voice passes for as long as it likes.
        assert!((0..500).all(|k| r.accept(1, k as f64 * 0.02, &packet())));
        // Ten times as much does not.
        let taken = (0..5000).filter(|k| r.accept(2, *k as f64 * 0.002, &packet())).count();
        assert!((550..=580).contains(&taken), "{taken}");
        for n in [0, 1, codec::PACKET - 1, codec::PACKET + 1, 100_000] {
            assert!(!r.accept(3, 100.0, &Packet { seq: 0, data: vec![0; n] }));
        }
    }

    #[test]
    fn only_the_nearest_voices_are_sent() {
        let mut r = Relay::default();
        for id in 0..VOICE_MAX_HEARD as i64 {
            assert!(r.room(id, 99, 1.0, 10.0 + id as f32));
        }
        assert!(!r.room(50, 99, 1.0, 60.0), "farther than all of them");
        assert!(r.room(51, 99, 1.0, 5.0));
        let farthest = VOICE_MAX_HEARD as i64 - 1;
        assert!(!r.room(farthest, 99, 1.0, 10.0 + farthest as f32), "it gave its place");
        assert!(r.room(50, 98, 1.0, 60.0), "another listener has room");
        assert!(r.room(50, 99, 1.0 + VOICE_SPEAKING_S, 60.0), "the others went quiet");
    }

    #[test]
    fn the_games_rule_is_asked_now_and_then() {
        let mut r = Relay::default();
        let mut asked = 0;
        for k in 0..100 {
            r.rule(1, 2, k as f64 * 0.02, || {
                asked += 1;
                Hears::No
            });
        }
        assert!((9..=11).contains(&asked), "{asked}");
        r.keep(|id| id == 1);
        assert_eq!(r.rule(1, 2, 0.0, || Hears::Anywhere), Hears::Anywhere);
    }
}
