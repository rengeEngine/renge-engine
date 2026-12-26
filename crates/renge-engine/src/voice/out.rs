//! The voices a player hears, on their way to the speakers.
use super::up::{Up, BLOCK, UP};
use super::Client;
use renge_core::mech::*;
use rodio::{ChannelCount, SampleRate, Source};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// Ends when its client is dropped.
pub struct Out {
    from: Weak<Client>,
    up: Up,
    /// The voices that come from somewhere, left and right, and how much of it
    /// was played.
    space: [[f32; BLOCK * UP]; 2],
    at: usize,
    right: Option<f32>,
}

impl Out {
    pub fn new(client: &Arc<Client>) -> Self {
        Self { from: Arc::downgrade(client), up: Up::default(), space: [[0.0; BLOCK * UP]; 2], at: 0, right: None }
    }
}

impl Iterator for Out {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        // (asked only when there is more to make)
        let client = if self.up.empty() { Some(self.from.upgrade()?) } else { None };
        if let Some(client) = &client {
            let [left, right] = &mut self.space;
            left.fill(0.0);
            right.fill(0.0);
            client.mix_in_space(left, right);
            self.at = 0;
        }
        let [mut left, mut right] = self.up.next(|sound| {
            if let Some(client) = client {
                client.mix(sound);
            }
        });
        left += self.space[0][self.at];
        right += self.space[1][self.at];
        self.at += 1;
        self.right = Some(right);
        Some(left)
    }
}

impl Source for Out {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(VOICE_RATE * UP as u32).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::up::BLOCK;
    use super::super::{codec, Heard, Packet, Place};
    use super::*;

    #[test]
    fn a_voice_comes_out_at_its_pitch_side_and_level() {
        let client = Arc::new(Client::default());
        client.step(0.0, true, false);
        let mut out = Out::new(&client);
        let mut encoder = codec::Encoder::default();
        let mut heard = Vec::new();
        for n in 0..60u16 {
            let at = |i: usize| (n as usize * VOICE_FRAME + i) as f32 / VOICE_RATE as f32;
            let frame = std::array::from_fn(|i| (at(i) * 1000.0 * std::f32::consts::TAU).sin() * 0.5);
            client.receive(Heard { user: 5, at: None, voice: Packet { seq: n, data: encoder.encode(&frame) } });
            client.place(5, Place { left: 1.0, right: 0.25 });
            heard.extend(out.by_ref().take(VOICE_FRAME * UP * 2));
        }
        let steady = &heard[heard.len() / 2..];
        let side = |k: usize| steady.iter().skip(k).step_by(2).copied().collect::<Vec<f32>>();
        let rms = |s: &[f32]| (s.iter().map(|s| s * s).sum::<f32>() / s.len() as f32).sqrt();
        let (left, right) = (side(0), side(1));
        assert!((rms(&left) - 0.3535).abs() < 0.02, "{}", rms(&left));
        assert!((rms(&right) - 0.0884).abs() < 0.01, "{}", rms(&right));
        let rises = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let pitch = rises as f32 * VOICE_RATE as f32 * UP as f32 / left.len() as f32;
        assert!((pitch - 1000.0).abs() < 10.0, "{pitch}");
        // No steps between samples: the tone moves at most this much.
        let step = left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.09, "{step}");
        drop(client);
        assert!(out.nth(BLOCK * UP * 2).is_none());
    }
}
