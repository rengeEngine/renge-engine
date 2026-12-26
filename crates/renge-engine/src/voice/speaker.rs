//! One speaker as a listener hears them: packets come in unevenly, and some
//! never do; sound goes out steadily.
use super::up::{Up, UP};
use crate::audio_dsp::{InSpaceStream, Place as Spot};
use super::{codec, Frame, SILENCE};
use renge_core::mech::*;
use std::collections::BTreeMap;

/// What was played of one speaker since the last [`Speaker::take_meter`]:
/// numbers only, for tests and RENGE_VOICE_METER.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meter {
    pub user: i64,
    /// Seconds of sound played.
    pub seconds: f32,
    /// RMS of the left and right side.
    pub left: f32,
    pub right: f32,
    /// The main pitch in Hz (by zero crossings: right for a tone).
    pub pitch: f32,
}

#[derive(Default)]
struct Sums {
    samples: u32,
    left: f64,
    right: f64,
    rises: u32,
    positive: bool,
}

#[derive(Default)]
pub struct Speaker {
    /// Frames waiting, by unwrapped sequence number.
    waiting: BTreeMap<i64, Frame>,
    /// Number of the newest frame that came in.
    newest: i64,
    /// The frame that plays next; None while nothing plays.
    next: Option<i64>,
    /// Blocks asked for while the first frames wait.
    held: u32,
    /// Lost frames in a row.
    lost: u32,
    block: Option<Frame>,
    at: usize,
    last: Frame2,
    gain: [f32; 2],
    /// What `gain` moves to.
    pub aim: [f32; 2],
    /// The game's wires take this voice, not the ordinary mix.
    wire: Option<Box<Up>>,
    /// Where they are, for a voice that comes from somewhere: then `aim` is how
    /// loud it is there, on both sides.
    pub spot: Option<Spot>,
    space: Option<Box<(Up, InSpaceStream)>>,
    /// Seconds of the ordinary mix since a wire last took some.
    unwired: f64,
    sums: Sums,
}

/// A frame whose default is silence (arrays this long have none).
struct Frame2(Frame);

impl Default for Frame2 {
    fn default() -> Self {
        Self(SILENCE)
    }
}

impl Speaker {
    /// Takes a packet in; false when it is not one, or comes too late.
    pub fn push(&mut self, seq: u16, data: &[u8]) -> bool {
        let Some(frame) = codec::decode(data) else { return false };
        // The number nearest to the newest one that ends in these 16 bits.
        let mut n = self.newest + (seq.wrapping_sub(self.newest as u16) as i16) as i64;
        match self.next {
            Some(next) if n < next => return false,
            // Nothing plays: whatever comes is the start (a player who
            // rejoined counts from 0 again).
            None if self.waiting.is_empty() || n < self.newest - VOICE_JITTER_MAX as i64 => {
                self.waiting.clear();
                self.held = 0;
                n = seq as i64;
            }
            _ => {}
        }
        self.newest = if self.waiting.is_empty() { n } else { self.newest.max(n) };
        self.waiting.insert(n, frame);
        if self.waiting.len() > VOICE_JITTER_MAX {
            while self.waiting.len() > VOICE_JITTER_FRAMES {
                self.waiting.pop_first();
            }
            if self.next.is_some() {
                self.next = self.waiting.keys().next().copied();
                self.lost = self.lost.max(1);
            }
        }
        true
    }

    /// The next 20 ms; None while there is nothing to play.
    fn frame(&mut self) -> Option<Frame> {
        let next = match self.next {
            Some(n) => n,
            None => {
                let &first = self.waiting.keys().next()?;
                self.held += 1;
                if self.waiting.len() < VOICE_JITTER_FRAMES && self.held <= VOICE_JITTER_FRAMES as u32 {
                    return None;
                }
                first
            }
        };
        if let Some(mut frame) = self.waiting.remove(&next) {
            self.next = Some(next + 1);
            if self.lost > 0 {
                // Out of the filled-in sound into the real one.
                let filled = self.fill();
                let over = VOICE_FRAME / 4;
                for (i, s) in frame.iter_mut().take(over).enumerate() {
                    let t = i as f32 / over as f32;
                    *s = *s * t + filled[i] * (1.0 - t);
                }
                self.lost = 0;
            }
            self.last.0 = frame;
            return Some(frame);
        }
        if self.lost >= VOICE_CONCEAL_FRAMES {
            self.last.0 = SILENCE;
            self.next = self.waiting.keys().next().copied();
            if self.next.is_some() {
                return self.frame();
            }
            // The end of what they said.
            self.held = 0;
            self.lost = 0;
            return None;
        }
        let filled = self.fill();
        self.last.0 = filled;
        self.lost += 1;
        // Nothing newer either: it may still come, and then plays.
        self.next = Some(next + i64::from(!self.waiting.is_empty()));
        Some(filled)
    }

