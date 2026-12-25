//! From the voices' 16 kHz to the 48 kHz that sound is mixed at.
use renge_core::mech::*;

/// Output samples for each one at [`VOICE_RATE`].
pub const UP: usize = 3;
/// Input samples one output sample is made of.
const TAPS: usize = 16;
/// Input samples made at a time: 5 ms.
pub const BLOCK: usize = VOICE_FRAME / 4;

pub struct Up {
    kernel: [[f32; TAPS]; UP],
    sound: [[f32; 2]; TAPS + BLOCK],
    ready: Vec<[f32; 2]>,
    at: usize,
}

impl Default for Up {
    fn default() -> Self {
        Self {
            kernel: std::array::from_fn(phase),
            sound: [[0.0; 2]; TAPS + BLOCK],
            ready: Vec::with_capacity(BLOCK * UP),
            at: 0,
        }
    }
}

impl Up {
    /// The next pair at 48 kHz; `more` adds the sound at [`VOICE_RATE`] to
    /// the silence it is given.
    pub fn next(&mut self, more: impl FnOnce(&mut [[f32; 2]])) -> [f32; 2] {
        if self.at >= self.ready.len() {
            self.fill(more);
        }
        self.at += 1;
        self.ready[self.at - 1]
    }

    /// Whether the next one asks for more.
    pub fn empty(&self) -> bool {
        self.at >= self.ready.len()
    }

    fn fill(&mut self, more: impl FnOnce(&mut [[f32; 2]])) {
        self.sound.copy_within(BLOCK.., 0);
        self.sound[TAPS..].fill([0.0; 2]);
        more(&mut self.sound[TAPS..]);
        self.ready.clear();
        self.at = 0;
        for i in 1..=BLOCK {
            for kernel in &self.kernel {
                let mut sum = [0.0; 2];
                for (k, s) in kernel.iter().zip(&self.sound[i..]) {
                    sum[0] += k * s[0];
                    sum[1] += k * s[1];
                }
                self.ready.push(sum);
            }
        }
    }
}

/// The weights for the output sample `p` thirds of the way between two
/// input ones: a windowed sinc.
fn phase(p: usize) -> [f32; TAPS] {
    let mut k: [f32; TAPS] = std::array::from_fn(|i| {
        let x = i as f32 - (TAPS / 2 - 1) as f32 - p as f32 / UP as f32;
        let sinc = if x.abs() < 1e-6 { 1.0 } else { (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x) };
        let w = (std::f32::consts::FRAC_PI_2 * x / (TAPS / 2) as f32).cos().max(0.0);
        sinc * w * w
    });
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|k| *k /= sum);
    k
}
