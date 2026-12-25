//! The voice codec: IMA ADPCM, 4 bits a sample. Every packet starts with the
//! predictor, so a lost one doesn't spoil the next.
use renge_core::mech::VOICE_FRAME;

/// Bytes of one packet: predictor, step index, a spare byte, the samples.
pub const PACKET: usize = 4 + VOICE_FRAME / 2;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// What both ends know after a sample.
#[derive(Clone, Copy, Default)]
struct State {
    value: i32,
    index: i32,
}

impl State {
    fn step(&mut self, code: u8) -> i32 {
        let step = STEPS[self.index as usize];
        let mut d = step >> 3;
        if code & 4 != 0 {
            d += step;
        }
        if code & 2 != 0 {
            d += step >> 1;
        }
        if code & 1 != 0 {
            d += step >> 2;
        }
        self.value = (self.value + if code & 8 != 0 { -d } else { d }).clamp(-32768, 32767);
        self.index = (self.index + MOVES[(code & 7) as usize]).clamp(0, 88);
        self.value
    }

    fn code(&self, sample: i32) -> u8 {
        let step = STEPS[self.index as usize];
        let mut d = sample - self.value;
        let mut code = 0;
        if d < 0 {
            code = 8;
            d = -d;
        }
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if d >= part {
                code |= bit;
                d -= part;
            }
        }
        code
    }
}

#[derive(Clone, Default)]
pub struct Encoder {
    state: State,
}

impl Encoder {
    pub fn encode(&mut self, frame: &[f32; VOICE_FRAME]) -> Vec<u8> {
        // (`as` turns NaN into 0 and saturates)
        let samples = frame.map(|s| (s * 32767.0) as i16 as i32);
        // A packet says where it starts, so it may as well start well: with
        // the step this sound needs, where the last one's doesn't fit (a
        // word that begins would overshoot, which is heard as a click).
        let start = &samples[..16];
        let need = start.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap_or(0);
        let index = STEPS.iter().position(|s| *s >= need).unwrap_or(88) as i32;
        let (packet, state, _) = [self.state, State { value: samples[0], index }]
            .map(|s| pack(s, &samples))
            .into_iter()
            .min_by_key(|(_, _, error)| *error)
            .expect("two of them");
        self.state = state;
        packet
    }
}

/// The packet of `samples` from `state` on, the state after it, and how far
/// off it is in all.
fn pack(mut state: State, samples: &[i32; VOICE_FRAME]) -> (Vec<u8>, State, i64) {
    let mut out = Vec::with_capacity(PACKET);
    out.extend_from_slice(&(state.value as i16).to_le_bytes());
    out.push(state.index as u8);
    out.push(0);
    let mut error = 0;
    for pair in samples.chunks_exact(2) {
        let mut byte = 0;
        for (k, s) in pair.iter().enumerate() {
            let code = state.code(*s);
            error += i64::from(state.step(code) - s).pow(2);
            byte |= code << (4 * k);
        }
        out.push(byte);
    }
    (out, state, error)
}

/// The sound of a packet; None when it isn't one.
pub fn decode(bytes: &[u8]) -> Option<[f32; VOICE_FRAME]> {
    if bytes.len() != PACKET || bytes[2] > 88 {
        return None;
    }
    let mut state = State { value: i16::from_le_bytes([bytes[0], bytes[1]]) as i32, index: bytes[2] as i32 };
    let mut out = [0.0; VOICE_FRAME];
    for (pair, byte) in out.chunks_exact_mut(2).zip(&bytes[4..]) {
        pair[0] = state.step(byte & 15) as f32 / 32768.0;
        pair[1] = state.step(byte >> 4) as f32 / 32768.0;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amp: f32, from: usize) -> [f32; VOICE_FRAME] {
        std::array::from_fn(|i| ((from + i) as f32 * hz * std::f32::consts::TAU / 16_000.0).sin() * amp)
    }

    #[test]
    fn a_tone_comes_back_close_to_what_went_in() {
        let mut enc = Encoder::default();
        let (mut signal, mut noise) = (0.0f64, 0.0f64);
        for k in 0..50 {
            let f = tone(300.0, 0.4, k * VOICE_FRAME);
            let packet = enc.encode(&f);
            assert_eq!(packet.len(), PACKET);
            let back = decode(&packet).unwrap();
            if k > 0 {
                for (a, b) in f.iter().zip(&back) {
                    signal += (a * a) as f64;
                    noise += ((a - b) * (a - b)) as f64;
                }
            }
        }
        let db = 10.0 * (signal / noise).log10();
        assert!(db > 25.0, "only {db:.1} dB above its noise");
    }

    #[test]
    fn a_packet_decodes_without_the_ones_before_it() {
        let mut enc = Encoder::default();
        let frames: Vec<_> = (0..10).map(|k| tone(500.0, 0.3, k * VOICE_FRAME)).collect();
        let packets: Vec<_> = frames.iter().map(|f| enc.encode(f)).collect();
        let back = decode(&packets[7]).unwrap();
        let worst = frames[7].iter().zip(&back).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 0.06, "off by {worst}");
    }

    #[test]
    fn nonsense_is_refused_or_harmless() {
        assert!(decode(&[]).is_none());
        assert!(decode(&[0; PACKET - 1]).is_none());
        assert!(decode(&[0; PACKET + 1]).is_none());
        assert!(decode(&[255; PACKET]).is_none(), "a step index past the table");
        let mut loud = [255; PACKET];
        loud[2] = 88;
        assert!(decode(&loud).unwrap().iter().all(|s| s.abs() <= 1.0));
        let mut enc = Encoder::default();
        let odd = enc.encode(&[f32::NAN; VOICE_FRAME]);
        assert!(decode(&odd).unwrap().iter().all(|s| s.is_finite()));
        let clipped = enc.encode(&[9.0; VOICE_FRAME]);
        assert!(decode(&clipped).unwrap().iter().all(|s| s.is_finite()));
    }
}
