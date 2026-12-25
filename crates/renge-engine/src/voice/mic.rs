//! The microphone. It has a thread of its own that opens the device, turns
//! what comes from it into 16 kHz mono frames and closes it again when the
//! [`Mic`] is dropped. Only [`super::Client::step`] makes one.
//!
//! RENGE_FAKE_MIC takes the device's place, for tests and for machines
//! without a microphone: a pitch in Hz, a .wav file (played over and over),
//! `none` (no microphone) or `unplug:SECONDS` (it is pulled out). With `on:`
//! before it, it starts switched on, for runs without a window to click in.
use super::{Frame, SILENCE};
use renge_core::mech::*;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const ON: &str = "on:";

/// What stands in for the device.
#[derive(Clone, Debug, PartialEq)]
pub enum Fake {
    Tone(f32),
    /// Sound at [`VOICE_RATE`].
    Sound(Arc<Vec<f32>>),
    /// No microphone.
    None,
    /// A tone, then the device is gone.
    Unplug(f32),
    Failed(String),
}

impl Fake {
    pub fn from_env() -> Option<Self> {
        let spec = std::env::var("RENGE_FAKE_MIC").ok().filter(|v| !v.is_empty())?;
        Some(Self::parse(spec.strip_prefix(ON).unwrap_or(&spec)))
    }

    /// The fake microphone (never a real one) starts switched on.
    pub fn starts_on() -> bool {
        std::env::var("RENGE_FAKE_MIC").is_ok_and(|v| v.starts_with(ON))
    }

    fn parse(spec: &str) -> Self {
        if spec == "none" {
            return Self::None;
        }
        if let Some(seconds) = spec.strip_prefix("unplug:").and_then(|s| s.parse().ok()) {
            return Self::Unplug(seconds);
        }
        if let Some(hz) = spec.parse().ok().filter(|hz: &f32| hz.is_finite()) {
            return Self::Tone(hz.clamp(0.0, 7000.0));
        }
        match sound_file(spec) {
            Ok(sound) => Self::Sound(Arc::new(sound)),
            Err(e) => Self::Failed(format!("RENGE_FAKE_MIC: {spec}: {e}")),
        }
    }
}

fn sound_file(path: &str) -> Result<Vec<f32>, String> {
    let bytes = Arc::new(std::fs::read(path).map_err(|e| e.to_string())?);
    let pcm = crate::audio::decode_pcm(&bytes)?;
    let mut sound = Vec::new();
    let mut to = Resampler::new(pcm.rate);
    let n = pcm.chans.iter().map(Vec::len).min().unwrap_or(0);
    let mono: Vec<f32> =
        (0..n).map(|i| pcm.chans.iter().map(|c| c[i]).sum::<f32>() / pcm.chans.len() as f32).collect();
    to.push(&mono, |s| sound.push(s));
    if sound.is_empty() {
        return Err("there is no sound in it".into());
    }
    Ok(sound)
}


#[derive(Default)]
struct Shared {
    frames: VecDeque<Frame>,
    /// The device is open.
    live: bool,
    /// Why there is no sound, when that is over for good.
    failed: Option<String>,
    /// Something the player should know, though it may still work.
    warning: Option<String>,
    /// When sound last came in, and when some that wasn't plain zeros did.
    heard: Option<Instant>,
    alive: Option<Instant>,
}

pub struct Mic {
    shared: Arc<Mutex<Shared>>,
    /// Dropped with the Mic, which ends the thread and closes the device.
    _stop: Sender<()>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl Mic {
    /// Opens `device` (None: the system's own choice) in the background.
    pub fn open(device: Option<String>, fake: Option<Fake>) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (stop, stopped) = channel();
        let theirs = Arc::clone(&shared);
        let spawned = std::thread::Builder::new().name("renge-mic".into()).spawn(move || {
            let result = match fake {
                Some(fake) => pretend(fake, &theirs, &stopped),
                None => record(device, &theirs, &stopped),
            };
            let mut s = lock(&theirs);
            s.live = false;
            s.frames.clear();
            s.failed = result.err();
        });
        if let Err(e) = spawned {
            lock(&shared).failed = Some(format!("The microphone can't be used: {e}"));
        }
        Self { shared, _stop: stop }
    }

    pub fn live(&self) -> bool {
        lock(&self.shared).live
    }

    pub fn failed(&self) -> Option<String> {
        lock(&self.shared).failed.clone()
    }

    pub fn warning(&self) -> Option<String> {
        lock(&self.shared).warning.clone()
    }

