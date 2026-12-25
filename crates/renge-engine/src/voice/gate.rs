//! The noise gate: only frames with a voice in them leave the microphone.
use super::Frame;
use renge_core::mech::*;
use std::collections::VecDeque;

pub struct Gate {
    /// The room's own noise (RMS), as learnt so far.
    noise: f32,
    /// Frames the gate still stays open.
    open: u32,
    /// The latest quiet frames: a word starts before it is loud.
    lead: VecDeque<Frame>,
}

impl Default for Gate {
    fn default() -> Self {
        Self { noise: VOICE_GATE_MIN / VOICE_GATE_OVER_NOISE, open: 0, lead: VecDeque::new() }
    }
}

pub fn rms(frame: &[f32]) -> f32 {
    (frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32).sqrt()
}

impl Gate {
    pub fn is_open(&self) -> bool {
        self.open > 0
    }

    /// Takes the next frame and hands on those to send, oldest first.
    pub fn push(&mut self, frame: Frame, mut send: impl FnMut(Frame)) {
        let level = rms(&frame);
        let loud = level > (self.noise * VOICE_GATE_OVER_NOISE).clamp(VOICE_GATE_MIN, VOICE_GATE_MAX);
        let learn = if level < self.noise {
            0.5
        } else if self.is_open() {
            VOICE_GATE_LEARN_OPEN
        } else {
            VOICE_GATE_LEARN
        };
        self.noise += (level.min(1.0) - self.noise) * learn;
        self.open = if loud { VOICE_GATE_HOLD } else { self.open.saturating_sub(1) };
        if self.is_open() {
            self.lead.drain(..).for_each(&mut send);
            send(frame);
        } else {
            self.lead.push_back(frame);
            if self.lead.len() > VOICE_GATE_LEAD {
                self.lead.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(gate: &mut Gate, level: f32, frames: usize) -> usize {
        let mut n = 0;
        for k in 0..frames {
            // (a square wave: its RMS is its height)
            let f = std::array::from_fn(|i| if (i + k) % 2 == 0 { level } else { -level });
            gate.push(f, |_| n += 1);
        }
        n
    }

    #[test]
    fn silence_and_a_quiet_room_send_nothing() {
        let mut g = Gate::default();
        assert_eq!(sent(&mut g, 0.0, 100), 0);
        assert_eq!(sent(&mut g, 0.003, 500), 0);
    }

    #[test]
    fn a_word_goes_out_with_its_start_and_tail_then_stops() {
        let mut g = Gate::default();
        sent(&mut g, 0.001, 50);
        let word = sent(&mut g, 0.1, 10);
        assert_eq!(word, 10 + VOICE_GATE_LEAD);
        assert_eq!(sent(&mut g, 0.001, 100), VOICE_GATE_HOLD as usize - 1);
        assert_eq!(sent(&mut g, 0.0, 100), 0);
    }

    #[test]
    fn a_noisy_room_is_learnt_but_never_drowns_a_voice() {
        let mut g = Gate::default();
        // A fan: louder than the gate's lowest threshold.
        sent(&mut g, 0.008, 3000);
        assert_eq!(sent(&mut g, 0.008, 500), 0, "the fan is still sent");
        assert!(sent(&mut g, 0.08, 20) >= 20);
        // A long, loud voice keeps going.
        assert_eq!(sent(&mut g, 0.1, 5000), 5000);
    }
}