    /// The last sound played backwards, which carries on without a step,
    /// quieter each time.
    fn fill(&self) -> Frame {
        let total = (VOICE_CONCEAL_FRAMES as usize * VOICE_FRAME) as f32;
        let from = self.lost as usize * VOICE_FRAME;
        let level = |i: usize| (1.0 - (from + i) as f32 / total).max(0.0);
        let before = if self.lost == 0 { 1.0 } else { level(0) };
        std::array::from_fn(|i| {
            let s = self.last.0[VOICE_FRAME - 1 - i];
            if before > 0.0 { s * level(i) / before } else { 0.0 }
        })
    }

    /// Adds this speaker to the ordinary mix, if they are nowhere in
    /// particular.
    pub fn mix(&mut self, out: &mut [[f32; 2]]) {
        if self.spot.is_none() && !self.wire_has_it(out.len()) {
            self.play(out);
        }
    }

    /// Adds this speaker to `left` and `right` (at 48 kHz) from where they are,
    /// if they are somewhere.
    pub fn mix_in_space(&mut self, left: &mut [f32], right: &mut [f32]) {
        let Some(spot) = self.spot else {
            self.space = None;
            return;
        };
        if self.wire_has_it(left.len() / UP) {
            return;
        }
        let mut space = self.space.take().unwrap_or_default();
        let sound: Vec<f32> = left.iter().map(|_| space.0.next(|sound| self.play(sound))[0]).collect();
        let mut sides = [vec![0.0; sound.len()], vec![0.0; sound.len()]];
        let [l, r] = &mut sides;
        space.1.add(&spot, &sound, l, r);
        self.space = Some(space);
        for (out, side) in [left, right].into_iter().zip(&sides) {
            out.iter_mut().zip(side).for_each(|(o, s)| *o += s);
        }
        let heard = |side: &[f32]| side.iter().map(|s| (s * s) as f64).sum::<f64>() / UP as f64;
        self.sums.left += heard(&sides[0]);
        self.sums.right += heard(&sides[1]);
    }

    /// Whether a wire took this voice lately, `n` samples of the mix later.
    fn wire_has_it(&mut self, n: usize) -> bool {
        if self.wire.is_some() {
            self.unwired += n as f64 / VOICE_RATE as f64;
            if self.unwired < VOICE_WIRE_S {
                return true;
            }
            self.wire = None;
        }
        false
    }

    pub fn wired(&self) -> bool {
        self.wire.is_some()
    }

    /// `n` samples at 48 kHz for a wire.
    pub fn pull(&mut self, n: usize) -> Vec<f32> {
        self.unwired = 0.0;
        let mut up = self.wire.take().unwrap_or_default();
        let sound = (0..n).map(|_| up.next(|sound| self.play(sound))[0]).collect();
        self.wire = Some(up);
        sound
    }

    /// Adds this speaker to `out` (stereo pairs at [`VOICE_RATE`]).
    fn play(&mut self, out: &mut [[f32; 2]]) {
        for pair in out {
            if self.at % 32 == 0 {
                for k in 0..2 {
                    self.gain[k] += (self.aim[k] - self.gain[k]) * VOICE_SMOOTH;
                }
            }
            if self.at == 0 {
                self.block = self.frame();
            }
            if let Some(block) = &self.block {
                let s = block[self.at];
                let (l, r) = (s * self.gain[0], s * self.gain[1]);
                pair[0] += l;
                pair[1] += r;
                self.sums.samples += 1;
                if self.spot.is_none() {
                    self.sums.left += (l * l) as f64;
                    self.sums.right += (r * r) as f64;
                }
                if s.abs() > 0.01 {
                    self.sums.rises += u32::from(s > 0.0 && !self.sums.positive);
                    self.sums.positive = s > 0.0;
                }
            }
            self.at = (self.at + 1) % VOICE_FRAME;
        }
    }

    pub fn silent(&self) -> bool {
        self.block.is_none() && self.waiting.is_empty()
    }

