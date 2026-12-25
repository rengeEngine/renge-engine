//! Opt-in Debug Logging & Debug Reporting.
//!
//! - Formats a scrubbed report from the always-on
//!   local ring buffer (`renge_core::log`), recent Output warnings/errors,
//!   the per-process diagnostics log, and optionally the latest crash report.
//!   Nothing is sent over the network until the user explicitly clicks
//!   **Send Report** (or uses offline **Copy Report** / **Save to File…**).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;


use egui::{Color32, RichText, Vec2};
use egui::{Align2, CornerRadius, Margin, Stroke};
use renge_core::log::{self as core_log, LogLine};
use renge_core::log::Level;
use renge_core::time::Instant;
use renge_engine::theme;

pub const DEFAULT_DEBUG_REPORT_URL: &str = "https://web.renge.invalid/__debug_log";

/// Whether reports can be sent, not only copied and saved: the default
/// address is upstream renge's, so only to one that was set.
fn can_send() -> bool {
    debug_report_url() != DEFAULT_DEBUG_REPORT_URL
}

const SEND_BATCH_MAX_BYTES: usize = 56 * 1024;
const SEND_BATCH_MAX_LINES: usize = 180;
const CRASH_MAX_LINES: usize = 120;
const DIAG_TAIL_LINES_NORMAL: usize = 40;
const DIAG_TAIL_LINES_VERBOSE: usize = 80;
const OUTPUT_TAIL_LINES_NORMAL: usize = 40;
const OUTPUT_TAIL_LINES_VERBOSE: usize = 80;

/// Resolves the Desktop debug report endpoint (`RENGE_DEBUG_REPORT_URL` or default).
pub fn debug_report_url() -> String {
    resolve_debug_report_url(std::env::var("RENGE_DEBUG_REPORT_URL").ok().as_deref())
}

pub fn resolve_debug_report_url(env_override: Option<&str>) -> String {
    match env_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => url.to_string(),
        None => DEFAULT_DEBUG_REPORT_URL.to_string(),
    }
}

// ------------------------------------------------------------------ Web JS bridge



pub fn web_is_enabled() -> bool {
    false
}

/// Whether debug logging is currently enabled (live JS bridge on Web; persisted
/// setting on Desktop).
pub fn is_debug_logging_enabled() -> bool {
    {
        renge_core::renge_settings::debug_logging()
    }
}

/// Toggles opt-in debug logging for the current platform.
pub fn set_debug_logging_enabled(enabled: bool, tag: Option<&str>) {
    {
        let _ = tag;
        renge_core::renge_settings::set_bool("debug_logging", enabled);
        renge_core::renge_settings::flush();
        core_log::record_debug(
            "config",
            if enabled {
                "verbose debug logging enabled"
            } else {
                "verbose debug logging disabled"
            },
        );
    }
}

// ------------------------------------------------------------------ Desktop report assembly

pub fn latest_crash_report() -> Option<(String, String)> {
    latest_crash_report_in(&renge_core::crash::dir())
}

pub fn latest_crash_report_in(dir: &std::path::Path) -> Option<(String, String)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.len() > 16
                && n.ends_with(".txt")
                && n.as_bytes()[..8].iter().all(u8::is_ascii_digit)
                && n.as_bytes()[8] == b'-'
        })
        .collect();
    files.sort();
    let newest = files.pop()?;
    let name = newest.file_name()?.to_string_lossy().into_owned();
    let raw = std::fs::read_to_string(&newest).ok()?;
    let truncated: Vec<&str> = raw.lines().take(CRASH_MAX_LINES).collect();
    let body = core_log::scrub_secrets(&truncated.join("\n"));
    Some((name, body))
}

fn read_diagnostics_tail(verbose: bool) -> String {
    let Some(path) = renge_core::diagnostics::path() else {
        return String::new();
    };
    read_diag_file_tail(path, verbose)
}