    pub fn take(&self) -> VecDeque<Frame> {
        std::mem::take(&mut lock(&self.shared).frames)
    }
}

/// Cuts sound into frames for the game.
struct Framer {
    shared: Arc<Mutex<Shared>>,
    frame: Frame,
    at: usize,
}

impl Framer {
    fn new(shared: &Arc<Mutex<Shared>>) -> Self {
        Self { shared: Arc::clone(shared), frame: SILENCE, at: 0 }
    }

    fn push(&mut self, sample: f32) {
        self.frame[self.at] = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
        self.at += 1;
        if self.at == VOICE_FRAME {
            self.at = 0;
            let mut s = lock(&self.shared);
            s.frames.push_back(self.frame);
            if s.frames.len() > VOICE_MIC_QUEUE {
                s.frames.pop_front();
            }
        }
    }
}

fn pretend(fake: Fake, shared: &Arc<Mutex<Shared>>, stopped: &Receiver<()>) -> Result<(), String> {
    let (tone, until) = match &fake {
        Fake::None => return Err(NO_MIC.into()),
        Fake::Failed(why) => return Err(why.clone()),
        Fake::Sound(_) => (0.0, None),
        Fake::Tone(hz) => (*hz, None),
        Fake::Unplug(seconds) => (440.0, Some((seconds.max(0.0) * VOICE_RATE as f32) as u64)),
    };
    lock(shared).live = true;
    let mut framer = Framer::new(shared);
    let start = Instant::now();
    let mut n = 0u64;
    let mut phase = 0.0f32;
    loop {
        let due = (start.elapsed().as_secs_f64() * VOICE_RATE as f64) as u64;
        while n < due {
            if until.is_some_and(|end| n >= end) {
                return Err(GONE.into());
            }
            let sample = match &fake {
                Fake::Sound(sound) => sound[(n % sound.len() as u64) as usize],
                _ => {
                    phase = (phase + tone / VOICE_RATE as f32).fract();
                    (phase * std::f32::consts::TAU).sin() * 0.3
                }
            };
            framer.push(sample);
            n += 1;
        }
        match stopped.recv_timeout(Duration::from_millis(5)) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return Ok(()),
        }
    }
}

const NO_MIC: &str = "No microphone was found.";
const GONE: &str = "The microphone was unplugged.";

/// The names of the microphones there are. Slow on some systems.
pub fn devices(fake: Option<Fake>) -> Vec<String> {
    match fake {
        Some(Fake::None) => Vec::new(),
        Some(_) => vec!["Test microphone".into()],
        None => real_devices(),
    }
}



use device::{real_devices, record};

mod device {
    use super::*;
    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use rodio::cpal::{self, ErrorKind, FromSample, SampleFormat, SizedSample};

    /// Where the player lets this program use the microphone.
    const ALLOW: &str = if cfg!(target_os = "macos") {
        "System Settings > Privacy & Security > Microphone"
    } else if cfg!(windows) {
        "Settings > Privacy & security > Microphone"
    } else {
        "your system's sound settings"
    };

    /// No device is touched with RENGE_NO_AUDIO, nor by unit tests.
    fn off() -> bool {
        cfg!(test) || std::env::var_os("RENGE_NO_AUDIO").is_some_and(|v| !v.is_empty() && v != "0")
    }

    pub fn real_devices() -> Vec<String> {
        if off() {
            return Vec::new();
        }
        let Ok(all) = cpal::default_host().input_devices() else { return Vec::new() };
        let mut names: Vec<String> = Vec::new();
        for device in all {
            if let Ok(d) = device.description() {
                if !names.iter().any(|n| n == d.name()) {
                    names.push(d.name().to_string());
                }
            }
        }
        names
    }

    fn plain(e: &cpal::Error) -> String {
        match e.kind() {
            ErrorKind::PermissionDenied => {
                format!("This app may not use the microphone. Allow it in {ALLOW}.")
            }
            ErrorKind::DeviceBusy => "Another app is using the microphone.".into(),
            ErrorKind::DeviceNotAvailable => GONE.into(),
            ErrorKind::HostUnavailable => NO_MIC.into(),
            _ => format!("The microphone can't be used: {e}"),
        }
    }