    pub fn take_meter(&mut self, user: i64) -> Meter {
        let s = std::mem::take(&mut self.sums);
        self.sums.positive = s.positive;
        let n = s.samples.max(1) as f64;
        let seconds = s.samples as f32 / VOICE_RATE as f32;
        Meter {
            user,
            seconds,
            left: (s.left / n).sqrt() as f32,
            right: (s.right / n).sqrt() as f32,
            pitch: if seconds > 0.0 { s.rises as f32 / seconds } else { 0.0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 ms packets of a tone, numbered from `from`.
    fn packets(hz: f32, from: u16, n: usize) -> Vec<(u16, Vec<u8>)> {
        let mut enc = codec::Encoder::default();
        (0..n)
            .map(|k| {
                let f = std::array::from_fn(|i| {
                    ((k * VOICE_FRAME + i) as f32 * hz * std::f32::consts::TAU / VOICE_RATE as f32).sin() * 0.3
                });
                (from.wrapping_add(k as u16), enc.encode(&f))
            })
            .collect()
    }

    fn block(s: &mut Speaker) -> Vec<f32> {
        let mut out = vec![[0.0; 2]; VOICE_FRAME];
        s.mix(&mut out);
        out.iter().map(|p| p[0]).collect()
    }

    fn at_full() -> Speaker {
        Speaker { aim: [1.0; 2], gain: [1.0; 2], ..Default::default() }
    }

    /// The largest step between neighbouring samples.
    fn step(sound: &[f32]) -> f32 {
        sound.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_steady_tone_plays_steadily_with_its_level_and_pitch() {
        let mut s = at_full();
        let mut sound = Vec::new();
        // (over the wrap of the 16-bit number)
        for (seq, data) in packets(440.0, 65_500, 100) {
            assert!(s.push(seq, &data));
            sound.extend(block(&mut s));
        }
        let m = s.take_meter(7);
        assert!((m.pitch - 440.0).abs() < 12.0, "{m:?}");
        assert!((m.left - 0.3 / 2f32.sqrt()).abs() < 0.02, "{m:?}");
        assert!(m.seconds > 1.9, "{m:?}");
        // Two silent blocks while the first frames wait, then no gap.
        let start = sound.iter().position(|s| s.abs() > 0.01).unwrap();
        assert!(start <= VOICE_JITTER_FRAMES * VOICE_FRAME, "starts at {start}");
        assert!(step(&sound[start..]) < 0.08, "a click of {}", step(&sound[start..]));
    }

    #[test]
    fn lost_late_doubled_and_swapped_packets_leave_no_click() {
        let mut s = at_full();
        let mut sound = Vec::new();
        let all = packets(440.0, 0, 60);
        for k in 0..60usize {
            match k {
                20 | 41 | 42 => {}                                     // lost
                30 => {}                                               // comes one later
                31 => {
                    s.push(all[31].0, &all[31].1);
                    s.push(all[30].0, &all[30].1);
                }
                35 => {
                    s.push(all[35].0, &all[35].1);
                    s.push(all[35].0, &all[35].1);
                    assert!(!s.push(all[10].0, &all[10].1), "one from long ago");
                }
                _ => {
                    s.push(all[k].0, &all[k].1);
                }
            }
            sound.extend(block(&mut s));
        }
        let start = sound.iter().position(|s| s.abs() > 0.01).unwrap();
        assert!(step(&sound[start..]) < 0.12, "a click of {}", step(&sound[start..]));
        assert!(sound.iter().all(|s| s.is_finite() && s.abs() < 0.5));
    }

    #[test]
    fn a_voice_that_stops_fades_out_and_one_that_starts_over_is_heard() {
        let mut s = at_full();
        for (seq, data) in packets(300.0, 5000, 10) {
            s.push(seq, &data);
            block(&mut s);
        }
        let tail: Vec<f32> = (0..10).flat_map(|_| block(&mut s)).collect();
        assert!(s.silent());
        assert!(tail[8 * VOICE_FRAME..].iter().all(|s| *s == 0.0));
        assert!(step(&tail) < 0.1, "a click of {}", step(&tail));
        s.take_meter(1);
        // The same player rejoined: their numbers begin at 0 again.
        for (seq, data) in packets(300.0, 0, 20) {
            assert!(s.push(seq, &data));
            block(&mut s);
        }
        assert!(s.take_meter(1).seconds > 0.3);
    }

    #[test]
    fn a_pile_of_packets_never_grows_the_wait() {
        let mut s = at_full();
        for (seq, data) in packets(300.0, 0, 500) {
            s.push(seq, &data);
            assert!(s.waiting.len() <= VOICE_JITTER_MAX);
        }
        for seq in [0u16, 40_000, 3, 65_535, 12_345, 1] {
            s.push(seq, &packets(300.0, 0, 1)[0].1);
            block(&mut s);
            assert!(s.waiting.len() <= VOICE_JITTER_MAX);
        }
        assert!(!s.push(1, &[1, 2, 3]));
    }
}