fn read_diag_file_tail(path: &std::path::Path, verbose: bool) -> String {
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let limit = if verbose { DIAG_TAIL_LINES_VERBOSE } else { DIAG_TAIL_LINES_NORMAL };
    let filtered: Vec<&str> = text
        .lines()
        .filter(|l| {
            verbose
                || l.contains(" WARN ")
                || l.contains(" ERROR ")
                || l.contains("renge::crash")
                || l.contains("renge::gpu")
                || l.contains("renge::mem")
        })
        .collect();
    let start = filtered.len().saturating_sub(limit);
    core_log::scrub_secrets(&filtered[start..].join("\n"))
}

fn crash_pid_from_name(crash_name: &str) -> Option<&str> {
    let stem = crash_name.strip_suffix(".txt")?;
    let (_, pid) = stem.rsplit_once('-')?;
    (!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit())).then_some(pid)
}

fn read_previous_session_diag_tail_in(
    diag_dir: &std::path::Path,
    current_log: Option<&std::path::Path>,
    crash_name: Option<&str>,
    verbose: bool,
) -> String {
    let entries = std::fs::read_dir(diag_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());

    let chosen = if let Some(name) = crash_name {
        let Some(pid) = crash_pid_from_name(name) else {
            return String::new();
        };
        let suffix = format!("-{pid}.log");
        entries
            .filter(|p| {
                current_log != Some(p.as_path())
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("renge-") && n.ends_with(&suffix))
            })
            .max()
    } else {
        // OS out-of-memory kills terminate the process before a crash
        // `.txt` can be written. Fall back to the most recent prior session
        // log when it contains warnings, errors, or memory telemetry so
        // those stay diagnosable.
        entries
            .filter(|p| {
                current_log != Some(p.as_path())
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("renge-") && n.ends_with(".log"))
            })
            .max()
    };
    let Some(path) = chosen else {
        return String::new();
    };
    let tail = read_diag_file_tail(&path, verbose);
    if crash_name.is_none()
        && !verbose
        && !tail.lines().any(|l| {
            l.contains(" WARN ")
                || l.contains(" ERROR ")
                || l.contains("renge::crash")
                || l.contains("renge::mem")
        })
    {
        return String::new();
    }
    tail
}

fn read_previous_session_diag_tail(crash_name: Option<&str>, verbose: bool) -> String {
    let Some(current) = renge_core::diagnostics::path() else {
        return String::new();
    };
    let Some(dir) = current.parent() else {
        return String::new();
    };
    read_previous_session_diag_tail_in(dir, Some(current), crash_name, verbose)
}

fn format_output_tail(output: &[LogLine], verbose: bool) -> String {
    let limit = if verbose { OUTPUT_TAIL_LINES_VERBOSE } else { OUTPUT_TAIL_LINES_NORMAL };
    let filtered: Vec<String> = output
        .iter()
        .filter(|l| verbose || matches!(l.level, Level::Warn | Level::Error | Level::System))
        .map(|l| {
            let lv = match l.level {
                Level::Info => "info",
                Level::Warn => "warn",
                Level::Error => "error",
                Level::System => "system",
            };
            format!("{} [{lv}] {}", l.at, l.text)
        })
        .collect();
    let start = filtered.len().saturating_sub(limit);
    core_log::scrub_secrets(&filtered[start..].join("\n"))
}

/// Builds a complete, scrubbed Desktop debug report ready for preview, copy, save, or POST.
pub fn build_desktop_report(
    sid: &str,
    note: &str,
    output: &[LogLine],
    crash: Option<&(String, String)>,
) -> String {
    let verbose = renge_core::renge_settings::debug_logging();
    let output_tail = format_output_tail(output, verbose);
    let diag_tail = read_diagnostics_tail(verbose);
    let prev_diag_tail = read_previous_session_diag_tail(crash.map(|(name, _)| name.as_str()), verbose);
    let crash_block = crash.map(|(name, body)| format!("file={name}\n{body}"));

    let mut sections: Vec<(&str, &str)> = Vec::new();
    if !output_tail.is_empty() {
        sections.push(("output", &output_tail));
    }
    if !diag_tail.is_empty() {
        sections.push(("diag", &diag_tail));
    }
    if !prev_diag_tail.is_empty() {
        sections.push(("prev_diag", &prev_diag_tail));
    }
    if let Some(ref c) = crash_block {
        sections.push(("crash", c));
    }
    let note_opt = (!note.trim().is_empty()).then_some(note);
    core_log::debug_snapshot(sid, note_opt, &sections)
}