    pub fn record(name: Option<String>, shared: &Arc<Mutex<Shared>>, stopped: &Receiver<()>) -> Result<(), String> {
        if off() {
            return Err("The microphone can't be used: sound is turned off.".into());
        }
        let host = cpal::default_host();
        let mut device = None;
        let mut missing = None;
        if let Some(name) = &name {
            device = host
                .input_devices()
                .ok()
                .and_then(|mut all| all.find(|d| d.description().is_ok_and(|d| d.name() == name)));
            if device.is_none() {
                missing = Some(format!("{name} isn't connected. Using the system's microphone."));
                lock(shared).warning.clone_from(&missing);
            }
        }
        let device = device.or_else(|| host.default_input_device()).ok_or(NO_MIC)?;
        let config = device.default_input_config().map_err(|e| plain(&e))?;
        let format = config.sample_format();
        let config = config.config();
        let build = match format {
            SampleFormat::I8 => stream::<i8>,
            SampleFormat::I16 => stream::<i16>,
            SampleFormat::I24 => stream::<cpal::I24>,
            SampleFormat::I32 => stream::<i32>,
            SampleFormat::U8 => stream::<u8>,
            SampleFormat::U16 => stream::<u16>,
            SampleFormat::U32 => stream::<u32>,
            SampleFormat::F32 => stream::<f32>,
            SampleFormat::F64 => stream::<f64>,
            other => return Err(format!("The microphone can't be used: its sound is {other}.")),
        };
        let stream = build(&device, config, shared).map_err(|e| plain(&e))?;
        stream.play().map_err(|e| plain(&e))?;
        let opened = Instant::now();
        lock(shared).live = true;
        loop {
            match stopped.recv_timeout(Duration::from_millis(50)) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return Ok(()),
            }
            let mut s = lock(shared);
            if let Some(why) = s.failed.take() {
                return Err(why);
            }
            let quiet = |since: Option<Instant>| since.unwrap_or(opened).elapsed().as_secs_f64() > VOICE_BLOCKED_S;
            if quiet(s.alive) {
                return Err("The microphone stopped working.".into());
            }
            if quiet(s.heard) {
                s.warning = Some(format!(
                    "The microphone is silent. Check that it isn't muted and that this app may use it ({ALLOW})."
                ));
            } else if s.heard.is_some() {
                s.warning.clone_from(&missing);
            }
        }
    }

    fn stream<T>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        shared: &Arc<Mutex<Shared>>,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels).max(1);
        let mut to = Resampler::new(config.sample_rate);
        let mut framer = Framer::new(shared);
        let mut mono = Vec::new();
        let (sound, errors) = (Arc::clone(shared), Arc::clone(shared));
        device.build_input_stream(
            config,
            move |data: &[T], _| {
                mono.clear();
                mono.extend(data.chunks_exact(channels).map(|frame| {
                    frame.iter().map(|s| <f32 as FromSample<T>>::from_sample_(*s)).sum::<f32>() / channels as f32
                }));
                {
                    let mut s = lock(&sound);
                    let now = Instant::now();
                    s.alive = Some(now);
                    if mono.iter().any(|s| *s != 0.0) {
                        s.heard = Some(now);
                    }
                }
                to.push(&mono, |s| framer.push(s));
            },
            move |e| match e.kind() {
                // (the system moved to another device by itself; a glitch)
                ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => {}
                _ => lock(&errors).failed = Some(plain(&e)),
            },
            None,
        )
    }
}

/// Any sample rate to [`VOICE_RATE`]: a windowed sinc, which also keeps out
/// what is too high for it.
pub struct Resampler {
    /// Input samples per output one.
    step: f64,
    /// Where the next output sample lies in `buf`.
    at: f64,
    buf: Vec<f32>,
    /// Half of the filter, `STEPS` values an input sample.
    kernel: Vec<f32>,
    half: usize,
}

