//! Shaders that took the graphics driver down. gpu_health.rs starts the app
//! again when the driver is lost; the shader that did it must not do it again,
//! so each is on trial for its first frames, and what was drawn when the driver
//! went is written down for the next start.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Times a shader may be there when the driver goes before it's left out.
const ALLOWED: u32 = 2;
/// Times the program may end in its first frames without being closed: more,
/// since something else can have ended it.
const CUTS: u32 = 3;
/// Seconds after which what happened no longer counts: a driver that went for
/// some other reason doesn't leave a game's shaders out for good.
const FORGET: u64 = 24 * 60 * 60;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Record {
    /// Times it was drawn when the driver went.
    losses: u32,
    /// Times the program ended in its first frames without being closed.
    cuts: u32,
    /// When it last did, in seconds since 1970.
    at: u64,
}

#[derive(Default)]
struct Trials {
    path: Option<PathBuf>,
    /// By the hash of the shader's code.
    records: HashMap<u64, Record>,
    /// Being compiled or in their first frames.
    on_trial: HashSet<u64>,
    /// Drawn this run.
    drawn: HashSet<u64>,
    now: u64,
}

impl Trials {
    /// A shader still on trial in the file is one whose run ended before it
    /// was over: that counts as once.
    fn read(path: PathBuf, now: u64) -> Trials {
        let mut t = Trials { now, ..Default::default() };
        for line in std::fs::read_to_string(&path).unwrap_or_default().lines().take(1000) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let &[key, losses, cuts, at, ref trial @ ..] = &words[..] else { continue };
            let (Ok(key), Ok(losses), Ok(cuts), Ok(at)) = (u64::from_str_radix(key, 16), losses.parse(), cuts.parse::<u32>(), at.parse::<u64>()) else { continue };
            if at <= now && now - at < FORGET {
                t.records.insert(key, Record { losses, cuts: cuts.saturating_add(u32::from(!trial.is_empty())), at });
            }
        }
        t.path = Some(path);
        t
    }

    fn write(&self) {
        let Some(path) = &self.path else { return };
        let keys: HashSet<&u64> = self.records.keys().chain(&self.on_trial).collect();
        let mut lines: Vec<String> = keys
            .into_iter()
            .map(|k| {
                let trial = self.on_trial.contains(k);
                let r = self.records.get(k).copied().unwrap_or(Record { at: self.now, ..Default::default() });
                format!("{k:016x} {} {} {}{}\n", r.losses, r.cuts, if trial { self.now } else { r.at }, if trial { " trial" } else { "" })
            })
            .collect();
        lines.sort();
        if lines.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, lines.concat());
    }

    fn blocked(&self, key: u64) -> bool {
        self.records.get(&key).is_some_and(|r| r.losses >= ALLOWED || r.cuts >= CUTS)
    }

    fn begin(&mut self, key: u64) {
        if self.drawn.insert(key) && self.on_trial.insert(key) {
            self.write();
        }
    }

    fn passed(&mut self, key: u64) {
        if self.on_trial.remove(&key) {
            if let Some(r) = self.records.get_mut(&key) {
                r.cuts = 0;
                if r.losses == 0 {
                    self.records.remove(&key);
                }
            }
            self.write();
        }
    }

    fn forgive(&mut self, key: u64) {
        if self.records.remove(&key).is_some() {
            self.write();
        }
    }

    /// The program is being closed: nobody's fault.
    fn closed(&mut self) {
        if !std::mem::take(&mut self.on_trial).is_empty() {
            self.records.retain(|_, r| r.losses + r.cuts > 0);
            self.write();
        }
    }

    fn lost(&mut self) {
        for key in std::mem::take(&mut self.drawn) {
            let r = self.records.entry(key).or_default();
            // (one that never got through its first frames did it)
            r.losses += if self.on_trial.remove(&key) { ALLOWED } else { 1 };
            r.at = self.now;
        }
        self.write();
    }
}

fn with<R>(f: impl FnOnce(&mut Trials) -> R) -> R {
    static ALL: OnceLock<Mutex<Trials>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        Mutex::new(if cfg!(test) {
            Trials::default()
        } else {
            Trials::read(renge_core::paths::state().join("renge").join("shaders-on-trial"), now())
        })
    });
    let mut t = all.lock().unwrap_or_else(|e| e.into_inner());
    t.now = now();
    f(&mut t)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether the shader took the driver down before.
pub fn blocked(key: u64) -> bool {
    with(|t| t.blocked(key))
}

/// The shader is about to reach the driver.
pub fn begin(key: u64) {
    with(|t| t.begin(key));
}

/// The shader drew its first frames without harm.
pub fn passed(key: u64) {
    with(|t| t.passed(key));
}

/// Somebody turned the shader off and on: it may try again.
pub fn forgive(key: u64) {
    with(|t| t.forgive(key));
}

/// The program is ending as it should (render_thread.rs).
pub fn closed() {
    with(Trials::closed);
}

/// The graphics driver is gone (gpu_health.rs).
pub fn device_lost() {
    with(Trials::lost);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_that_takes_the_driver_down_is_left_out_next_time() {
        let path = std::env::temp_dir().join(format!("renge-shaders-on-trial-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let day = std::cell::Cell::new(0);
        let run = |f: &dyn Fn(&mut Trials)| {
            let mut t = Trials::read(path.clone(), 1_000_000 + day.get() * FORGET);
            f(&mut t);
        };
        // One gets through its first frames before the driver goes, one doesn't.
        run(&|t| {
            t.begin(1);
            t.passed(1);
            t.begin(2);
            t.lost();
        });
        // (once is chance, twice isn't)
        run(&|t| {
            assert!(!t.blocked(1) && t.blocked(2));
            t.begin(1);
            t.passed(1);
            t.lost();
        });
        run(&|t| {
            assert!(t.blocked(1) && t.blocked(2));
            t.forgive(2);
        });
        // The whole program went with the driver, again and again, in the shader's first frames.
        for _ in 0..CUTS {
            run(&|t| {
                assert!(!t.blocked(3));
                t.begin(3);
            });
        }
        run(&|t| assert!(!t.blocked(2) && t.blocked(3)));
        // Closing it early once does no harm.
        run(&|t| t.begin(4));
        run(&|t| {
            t.begin(4);
            t.passed(4);
        });
        run(&|t| assert!(!t.records.contains_key(&4)));
        // Closed as it should be, however early and often.
        for _ in 0..5 {
            run(&|t| {
                assert!(!t.blocked(5));
                t.begin(5);
                t.closed();
            });
        }
        day.set(2);
        run(&|t| assert!(!t.blocked(1) && !t.blocked(3)));
        std::fs::write(&path, "rubbish\n\u{0} 1\nffffffffffffffffff 3 3 3\n12 many 1 1\n12 1 1 99999999999999999999\n").unwrap();
        run(&|t| assert!(t.records.is_empty()));
        let _ = std::fs::remove_file(&path);
    }
}