fn post_report_batches(url: &str, report: &str) -> Result<(), String> {
    let scrubbed = core_log::scrub_secrets(report);
    let batches = core_log::chunk_report_payload(&scrubbed, SEND_BATCH_MAX_BYTES, SEND_BATCH_MAX_LINES);
    if batches.is_empty() {
        return Err("Report is empty".into());
    }
    let agent = renge_account::http::agent_with_config(
        ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .user_agent(concat!("renge/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .build(),
    );

    for batch in batches {
        let resp = agent
            .post(url)
            .header("Content-Type", "text/plain; charset=utf-8")
            .send(batch.as_bytes())
            .map_err(|e| format!("Network error: {e}"))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("Server returned HTTP {status}"));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ Modal & Crash Banner state

#[derive(Default)]
enum SendState {
    #[default]
    Idle,
    Sending {
        report_id: String,
        rx: Receiver<Result<(), String>>,
    },
    Sent {
        report_id: String,
    },
    Failed {
        report_id: String,
        error: String,
    },
}

#[derive(Default)]
pub struct DebugReportDialog {
    pub open: bool,
    pub tag: String,
    pub note: String,
    pub include_crash: bool,
    pub preview_expanded: bool,
    pub unseen_crashes: Vec<String>,
    pub crash_banner_dismissed: bool,
    latest_crash: Option<(String, String)>,
    cached_preview: String,
    preview_dirty: bool,
    send_state: SendState,
    save_rx: Option<Receiver<Result<PathBuf, String>>>,
    feedback: Option<(String, Instant)>,
}

impl DebugReportDialog {
    pub fn note_unseen_crashes(&mut self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.unseen_crashes = lines;
            self.crash_banner_dismissed = false;
            self.include_crash = true;
        }
    }

    pub fn open_dialog(&mut self, include_crash_by_default: bool) {
        self.open = true;
        self.preview_dirty = true;
        {
            self.latest_crash = latest_crash_report();
            self.include_crash = self.latest_crash.is_some()
                && (include_crash_by_default || !self.unseen_crashes.is_empty());
        }
    }

    pub fn is_sending(&self) -> bool {
        {
            matches!(self.send_state, SendState::Sending { .. }) || self.save_rx.is_some()
        }
    }

    fn set_feedback(&mut self, msg: impl Into<String>) {
        self.feedback = Some((msg.into(), Instant::now()));
    }

    fn copy_text(ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_string());
    }

    fn poll_background(&mut self) {
        {
            if let SendState::Sending { report_id, rx } = &self.send_state {
                if let Ok(res) = rx.try_recv() {
                    let id = report_id.clone();
                    self.send_state = match res {
                        Ok(()) => {
                            core_log::record_debug("report", &format!("sent debug report id={id}"));
                            SendState::Sent { report_id: id }
                        }
                        Err(error) => SendState::Failed { report_id: id, error },
                    };
                }
            }
            if let Some(rx) = &self.save_rx {
                if let Ok(res) = rx.try_recv() {
                    self.save_rx = None;
                    match res {
                        Ok(path) => self.set_feedback(format!("Saved to {}", path.display())),
                        Err(e) if e == "cancelled" => {}
                        Err(e) => self.set_feedback(format!("Save failed: {e}")),
                    }
                }
            }
        }
        if let Some((_, at)) = &self.feedback {
            if at.elapsed().as_secs_f32() > 4.0 {
                self.feedback = None;
            }
        }
    }

    /// Shows the non-intrusive Desktop crash notice banner (if unseen crashes exist)
    /// and the floating Send Debug Report dialog (if open).
    pub fn show(&mut self, ctx: &egui::Context, output: &[LogLine]) {
        self.poll_background();
        if self.is_sending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        self.show_crash_notice(ctx);

        if !self.open {
            return;
        }

        let screen = ctx.content_rect();
        let safe = screen.shrink(12.0);
        let max_w = (screen.width() - 24.0).clamp(280.0, 560.0);
        let max_h = (screen.height() - 40.0).clamp(240.0, 620.0);
        let def_pos = egui::pos2(
            (screen.center().x - max_w * 0.5).max(safe.min.x),
            (screen.center().y - (max_h * 0.5).min(200.0)).max(safe.min.y),
        );
        let mut open = true;
        egui::Window::new("Send Debug Report")
        .id(egui::Id::new("renge_debug_report_modal"))
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .movable(true)
        .constrain_to(safe)
        .default_width(max_w)
        .default_pos(def_pos)
        .max_width(max_w)
        .max_height(max_h)
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(theme::panel())
                .stroke(egui::Stroke::new(1.0, theme::divider()))
                .inner_margin(egui::Margin::same(12)),
        )
        .show(ctx, |ui| {
            {
                self.desktop_body(ui, ctx, output);
            }
        });
        if !open {
            self.open = false;
        }
    }

    fn show_crash_notice(&mut self, ctx: &egui::Context) {
        if self.unseen_crashes.is_empty() || self.crash_banner_dismissed || self.open {
            return;
        }
        let count = self.unseen_crashes.len();
        let label = if count == 1 {
            "Renge Engine crashed in the previous session."
        } else {
            "Renge Engine crashed in a previous session."
        };
        egui::Area::new(egui::Id::new("renge_crash_notice"))
            .anchor(Align2::RIGHT_TOP, Vec2::new(-12.0, 56.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(38, 28, 30))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(175, 72, 78)))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(label).color(Color32::from_rgb(245, 214, 216)).size(12.5));
                            ui.add_space(6.0);
                            if ui.button("Crash Report…").clicked() {
                                self.crash_banner_dismissed = true;
                                self.open_dialog(true);
                            }
                            if ui
                                .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false))
                                .on_hover_text("Dismiss")
                                .clicked()
                            {
                                self.crash_banner_dismissed = true;
                            }
                        });
                    });
            });
    }


    fn desktop_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, output: &[LogLine]) {
        let meta = core_log::boot_meta();
        let mut verbose = renge_core::renge_settings::debug_logging();
        let entry_count = core_log::debug_entry_count();

        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Nothing is uploaded automatically. Copy the report below or save it to a file to share it.",
                )
                .size(12.0)
                .color(theme::text_dim()),
            );
            ui.add_space(6.0);

            egui::Frame::new()
                .fill(theme::panel_dark())
                .stroke(Stroke::new(1.0, theme::divider()))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Version: {}  ·  Platform: {}  ·  Buffered entries: {}",
                            meta.version, meta.platform, entry_count
                        ))
                        .size(11.5)
                        .monospace(),
                    );
                    ui.label(
                        RichText::new(format!("GPU: {}", meta.gpu))
                            .size(11.5)
                            .monospace()
                            .color(theme::text_dim()),
                    );
                });

            ui.add_space(8.0);
            if ui
                .checkbox(
                    &mut verbose,
                    "Verbose Debug Logging (saved locally; zero network traffic until Send Report)",
                )
                .changed()
            {
                set_debug_logging_enabled(verbose, None);
                self.preview_dirty = true;
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Tag / Username:");
                let te = ui.add(
                    egui::TextEdit::singleline(&mut self.tag)
                        .desired_width(180.0)
                        .hint_text("optional (e.g. Discord handle)"),
                );
                if te.changed() {
                    let clean = core_log::sanitize_tag(&self.tag);
                    if clean != self.tag {
                        self.tag = clean;
                    }
                    self.preview_dirty = true;
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Note (optional):");
                let te = ui.add(
                    egui::TextEdit::singleline(&mut self.note)
                        .desired_width(ui.available_width().max(180.0))
                        .hint_text("Brief note about what happened…"),
                );
                if te.changed() {
                    self.preview_dirty = true;
                }
            });

            if let Some((ref crash_name, _)) = self.latest_crash {
                ui.add_space(4.0);
                if ui
                    .checkbox(&mut self.include_crash, format!("Include latest crash report ({crash_name})"))
                    .changed()
                {
                    self.preview_dirty = true;
                }
            }


            ui.add_space(10.0);
            let sending = matches!(self.send_state, SendState::Sending { .. });
            let mut copied_feedback: Option<String> = None;

            ui.horizontal_wrapped(|ui| {
                let send_btn = egui::Button::new(
                    RichText::new(if sending { "Sending…" } else { "Send Report" }).strong().color(theme::text_on(theme::accent())),
                )
                .fill(theme::accent());
                if can_send() && ui.add_enabled(!sending, send_btn).clicked() {
                    let crash_opt = self.include_crash.then_some(self.latest_crash.as_ref()).flatten();
                    let report_id = core_log::generate_report_id(&self.tag);
                    let payload = build_desktop_report(&report_id, &self.note, output, crash_opt);
                    let url = debug_report_url();
                    let (tx, rx) = std::sync::mpsc::channel();
                    let wake = ctx.clone();
                    let _ = std::thread::Builder::new()
                        .name("debug-report-send".into())
                        .spawn(move || {
                            let res = post_report_batches(&url, &payload);
                            let _ = tx.send(res);
                            wake.request_repaint();
                        });
                    self.send_state = SendState::Sending { report_id, rx };
                }

                if ui.button("Copy Report").clicked() {
                    let crash_opt = self.include_crash.then_some(self.latest_crash.as_ref()).flatten();
                    let sid = core_log::generate_report_id(&self.tag);
                    let payload = build_desktop_report(&sid, &self.note, output, crash_opt);
                    Self::copy_text(ctx, &payload);
                    copied_feedback = Some(format!("Copied scrubbed report ({} bytes)", payload.len()));
                }

                if ui
                    .add_enabled(self.save_rx.is_none(), egui::Button::new("Save to File…"))
                    .clicked()
                {
                    let crash_opt = self.include_crash.then_some(self.latest_crash.as_ref()).flatten();
                    let sid = core_log::generate_report_id(&self.tag);
                    let payload = build_desktop_report(&sid, &self.note, output, crash_opt);
                    let default_name = format!("renge-debug-{sid}.txt");
                    let dialog = rfd::AsyncFileDialog::new()
                        .add_filter("Text report", &["txt", "log"])
                        .set_file_name(default_name);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let wake = ctx.clone();
                    let _ = std::thread::Builder::new()
                        .name("debug-report-save".into())
                        .spawn(move || {
                            let res = match pollster::block_on(dialog.save_file()) {
                                Some(handle) => {
                                    let p = handle.path().to_path_buf();
                                    std::fs::write(&p, payload.as_bytes())
                                        .map(|()| p)
                                        .map_err(|e| e.to_string())
                                }
                                None => Err("cancelled".into()),
                            };
                            let _ = tx.send(res);
                            wake.request_repaint();
                        });
                    self.save_rx = Some(rx);
                }


                if ui.button("Open Logs Folder").clicked() {
                    if let Err(e) = renge_core::diagnostics::open_folder() {
                        copied_feedback = Some(format!("Could not open logs folder: {e}"));
                    }
                }
            });

            if let Some(msg) = copied_feedback {
                self.set_feedback(msg);
            }

            // Status / result banner
            ui.add_space(6.0);
            let mut copied_id_msg: Option<String> = None;
            match &self.send_state {
                SendState::Idle => {}
                SendState::Sending { report_id, .. } => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Sending debug report {report_id}…"));
                    });
                }
                SendState::Sent { report_id } => {
                    let id_copy = report_id.clone();
                    egui::Frame::new()
                        .fill(Color32::from_rgb(24, 44, 32))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(66, 152, 96)))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Report sent! ID:")
                                        .color(Color32::from_rgb(160, 235, 180)),
                                );
                                ui.label(
                                    RichText::new(&id_copy)
                                        .monospace()
                                        .strong()
                                        .color(Color32::WHITE),
                                );
                                if ui.small_button("Copy ID").clicked() {
                                    Self::copy_text(ctx, &id_copy);
                                    copied_id_msg = Some(format!("Copied Report ID: {id_copy}"));
                                }
                            });
                        });
                }
                SendState::Failed { report_id, error } => {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(48, 24, 26))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(175, 72, 78)))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Could not send report {report_id}: {error}. Use Copy Report or Save to File… instead."
                                ))
                                .size(12.0)
                                .color(Color32::from_rgb(245, 200, 204)),
                            );
                        });
                }
            }
            if let Some(msg) = copied_id_msg {
                self.set_feedback(msg);
            }

            if let Some((msg, _)) = &self.feedback {
                ui.add_space(4.0);
                ui.label(RichText::new(msg).size(12.0).color(Color32::from_rgb(130, 220, 155)));
            }

            ui.add_space(8.0);
            if self.preview_dirty {
                let crash_opt = self.include_crash.then_some(self.latest_crash.as_ref()).flatten();
                let preview_id = if self.tag.is_empty() {
                    "preview".to_string()
                } else {
                    format!("{}-xxxx", core_log::sanitize_tag(&self.tag))
                };
                self.cached_preview = build_desktop_report(&preview_id, &self.note, output, crash_opt);
                self.preview_dirty = false;
            }
            ui.horizontal(|ui| {
                let header = egui::CollapsingHeader::new("Preview scrubbed report")
                    .default_open(self.preview_expanded)
                    .show(ui, |ui| {
                        self.preview_expanded = true;
                        let mut text = self.cached_preview.clone();
                        egui::ScrollArea::vertical()
                            .id_salt("desktop_debug_preview_scroll")
                            .max_height(220.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .interactive(false),
                                );
                            });
                    });
                if header.header_response.clicked() {
                    self.preview_dirty = true;
                }
                if ui.small_button("Refresh").clicked() {
                    self.latest_crash = latest_crash_report();
                    self.preview_dirty = true;
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_report_url_uses_env_override_or_default() {
        assert_eq!(resolve_debug_report_url(None), DEFAULT_DEBUG_REPORT_URL);
        assert_eq!(resolve_debug_report_url(Some("   ")), DEFAULT_DEBUG_REPORT_URL);
        assert_eq!(
            resolve_debug_report_url(Some("http://127.0.0.1:8088/__debug_log")),
            "http://127.0.0.1:8088/__debug_log"
        );
    }

    #[test]
    fn latest_crash_report_picks_newest_and_scrubs_secrets() {
        let dir = std::env::temp_dir().join(format!("renge-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("20260101-010000-111.txt"), "older crash").unwrap();
        std::fs::write(
            dir.join("20260102-020000-222.txt"),
            "panic in thread 'main'\nCookie: .RENGESECURITY=verysecret",
        )
        .unwrap();
        std::fs::write(dir.join(".shown"), "20260101-010000-111.txt\n").unwrap();

        let (name, body) = latest_crash_report_in(&dir).expect("should find newest crash");
        assert_eq!(name, "20260102-020000-222.txt");
        assert!(body.contains("panic in thread 'main'"));
        assert!(!body.contains("verysecret"));
        assert!(body.contains("Cookie: [REDACTED]"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_desktop_report_includes_header_output_errors_and_crash_scrubbed() {
        let output = vec![
            LogLine {
                at: "12:00:00.000".into(),
                level: Level::Error,
                text: "Script error with _|WARNING:-DO-NOT-SHARE-THIS_SECRET123".into(),
            },
            LogLine {
                at: "12:00:01.000".into(),
                level: Level::Warn,
                text: "Physics warning".into(),
            },
        ];
        let crash = ("20260102-020000-222.txt".to_string(), "panic at foo.rs:42".to_string());
        let report = build_desktop_report("nat-1a2b", "happened in Play", &output, Some(&crash));
        assert!(report.starts_with("[nat-1a2b] [boot] platform="));
        assert!(report.contains("sid=nat-1a2b"));
        assert!(report.contains("[nat-1a2b] [note] happened in Play"));
        assert!(report.contains("[REDACTED_RENGESECURITY]"));
        assert!(!report.contains("SECRET123"));
        assert!(report.contains("Physics warning"));
        assert!(report.contains("[nat-1a2b] [crash] panic at foo.rs:42"));
    }

    #[test]
    fn crash_session_diag_tail_finds_matching_pid_log() {
        let dir = std::env::temp_dir().join(format!("renge-prev-diag-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prev = dir.join("renge-20261214-085300-000-26503.log");
        let cur = dir.join("renge-20261214-085321-000-27000.log");
        std::fs::write(
            &prev,
            "2026-12-14T08:53:01Z INFO renge::gpu \"GPU: Intel HD Graphics 4000\"\n\
             2026-12-14T08:53:17Z ERROR renge::gpu \"out of GPU memory: In Device::create_buffer\"\n",
        )
        .unwrap();
        std::fs::write(&cur, "2026-12-14T08:53:21Z INFO Renge Engine \"boot\"\n").unwrap();

        let tail = read_previous_session_diag_tail_in(&dir, Some(&cur), Some("20261214-155318-26503.txt"), false);
        assert!(tail.contains("Intel HD Graphics 4000"));
        assert!(tail.contains("In Device::create_buffer"));

        // Without a crash file, fall back to the newest prior session log
        // when it contains errors, warnings, or mem telemetry.
        let killed_tail = read_previous_session_diag_tail_in(&dir, Some(&cur), None, false);
        assert!(killed_tail.contains("In Device::create_buffer"));

        for name in [Some("unknown.txt"), Some("crash-123.txt"), Some("crash-27000.txt")] {
            assert!(read_previous_session_diag_tail_in(&dir, Some(&cur), name, false).is_empty());
        }

        // A clean prior session with only GPU boot INFO should not pollute `prev_diag`
        // when there is no crash file.
        let clean = dir.join("renge-20261214-085310-000-26999.log");
        std::fs::write(
            &clean,
            "2026-12-14T08:53:10Z INFO renge::gpu \"GPU: Apple A13 GPU\"\n",
        )
        .unwrap();
        assert!(read_previous_session_diag_tail_in(&dir, Some(&cur), None, false).is_empty());

        // Memory telemetry (`renge::mem`) is retained in non-verbose tails.
        let mem = dir.join("renge-20261214-085315-000-26998.log");
        std::fs::write(
            &mem,
            "2026-12-14T08:53:15Z INFO renge::mem \"[mem] heartbeat: footprint=950 MiB, avail=210 MiB\"\n",
        )
        .unwrap();
        let mem_tail = read_previous_session_diag_tail_in(&dir, Some(&cur), None, false);
        assert!(mem_tail.contains("footprint=950 MiB"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_report_modal_is_draggable_by_title_bar() {
        let ctx = egui::Context::default();
        let mut state = DebugReportDialog::default();
        state.open = true;
        let id = egui::Id::new("renge_debug_report_modal");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 800.0));

        let mut run = |raw: egui::RawInput| {
            let mut r = raw;
            r.screen_rect = Some(screen);
            let mut out = ctx.run_ui(r, |ui| {
                state.show(ui.ctx(), &[]);
            });
            out.textures_delta.clear();
            ctx.memory(|m| m.area_rect(id)).expect("modal area rect")
        };

        // Two frames so egui settles the initial window size and rect.
        let _ = run(egui::RawInput::default());
        let before = run(egui::RawInput::default());
        let start = egui::pos2(before.center().x, before.min.y + 12.0);
        let end = start + Vec2::new(140.0, 80.0);

        let mut press = egui::RawInput::default();
        press.events.push(egui::Event::PointerMoved(start));
        press.events.push(egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run(press);

        let mut drag = egui::RawInput::default();
        drag.events.push(egui::Event::PointerMoved(end));
        let _ = run(drag);

        let mut release = egui::RawInput::default();
        release.events.push(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let after = run(release);

        assert!(
            (after.min.x - before.min.x) > 100.0 && (after.min.y - before.min.y) > 50.0,
            "expected Send Debug Report modal to move when dragged: before={before:?} after={after:?}"
        );
    }
}