const STEPS: usize = 32;

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let step = f64::from(rate.clamp(1000, 768_000)) / f64::from(VOICE_RATE);
        // (a little under half the lower rate)
        let cut = (1.0 / step).min(1.0) * 0.92;
        let half = (12.0 / cut).ceil() as usize;
        let kernel = (0..=half * STEPS + 1)
            .map(|i| {
                let x = i as f64 / STEPS as f64;
                let t = (x / half as f64).min(1.0);
                let window = 0.42 + 0.5 * (std::f64::consts::PI * t).cos() + 0.08 * (std::f64::consts::TAU * t).cos();
                let a = std::f64::consts::PI * x * cut;
                (cut * window * if a == 0.0 { 1.0 } else { a.sin() / a }) as f32
            })
            .collect();
        Self { step, at: half as f64, buf: vec![0.0; half], kernel, half }
    }

    pub fn push(&mut self, input: &[f32], mut out: impl FnMut(f32)) {
        self.buf.extend(input.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
        while self.at + self.half as f64 + 1.0 < self.buf.len() as f64 {
            let from = (self.at - self.half as f64).ceil().max(0.0) as usize;
            let to = (self.at + self.half as f64).floor() as usize;
            let mut sum = 0.0;
            for (i, s) in self.buf[from..=to].iter().enumerate() {
                let x = ((from + i) as f64 - self.at).abs() as f32 * STEPS as f32;
                let k = x as usize;
                let t = x - k as f32;
                sum += s * (self.kernel[k] * (1.0 - t) + self.kernel[k + 1] * t);
            }
            out(sum);
            self.at += self.step;
        }
        let done = (self.at - self.half as f64).floor().max(0.0) as usize;
        self.buf.drain(..done.min(self.buf.len()));
        self.at -= done as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resampled(rate: u32, hz: f32) -> Vec<f32> {
        let mut to = Resampler::new(rate);
        let mut out = Vec::new();
        let input: Vec<f32> =
            (0..rate).map(|i| (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5).collect();
        // (in odd pieces, as devices give them)
        for piece in input.chunks(441) {
            to.push(piece, |s| out.push(s));
        }
        out
    }

    #[test]
    fn every_sample_rate_becomes_16_khz() {
        for rate in [8000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
            let out = resampled(rate, 440.0);
            assert!((15_900..=16_000).contains(&out.len()), "{rate}: {} samples", out.len());
            let rises = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
            assert!((434..=441).contains(&rises), "{rate}: {rises} Hz");
            let level = super::super::gate::rms(&out[1000..15_000]);
            assert!((level - 0.3535).abs() < 0.01, "{rate}: level {level}");
        }
        // 12 kHz is too high for 16 kHz sound and must not come back as 4.
        let level = super::super::gate::rms(&resampled(48_000, 12_000.0)[1000..15_000]);
        assert!(level < 0.002, "{level}");
    }

    fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed().as_secs() < 20, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_fake_microphone_makes_frames_until_dropped() {
        let mic = Mic::open(None, Some(Fake::Tone(1000.0)));
        let mut frames = Vec::new();
        wait("no sound", || {
            frames.extend(mic.take());
            frames.len() > 5
        });
        assert!(mic.live() && mic.failed().is_none());
        assert!((super::super::gate::rms(&frames[3]) - 0.212).abs() < 0.01);
        let shared = Arc::clone(&mic.shared);
        drop(mic);
        wait("still open", || !lock(&shared).live && Arc::strong_count(&shared) == 1);
    }

    #[test]
    fn a_missing_or_unplugged_microphone_says_so() {
        let mic = Mic::open(None, Some(Fake::None));
        wait("no message", || mic.failed().is_some());
        assert_eq!(mic.failed().unwrap(), NO_MIC);
        let mic = Mic::open(None, Some(Fake::Unplug(0.1)));
        wait("no message", || mic.failed().is_some());
        assert_eq!(mic.failed().unwrap(), GONE);
        assert!(!mic.live());
        // The real one is out of reach here.
        let mic = Mic::open(Some("Any".into()), None);
        wait("no message", || mic.failed().is_some());
        assert!(devices(None).is_empty());
    }

    #[test]
    fn a_fake_is_a_pitch_a_file_or_a_fault() {
        assert_eq!(Fake::parse("440"), Fake::Tone(440.0));
        assert_eq!(Fake::parse("none"), Fake::None);
        assert_eq!(Fake::parse("unplug:2.5"), Fake::Unplug(2.5));
        assert!(matches!(Fake::parse("/no/such/file.wav"), Fake::Failed(_)));
        // One second of a 500 Hz tone, 22050 Hz, stereo, 16 bit.
        let mut wav = Vec::new();
        let data: Vec<u8> = (0..22_050)
            .flat_map(|i| {
                let s = ((i as f32 * 500.0 * std::f32::consts::TAU / 22_050.0).sin() * 16_000.0) as i16;
                [s.to_le_bytes(), s.to_le_bytes()].concat()
            })
            .collect();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 2, 0]);
        wav.extend(22_050u32.to_le_bytes());
        wav.extend((22_050u32 * 4).to_le_bytes());
        wav.extend([4, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        let path = std::env::temp_dir().join(format!("renge-fake-mic-{}.wav", std::process::id()));
        std::fs::write(&path, wav).unwrap();
        let fake = Fake::parse(path.to_str().unwrap());
        std::fs::remove_file(&path).unwrap();
        let Fake::Sound(sound) = fake else { panic!("{fake:?}") };
        assert!((15_900..=16_000).contains(&sound.len()));
        let rises = sound.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((490..=501).contains(&rises), "{rises}");
    }
}
