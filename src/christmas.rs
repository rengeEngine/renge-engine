//! December easter egg: Christmas icon switch, falling snow overlay, and a
//! tiny embedded Santa "Ho! Ho! Ho!" + sleighbells audio clip.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use egui::{Color32, Pos2};

/// True during December (local clock), except under `RENGE_DETERMINISTIC`
/// so automated checks stay stable year-round.
/// `RENGE_CHRISTMAS=1` / `0` overrides for local testing.
pub fn is_active() -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    *ACTIVE.get_or_init(|| {
        if renge_core::deterministic() {
            return false;
        }
        if let Some(v) = std::env::var_os("RENGE_CHRISTMAS") {
            return v != "0" && !v.is_empty();
        }
        use chrono::Datelike;
        chrono::Local::now().month() == 12
    })
}

struct Flake {
    x: f32,
    y: f32,
    vy: f32,
    radius: f32,
    phase: f32,
    sway: f32,
    alpha: u8,
}

static SNOW_ACTIVE: AtomicBool = AtomicBool::new(false);
static SNOW: Mutex<Vec<Flake>> = Mutex::new(Vec::new());
static RNG_STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0xDEC2_5C1A_5A47_A001);

fn next_f32() -> f32 {
    let mut x = RNG_STATE.load(Ordering::Relaxed);
    loop {
        let mut n = x ^ (x << 13);
        n ^= n >> 7;
        n ^= n << 17;
        match RNG_STATE.compare_exchange_weak(x, n, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return ((n >> 40) as f32) / ((1u32 << 24) as f32),
            Err(cur) => x = cur,
        }
    }
}

/// Triggered when clicking the Christmas logo: spawns falling snow from the
/// top of the window and plays the Santa "Ho! Ho! Ho!" + sleighbells chime.
pub fn trigger(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let w = rect.width().max(320.0);

    if let Ok(mut flakes) = SNOW.lock() {
        const MAX_FLAKES: usize = 200;
        let add = 85usize.min(MAX_FLAKES.saturating_sub(flakes.len()));
        flakes.reserve(add);
        for _ in 0..add {
            let depth = next_f32(); // 0 = far/small/slow, 1 = near/large/fast
            flakes.push(Flake {
                x: rect.left() + next_f32() * w,
                y: rect.top() - 8.0 - next_f32() * 220.0,
                vy: 55.0 + depth * 95.0,
                radius: 1.6 + depth * 3.0,
                phase: next_f32() * std::f32::consts::TAU,
                sway: 14.0 + (1.0 - depth * 0.4) * 24.0,
                alpha: (155.0 + depth * 95.0) as u8,
            });
        }
        SNOW_ACTIVE.store(!flakes.is_empty(), Ordering::Relaxed);
    }

    ctx.request_repaint();

    play_santa_and_bells();
}

/// Renders and steps falling snow particles when active; a single relaxed
/// atomic check (zero allocations / repaints) when idle.
pub fn paint_overlay(ctx: &egui::Context) {
    if !SNOW_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
    let t = ctx.input(|i| i.time) as f32;
    let rect = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("christmas_snow_overlay"),
    ));

    let Ok(mut flakes) = SNOW.lock() else {
        return;
    };
    flakes.retain_mut(|f| {
        f.y += f.vy * dt;
        let dx = (t * (1.2 + f.radius * 0.15) + f.phase).sin() * f.sway * dt;
        f.x += dx;

        if f.y > rect.bottom() + f.radius + 4.0 {
            return false;
        }
        if f.y >= rect.top() - f.radius * 2.0 {
            // Fade gently near the bottom edge.
            let fade = ((rect.bottom() - f.y) / 70.0).clamp(0.0, 1.0);
            let a = (f.alpha as f32 * fade) as u8;
            if a > 2 {
                let pos = Pos2::new(f.x, f.y);
                // Soft icy halo so flakes stay crisp on both dark and light themes.
                painter.circle_filled(
                    pos,
                    f.radius + 1.1,
                    Color32::from_rgba_unmultiplied(150, 200, 245, a / 3),
                );
                painter.circle_filled(pos, f.radius, Color32::from_rgba_unmultiplied(255, 255, 255, a));
            }
        }
        true
    });

    if flakes.is_empty() {
        flakes.shrink_to_fit();
        SNOW_ACTIVE.store(false, Ordering::Relaxed);
    } else {
        ctx.request_repaint();
    }
}

const CHRISTMAS_AUDIO_OGG: &[u8] = include_bytes!("../assets/audio/christmas-hohoho.ogg");

static AUDIO_PLAYING: AtomicBool = AtomicBool::new(false);

fn decode_santa_audio() -> Result<rodio::Decoder<std::io::Cursor<&'static [u8]>>, rodio::decoder::DecoderError> {
    rodio::Decoder::builder()
        .with_data(std::io::Cursor::new(CHRISTMAS_AUDIO_OGG))
        .with_byte_len(CHRISTMAS_AUDIO_OGG.len() as u64)
        .build()
}

fn play_santa_and_bells() {
    if AUDIO_PLAYING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("renge-christmas-sfx".into())
        .spawn(|| {
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    AUDIO_PLAYING.store(false, Ordering::Release);
                }
            }
            let _guard = Guard;

            let Ok(source) = decode_santa_audio() else {
                return;
            };
            let Ok(mut sink) = rodio::DeviceSinkBuilder::open_default_sink() else {
                return;
            };
            sink.log_on_drop(false);
            let player = rodio::Player::connect_new(sink.mixer());
            player.append(source);
            player.sleep_until_end();
        });
    if spawned.is_err() {
        AUDIO_PLAYING.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_santa_audio_decodes() {
        {
            use rodio::Source;
            let dec = decode_santa_audio().expect("embedded christmas-hohoho.ogg should decode");
            assert_eq!(dec.channels().get(), 1);
            assert_eq!(dec.sample_rate().get(), 32_000);
            let mut count = 0usize;
            let mut peak = 0.0f32;
            for s in dec {
                assert!(s.is_finite());
                peak = peak.max(s.abs());
                count += 1;
            }
            assert!(count > 32_000, "clip too short: {count} samples");
            assert!(peak > 0.1, "clip unexpectedly quiet: {peak}");
        }
    }
}
