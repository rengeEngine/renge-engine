//! Frame-time driven viewport quality: Studio's automatic graphics level as
//! observed on Windows, mapped to this renderer's passes.

const MAX_LEVEL: u8 = 21;
const START_LEVEL: u8 = 5;
const HISTORY: usize = 32;
// The Windows stepped profile is 34 ms through level 13, then
// ramps to the 19 ms endpoint at level 16.
const TARGET_MS: [f32; 21] = [
    34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 34., 29., 24., 19., 19., 19., 19.,
    19., 19.,
];
/// Where the renderer's own time is known, every level is for 60 frames a
/// second (the profile above lets the lower ones run at 30).
const TIMED_TARGET_MS: f32 = 19.0;
/// The most rendering that still fits a 60 Hz refresh.
const REFRESH_MS: f32 = 15.5;
/// Frames not counted after a change of level: new targets and shaders.
const SETTLE_FRAMES: u8 = 3;
/// How much of the picture's width and height is drawn before a level is given
/// up, on screens dense enough not to show it (`dense_screen`).
const SHARPNESS: [f32; 3] = [1.0, 0.9, 0.8];

/// The scale to draw at for the chosen one. Pixels drawn beyond the screen's
/// own smooth edges, and a dense screen (Retina, `ppp` 2) has them already:
/// the Ultra preset's 150% drew 4410x2868 in full screen on a MacBook.
pub fn supersampling(chosen: f32, ppp: f32) -> f32 {
    chosen.min((renge_core::mech::SUPERSAMPLE_DENSITY / ppp.max(0.1)).max(1.0))
}
/// The last level before full shading, several times dearer: a quick climb
/// stops here.
const LAST_LIGHT_LEVEL: u8 = 14;
/// Saved levels from before this were learned against 30 frames a second, or
/// without the renderer's own time.
const SAVED_VERSION: u64 = 2;
const DRAW_DISTANCE: [f32; 21] = [
    500., 800., 1200., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 1600., 2200., 3000.,
    4000., 6000., 10000., 100000., 100000., 100000., 100000.,
];
const SPRITE_QUALITY: [u8; 21] = [
    0, 0, 0, 0, 0, 0, 1, 2, 3, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile(u8);

impl Profile {
    /// The profile of quality level `level` (1..=21).
    pub fn at(level: u8) -> Self {
        Self(level.clamp(1, MAX_LEVEL))
    }
    pub fn level(self) -> u8 {
        self.0
    }
    pub fn distance(self) -> f32 {
        DRAW_DISTANCE[usize::from(self.0 - 1)]
    }
    /// Small-part screen-size cull radius in viewport pixels.
    /// Studio 0.748: `max(0.05, low + (high - low) * min(level / 21, 1)) / 1080`
    /// where `0.05` is the floor clamp, `1.0` is the
    /// high-level pixel cutoff, and `low = 8.0` is the desktop profile override
    /// (`4.0` built-in default).
    pub fn lod_radius_pixels(self, height: u32) -> f32 {
        let cutoff = (8.0 + (1.0 - 8.0) * f32::from(self.0) / f32::from(MAX_LEVEL)).max(0.05);
        0.5 * cutoff * height as f32 / 1080.0
    }
    /// Small-caster cull radius in shadow-map texels: a caster whose
    /// bounding radius covers fewer texels of a sun cascade's tile is not
    /// drawn into it. [verified: Studio 0.748
    /// `FrameRateManager::getCullPixelsOverTargetHeightShadowMap(chart)` =
    /// `max(0.05, 8 + (2 - 8) * level / 21) / chart`, built-in
    /// CullPixelsShadowMapLow 8 and High 2, called with the cascade's
    /// atlas chart size by `ShadowCascadeDispatchView::reset`]; halved
    /// into a radius as lod_radius_pixels does (an estimate, as there).
    pub fn shadow_cull_texels(self) -> f32 {
        0.5 * (8.0 + (2.0 - 8.0) * f32::from(self.0) / f32::from(MAX_LEVEL)).max(0.05)
    }
    pub fn detail(self) -> f32 {
        match self.0 {
            1..=6 => 0.0,
            7..=14 => 1.0,
            _ => 2.0,
        }
    }
    pub fn samples(self) -> u32 {
        match self.0 {
            1..=16 => 1,
            // (Apple's chips take 4 about as fast as 2, and 4's shaders are
            // built at the start: 2's took a 1.7 s frame to build)
            17 if !cfg!(target_vendor = "apple") => 2,
            _ => 4,
        }
    }
    pub fn bounced_light(self) -> &'static str {
        if self.0 >= 20 { "medium" } else { "low" }
    }

    pub fn ssao(self) -> bool {
        self.0 >= 20
    }
    pub fn reflections(self) -> bool {
        self.0 >= 20
    }
    pub fn haze(self) -> &'static str {
        match self.0 { 20.. => "high", 12.. => "medium", _ => "low" }
    }
    pub fn contact_shadows(self) -> bool {
        self.0 >= 20
    }
    pub fn shadow_tile_divisor(self) -> u32 {
        match self.0 {
            1..=3 => 0,
            4..=5 => 4,
            6..=13 => 2,
            _ => 1,
        }
    }
    pub fn grass(self) -> usize {
        // (weak-GPU mode: off below level 4, where sun shadows start)
        if self.0 <= 3 && renge_core::renge_settings::weak_gpu() {
            2
        } else if self.0 <= 6 {
            1
        } else {
            0
        }
    }
    pub fn bloom(self) -> bool {
        self.0 >= 6
    }
    /// Studio post-FX quality tier:
    /// L1..7 = 0, L8..11 = 1, L12..15 = 2, L16..21 = 3.
    pub fn post_fx_tier(self) -> u8 {
        match self.0 {
            1..=7 => 0,
            8..=11 => 1,
            12..=15 => 2,
            _ => 3,
        }
    }
    pub fn clouds(self) -> bool {
        self.0 >= 11
    }

    pub fn depth_of_field(self) -> bool {
        self.post_fx_tier() >= 3
    }
    pub fn sun_rays(self) -> bool {
        self.post_fx_tier() >= 3
    }
    pub fn particle_budget(self) -> usize {
        let sprite = usize::from(SPRITE_QUALITY[usize::from(self.0 - 1)]);
        renge_core::mech::FX_PARTICLES_MAX * (sprite + 3) / 20
    }
    /// Maximum summed viewport-clipped particle quad area per frame (`1.0` =
    /// one full screen of blended fragment overdraw). Prevents fill-rate
    /// collapse when the camera moves inside or very close to dense particle
    /// clouds (e.g. stacked `Fire` or high-rate `ParticleEmitter` balls)
    /// while leaving normal scenes untouched.
    pub fn particle_overdraw_budget(self) -> f32 {
        let t = f32::from(SPRITE_QUALITY[usize::from(self.0 - 1)]) / 17.0;
        if renge_core::renge_settings::weak_gpu() {
            20.0 + 60.0 * t
        } else {
            20.0 + 100.0 * t
        }
    }
}

/// Particle screen-area overdraw budget when manual quality mode is active
/// (`FrameIn::quality == None`).
pub fn default_particle_overdraw_budget() -> f32 {
    if renge_core::renge_settings::weak_gpu() {
        96.0
    } else {
        128.0
    }
}

struct History {
    data: [f32; HISTORY],
    count: usize,
    next: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            data: [0.0; HISTORY],
            count: 0,
            next: 0,
        }
    }
}

impl History {
    fn push(&mut self, value: f32) {
        self.data[self.next] = value;
        self.next = (self.next + 1) % HISTORY;
        self.count = (self.count + 1).min(HISTORY);
    }

    fn mean(&self) -> f32 {
        self.data[..self.count].iter().sum::<f32>() / self.count as f32
    }

    fn variance(&self) -> f32 {
        let average = self.mean();
        self.data[..self.count]
            .iter()
            .map(|value| (value - average).powi(2))
            .sum::<f32>()
            / self.count.saturating_sub(1).max(1) as f32
    }
}

pub struct Automatic {
    level: u8,
    times: History,
    averages: History,
    render_times: History,
    up_delay: u16,
    down_delay: u16,
    over_budget: u8,
    /// Frames still left out after a change: the first build what it needs.
    settling: u8,
    backoff: u16,
    last_up: bool,
    step_hill: [f32; 21],
    /// Which of `SHARPNESS`.
    softer: usize,
    dense_screen: bool,
    gpu_key: Option<String>,
    /// The open place (`enter_place`): its document and the key its level is saved under.
    place: Option<(u64, Option<String>)>,
}

const AUTO_QUALITY_KEY: &str = "auto_quality_level";
/// Places whose learned level is kept, most recent first.
const SAVED_PLACES: usize = 24;

fn saved_now(saved: &serde_json::Value) -> bool {
    saved.get("version").and_then(|v| v.as_u64()) == Some(SAVED_VERSION)
}

/// The levels learned on `gpu`, a place key each, most recent first.
fn saved_places(gpu: &str) -> Vec<(String, u8)> {
    let Some(saved) = renge_core::renge_settings::saved_value(AUTO_QUALITY_KEY) else {
        return Vec::new();
    };
    if saved.get("gpu").and_then(|v| v.as_str()) != Some(gpu) || !saved_now(&saved) {
        return Vec::new();
    }
    let places = saved.get("places").and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or_default();
    places
        .iter()
        .filter_map(|p| {
            let level = u8::try_from(p.get(1)?.as_u64()?).ok().filter(|l| (1..=MAX_LEVEL).contains(l))?;
            Some((p.get(0)?.as_str()?.to_owned(), level))
        })
        .collect()
}

/// The highest quality level Automatic and the Play slider reach.
pub fn max_auto_level() -> u8 {
    MAX_LEVEL
}

/// `RenderSettings.FrameRateManager` (`Enum.FramerateManagerMode`) values.
pub const FRM_AUTOMATIC: u32 = 0;
pub const FRM_ON: u32 = 1;
pub const FRM_OFF: u32 = 2;

/// `RenderSettings.EditQualityLevel` (`Enum.QualityLevel`) sentinel values.
pub const QUALITY_LEVEL_AUTOMATIC: u32 = 0;
pub const QUALITY_LEVEL_MAX: u32 = MAX_LEVEL as u32;

/// Resolved viewport quality choice for a single frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualitySelection {
    /// Profile passed to the renderer (`None` = Manual mode honoring renge's
    /// individual Performance settings).
    pub profile: Option<Profile>,
    /// True when the automatic FRM ladder should observe this frame's timing
    /// and adjust its level.
    pub observe_auto: bool,
    /// Upper quality level ceiling for the automatic FRM ladder.
    pub auto_cap: u8,
}

/// Resolves the active Edit-mode viewport quality from Studio Settings
/// (`RenderSettings.EditQualityLevel`, `FrameRateManager`, `AutoFRMLevel`),
/// renge's Performance quality mode (`automatic` vs `manual`), the current
/// FRM ladder level, and the platform automatic ceiling.
///
/// - Explicit `EditQualityLevel` `1..=20` (`Level 01`..`Level 20`) is strictly
///   honored: pinned fixed when `FrameRateManager` is `Automatic` or `Off`, or
///   used as the FRM ceiling when `FrameRateManager` is explicitly `On`.
/// - `EditQualityLevel == Automatic (0)` runs Automatic FRM unless
///   `FrameRateManager == Off`, in which case Manual mode is used.
/// - `EditQualityLevel == Level 21` (the Studio schema default) defers to
///   `FrameRateManager` (`Off` -> Manual, `On` -> Automatic FRM,
///   `Automatic` -> renge's Performance quality setting).
pub fn resolve_editor_quality(
    edit_quality_level: u32,
    frame_rate_manager: u32,
    auto_frm_level: u8,
    renge_quality_automatic: bool,
    auto_level: u8,
    platform_auto_cap: u8,
) -> QualitySelection {
    let base_cap = platform_auto_cap.clamp(1, MAX_LEVEL).min(auto_frm_level.clamp(1, MAX_LEVEL));
    match edit_quality_level {
        // Explicit fixed Editor Quality Level (Level 01 .. Level 20).
        1..=20 => {
            let level = edit_quality_level as u8;
            if frame_rate_manager == FRM_ON {
                let cap = base_cap.min(level);
                QualitySelection {
                    profile: Some(Profile::at(auto_level.min(cap))),
                    observe_auto: true,
                    auto_cap: cap,
                }
            } else {
                QualitySelection {
                    profile: Some(Profile::at(level)),
                    observe_auto: false,
                    auto_cap: level,
                }
            }
        }
        // Explicit Automatic Editor Quality Level.
        QUALITY_LEVEL_AUTOMATIC => {
            if frame_rate_manager == FRM_OFF {
                QualitySelection {
                    profile: None,
                    observe_auto: false,
                    auto_cap: base_cap,
                }
            } else {
                QualitySelection {
                    profile: Some(Profile::at(auto_level.min(base_cap))),
                    observe_auto: true,
                    auto_cap: base_cap,
                }
            }
        }
        // Level 21 (the Studio schema default when untouched).
        _ => match frame_rate_manager {
            FRM_OFF => QualitySelection {
                profile: None,
                observe_auto: false,
                auto_cap: base_cap,
            },
            FRM_ON => QualitySelection {
                profile: Some(Profile::at(auto_level.min(base_cap))),
                observe_auto: true,
                auto_cap: base_cap,
            },
            _ => {
                if renge_quality_automatic {
                    QualitySelection {
                        profile: Some(Profile::at(auto_level.min(base_cap))),
                        observe_auto: true,
                        auto_cap: base_cap,
                    }
                } else {
                    QualitySelection {
                        profile: None,
                        observe_auto: false,
                        auto_cap: base_cap,
                    }
                }
            }
        },
    }
}

/// Resolves Play-mode viewport quality from `UserGameSettings.SavedQualityLevel`,
/// `RenderSettings.FrameRateManager`, `AutoFRMLevel`, renge's Performance
/// quality mode, and the platform automatic ceiling.
pub fn resolve_play_quality(
    saved_quality: Option<u8>,
    frame_rate_manager: u32,
    auto_frm_level: u8,
    renge_quality_automatic: bool,
    auto_level: u8,
    platform_auto_cap: u8,
) -> QualitySelection {
    let base_cap = platform_auto_cap.clamp(1, MAX_LEVEL).min(auto_frm_level.clamp(1, MAX_LEVEL));
    if let Some(level) = saved_quality {
        return match level {
            0 => QualitySelection {
                profile: Some(Profile::at(auto_level.min(base_cap))),
                observe_auto: true,
                auto_cap: base_cap,
            },
            1..=9 => QualitySelection {
                profile: cap_profile(Some(Profile::at(level * 2)), platform_auto_cap),
                observe_auto: false,
                auto_cap: base_cap,
            },
            _ => QualitySelection {
                profile: cap_profile(Some(Profile::at(MAX_LEVEL)), platform_auto_cap),
                observe_auto: false,
                auto_cap: base_cap,
            },
        };
    }
    match frame_rate_manager {
        FRM_OFF => QualitySelection {
            profile: None,
            observe_auto: false,
            auto_cap: base_cap,
        },
        FRM_ON => QualitySelection {
            profile: Some(Profile::at(auto_level.min(base_cap))),
            observe_auto: true,
            auto_cap: base_cap,
        },
        _ if renge_quality_automatic => QualitySelection {
            profile: Some(Profile::at(auto_level.min(base_cap))),
            observe_auto: true,
            auto_cap: base_cap,
        },
        _ => QualitySelection {
            profile: None,
            observe_auto: false,
            auto_cap: base_cap,
        },
    }
}

/// Computes the render-time sample fed to [`Automatic::observe`].
///
/// On tile-based GPUs encoder timestamp queries can severely under-report
/// fragment/present stalls while wall frame time sits at 65 ms (15 FPS) with only 5 ms of CPU work. When wall frame time
/// exceeds the frame budget and non-render CPU work does not explain the stall,
/// the unaccounted GPU/present wait (`frame_ms - non_render_cpu`) is included
/// so the FRM ladder steps down instead of staying locked at a high level.
pub fn effective_render_ms(
    frame_ms: f32,
    gpu_ms: Option<f32>,
    render_cpu_ms: f32,
    total_cpu_ms: Option<f32>,
) -> Option<f32> {
    let base = gpu_ms.map(|gpu| gpu.max(render_cpu_ms));
    let Some(total_cpu) = total_cpu_ms.filter(|v| v.is_finite() && *v >= 0.0) else {
        return base;
    };
    let budget_ms = 36.0;
    if frame_ms <= budget_ms {
        return base;
    }
    let non_render_cpu = (total_cpu - render_cpu_ms).max(0.0);
    let implied_render_ms = (frame_ms - non_render_cpu).max(render_cpu_ms);
    if implied_render_ms > budget_ms {
        Some(base.unwrap_or(0.0).max(implied_render_ms))
    } else {
        base.or(Some(implied_render_ms))
    }
}

/// Applies the platform ceiling to an Automatic / Play-slider `Profile`.
/// `None` (explicit Manual quality mode) is preserved so the user's Manual
/// settings (`detail`, `shadows`, `bloom`, `grass`, `ssao`) are honored.
pub fn cap_profile(profile: Option<Profile>, cap: u8) -> Option<Profile> {
    profile.map(|p| Profile::at(p.level().min(cap)))
}

/// Whether `Terrain.Clouds` draw: the level's choice, else the player's.
pub fn clouds(quality: Option<Profile>) -> bool {
    quality.map_or_else(|| manual_value("clouds") != "off", |p| p.clouds())
}

fn manual_value(key: &str) -> &'static str {
    renge_core::renge_settings::performance_value(key)
}

/// Draw distance in studs for Manual mode.
pub fn manual_distance() -> f32 {
    match manual_value("draw_distance") {
        "far" => 4000.0,
        "medium" => 1600.0,
        "near" => 800.0,
        _ => Profile(MAX_LEVEL).distance(),
    }
}

/// The smallest object drawn, in pixels, for Manual mode.
pub fn manual_lod_pixels(height: u32) -> f32 {
    match manual_value("object_detail") {
        "medium" => Profile(10).lod_radius_pixels(height),
        "low" => Profile(1).lod_radius_pixels(height),
        _ => renge_core::mech::LOD_MIN_PX,
    }
}

/// Particles on the screen at once for Manual mode.
pub fn manual_particle_budget() -> usize {
    let all = renge_core::mech::FX_PARTICLES_MAX;
    match manual_value("particles") {
        "medium" => all / 2,
        "low" => all / 6,
        _ => all,
    }
}

/// Samples per pixel for Manual mode: 1 leaves edges to FXAA or to nothing.
pub fn manual_samples(low_detail: bool, most: u32) -> u32 {
    match manual_value("antialiasing") {
        "msaa4" => most,
        "msaa2" => 2,
        "fxaa" | "off" => 1,
        _ if low_detail => 1,
        _ => most,
    }
}

/// Whether FXAA may run for Manual mode.
pub fn manual_fxaa(low_detail: bool) -> bool {
    match manual_value("antialiasing") {
        "fxaa" => true,
        "auto" => !low_detail,
        _ => false,
    }
}

/// Shading detail value (`0.0` low, `1.0` medium, `2.0` high) for Manual mode.
pub fn manual_detail_value() -> f32 {
    match renge_core::renge_settings::performance_value("detail") {
        "low" => 0.0,
        "medium" => 1.0,
        _ => 2.0,
    }
}

/// Whether the renderer should use its low-detail fast paths (`opaque_low`,
/// `decal_low`, `terrain_low`, `grass_low`, and voxel-grid local lights
/// instead of per-pixel local lights + light-occlusion uploads).
///
/// - Automatic / Play slider (`Some(profile)`): any level with `detail() < 2.0`
///   (L1..=L14).
/// - Manual mode (`None`): always at Low detail (`< 0.5`), and also at Medium
///   detail (`< 1.5`) on weak GPUs so Manual Low/Med never falls back
///   to the desktop PBR uber-shader on them.
pub fn use_low_detail_path(quality: Option<Profile>, detail: f32) -> bool {
    let weak_gpu = renge_core::renge_settings::weak_gpu();
    use_low_detail_path_for(quality, detail, weak_gpu)
}

pub fn use_low_detail_path_for(quality: Option<Profile>, detail: f32, weak_gpu: bool) -> bool {
    match quality {
        Some(profile) => profile.detail() < 2.0,
        None => detail < 0.5 || (weak_gpu && detail < 1.5),
    }
}

/// Weak-GPU mode's first level: the lowest, with HBAO, sun and light
/// shadows, clouds, depth of field, bloom and the scene probe off, and
/// (weak GPUs only) no grass, so the first frames stay far below a Windows
/// TDR (2 s) on an HD 4600 or WARP. Automatic raises it as frame times allow.
const WEAK_START_LEVEL: u8 = 1;

impl Default for Automatic {
    fn default() -> Self {
        Self {
            level: if renge_core::renge_settings::weak_gpu() { WEAK_START_LEVEL } else { START_LEVEL },
            times: History::default(),
            averages: History::default(),
            render_times: History::default(),
            up_delay: 100,
            down_delay: 100,
            over_budget: 0,
            settling: 0,
            backoff: 1,
            last_up: false,
            step_hill: [1.0; 21],
            softer: 0,
            dense_screen: false,
            gpu_key: None,
            place: None,
        }
    }
}

/// `RENGE_AUTO_QUALITY_LEVEL`: one level, whatever the frame times.
fn fixed_level() -> Option<u8> {
    static FIXED: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *FIXED.get_or_init(|| {
        std::env::var("RENGE_AUTO_QUALITY_LEVEL")
            .ok()?
            .parse::<u8>()
            .ok()
            .filter(|level| (1..=MAX_LEVEL).contains(level))
    })
}

impl Automatic {
    /// Creates an automatic quality ladder keyed to `gpu_name`, restoring the
    /// last settled level for that GPU if saved in `renge_settings`.
    /// In weak-GPU mode, startup begins at `WEAK_START_LEVEL` (level 1) so
    /// weak GPUs do not boot straight into a previously saved high level
    /// from an empty or lighter scene (per-place learned levels in `enter_place`
    /// still apply when reopening a known place).
    pub fn for_gpu(gpu_name: &str) -> Self {
        Self::for_gpu_with(gpu_name, renge_core::renge_settings::weak_gpu(), max_auto_level())
    }

    fn for_gpu_with(gpu_name: &str, is_weak_gpu: bool, max_level: u8) -> Self {
        let mut me = Self {
            level: if is_weak_gpu { WEAK_START_LEVEL } else { START_LEVEL },
            ..Self::default()
        };
        if gpu_name.is_empty() {
            return me;
        }
        if !is_weak_gpu {
            if let Some(saved) = renge_core::renge_settings::saved_value(AUTO_QUALITY_KEY) {
                let saved_gpu = saved.get("gpu").and_then(|v| v.as_str());
                let saved_level = saved.get("level").and_then(|v| v.as_u64()).and_then(|v| u8::try_from(v).ok());
                if saved_gpu == Some(gpu_name) && saved_now(&saved) {
                    if let Some(level) = saved_level.filter(|l| (1..=MAX_LEVEL).contains(l)) {
                        me.level = level.clamp(1, max_level);
                    }
                }
            }
        }
        me.gpu_key = Some(gpu_name.to_owned());
        me
    }

    /// Tells the ladder which place is open (`key`: its Classic place id or
    /// file path, None for an unsaved one; asked only when `doc` changes).
    /// A place seen before starts at the level learned on it instead of the
    /// last place's: a heavy place opened after a light one began at the
    /// light one's level, and spent its first seconds far over budget.
    pub fn enter_place(&mut self, doc: u64, key: impl FnOnce() -> Option<String>) {
        if self.place.as_ref().is_some_and(|(d, _)| *d == doc) {
            return;
        }
        let key = key();
        let learned = self.gpu_key.as_deref().zip(key.as_deref()).and_then(|(gpu, key)| {
            saved_places(gpu).into_iter().find(|(k, _)| k == key).map(|(_, level)| level)
        });
        self.place = Some((doc, key));
        self.softer = 0;
        if let Some(level) = learned {
            self.level = level.clamp(1, max_auto_level());
            self.forget();
        }
    }

    /// Starts measuring anew.
    fn forget(&mut self) {
        self.times = History::default();
        self.averages = History::default();
        self.render_times = History::default();
        self.over_budget = 0;
    }

    /// Whether the screen has pixels to spare (a Retina display): only there
    /// may the ladder draw fewer of them.
    pub fn set_dense_screen(&mut self, dense: bool) {
        if self.dense_screen != dense {
            self.dense_screen = dense;
            self.softer = 0;
        }
    }

    /// How much of the picture's width and height to draw.
    pub fn sharpness(&self) -> f32 {
        if fixed_level().is_some() { 1.0 } else { SHARPNESS[self.softer] }
    }

    fn set_softer(&mut self, softer: usize) {
        if std::env::var_os("RENGE_QUALITY_TRACE").is_some() {
            eprintln!(
                "render quality {}: sharpness {} -> {} (frame {:.2} ms, render {:.2} ms)",
                self.level, SHARPNESS[self.softer], SHARPNESS[softer], self.times.mean(), self.render_times.mean(),
            );
        }
        self.softer = softer;
        self.forget();
        self.settling = SETTLE_FRAMES;
        self.down_delay = 60;
        self.up_delay = 150;
    }

    pub fn profile(&self) -> Profile {
        Profile(fixed_level().unwrap_or(self.level))
    }

    /// Feed the interval between consecutive rendered frames in milliseconds.
    /// An edit viewport can sleep until input arrives, so idle gaps must not
    /// become render-pressure samples.
    pub fn observe(&mut self, ms: f32, render_ms: Option<f32>) {
        self.observe_for(
            ms,
            render_ms,
            max_auto_level(),
        );
    }

    /// Same as [`observe`], enforcing an explicit upper level ceiling
    /// (e.g. `max_auto_level().min(AutoFRMLevel)`).
    pub fn observe_with_cap(&mut self, ms: f32, render_ms: Option<f32>, max_level: u8) {
        self.observe_for(
            ms,
            render_ms,
            max_level,
        );
    }

    pub(crate) fn observe_for(
        &mut self,
        ms: f32,
        render_ms: Option<f32>,
        max_level: u8,
    ) {
        let max_level = max_level.clamp(1, MAX_LEVEL);
        if self.level > max_level {
            self.level = max_level;
            self.times = History::default();
            self.averages = History::default();
            self.render_times = History::default();
            self.over_budget = 0;
        }
        if !ms.is_finite() || !(0.1..=500.0).contains(&ms) {
            self.times = History::default();
            self.averages = History::default();
            self.render_times = History::default();
            self.over_budget = 0;
            return;
        }
        if self.settling > 0 {
            self.settling -= 1;
            return;
        }
        self.times.push(ms);
        self.render_times.push(render_ms.unwrap_or(ms));
        self.up_delay = self.up_delay.saturating_sub(1);
        self.down_delay = self.down_delay.saturating_sub(1);

        let average = self.times.mean();
        self.averages.push(average);
        let row = usize::from(self.level - 1);
        let target_ms = TARGET_MS[row];
        let next_target_ms = TARGET_MS[(row + 1).min(MAX_LEVEL as usize - 1)];
        // With the renderer's own time known, 60 frames a second at any level;
        // a frame long for other reasons still leaves room to climb.
        let timed = render_ms.is_some();
        let (target_ms, next_render_ms) = if timed {
            (target_ms.min(TIMED_TARGET_MS), next_target_ms.min(TIMED_TARGET_MS))
        } else {
            (target_ms, next_target_ms)
        };
        let room_ms = (next_render_ms * 0.8).max(14.5);
        let render_average = self.render_times.mean();
        // Rendering is the cause when it is most of the frame, or when it
        // alone is over the level's budget: a 136 ms frame with 56 ms of
        // GPU scene (the rest loading) stayed at level 17 as "not render".
        // Timed rendering that fits a 60 Hz refresh isn't what misses it,
        // whatever its share of the frame.
        let render_bound = if timed && average < TARGET_MS[0] {
            render_average > REFRESH_MS
        } else {
            render_average > average * 0.625 || render_average > target_ms
        };
        let fast_drop_ms = 60.0;
        if self.level > 1 && average > fast_drop_ms && render_bound {
            self.over_budget = self.over_budget.saturating_add(1);
            if self.over_budget == 5 {
                // Far over budget, a level at a time took a minute of 150 ms
                // frames to reach one that draws: several levels go at once.
                let levels = ((render_average / target_ms).round() as u8).saturating_sub(1).clamp(1, 4);
                self.step_for(false, true, levels);
                return;
            }
        } else {
            self.over_budget = 0;
        }
        if self.times.count < HISTORY
            || (self.down_delay != 0 && self.up_delay != 0)
            || self.averages.variance() > 5.0
        {
            return;
        }
        if self.down_delay == 0
            && self.level > 1
            && average > target_ms + 2.0
            && render_bound
        {
            if timed && self.dense_screen && self.softer + 1 < SHARPNESS.len() {
                self.set_softer(self.softer + 1);
            } else {
                self.step_for(false, false, 1);
            }
        } else if self.softer > 0 {
            // Every pixel again before another level.
            let more = (SHARPNESS[self.softer - 1] / SHARPNESS[self.softer]).powi(2);
            if self.up_delay == 0 && average <= next_target_ms && render_average * more < room_ms - 1.0 {
                self.set_softer(self.softer - 1);
            }
        } else if self.up_delay == 0
            && self.level < max_level
            // Never climb quality when total wall frame time is already over
            // budget (e.g. GPU/swapchain stalls where scene
            // timestamps under-report GPU work while running at 15 FPS).
            && average <= next_target_ms
            // Floor under a 60 Hz refresh (17.5 ms already misses vsync), and the hill is
            // taken after it: flooring after the hill undid it and a level bounced forever.
            && render_average < room_ms - self.step_hill[row + 1]
        {
            // Far under budget, a level at a time took most of a minute.
            let levels = if timed && render_average < room_ms * 0.4 {
                LAST_LIGHT_LEVEL.saturating_sub(self.level).clamp(1, 3).min(max_level - self.level)
            } else {
                1
            };
            self.step_for(true, false, levels);
        }
    }

    #[cfg(test)]
    fn step(&mut self, up: bool, fast: bool, levels: u8) {
        self.step_for(up, fast, levels);
    }

    fn step_for(&mut self, up: bool, fast: bool, levels: u8) {
        let previous = self.level;
        let next = if up { self.level + levels } else { self.level.saturating_sub(levels).max(1) };
        if std::env::var_os("RENGE_QUALITY_TRACE").is_some() {
            eprintln!(
                "render quality {} -> {next} (frame {:.2} ms, render {:.2} ms, fast={fast})",
                self.level, self.times.mean(), self.render_times.mean(),
            );
        }
        self.level = next;
        self.forget();
        self.settling = SETTLE_FRAMES;
        self.down_delay = 100;
        self.up_delay = if up { 150 } else { 150 * self.backoff };
        if self.level > 1 {
            if up == self.last_up || self.backoff >= 10 {
                self.backoff = self.backoff.saturating_sub(1).max(1);
            } else {
                if !up {
                    let hill = &mut self.step_hill[usize::from(previous - 1)];
                    *hill = (*hill + if fast { 0.5 } else { 1.0 }).min(8.0);
                }
                self.backoff += 1;
            }
        }
        self.last_up = up;
        if self.level != previous {
            if let Some(gpu) = self.gpu_key.as_deref() {
                let mut places = saved_places(gpu);
                if let Some((_, Some(key))) = &self.place {
                    places.retain(|(k, _)| k != key);
                    places.insert(0, (key.clone(), self.level));
                    places.truncate(SAVED_PLACES);
                }
                renge_core::renge_settings::set(
                    AUTO_QUALITY_KEY,
                    Some(serde_json::json!({ "gpu": gpu, "version": SAVED_VERSION, "level": self.level, "places": places })),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_backoff_and_slow_recovery() {
        let mut automatic = Automatic::default();
        for _ in 0..5 {
            automatic.observe(80.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        for _ in 0..149 + usize::from(SETTLE_FRAMES) {
            automatic.observe(16.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL - 1);
        automatic.observe(16.0, None);
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn non_render_work_does_not_trigger_a_normal_downshift() {
        let mut automatic = Automatic::default();
        for _ in 0..100 {
            automatic.observe(50.0, Some(12.0));
        }
        assert_ne!(automatic.level, START_LEVEL - 1);
    }

    #[test]
    fn sustained_non_render_work_does_not_trigger_fast_backoff() {
        let mut automatic = Automatic::default();
        for _ in 0..32 {
            automatic.observe(90.0, Some(14.0));
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn top_levels_do_not_climb_past_a_60hz_frame() {
        // Measured on a Radeon 780M at 2240x1400: L20 renders in 17.47 ms.
        let mut automatic = Automatic { level: 20, up_delay: 0, down_delay: 100, ..Automatic::default() };
        for _ in 0..HISTORY * 4 {
            automatic.observe(19.8, Some(17.47));
        }
        assert_eq!(automatic.level, 20);
        for _ in 0..HISTORY {
            automatic.observe(16.7, Some(12.0));
        }
        assert_eq!(automatic.level, 21);
    }

    #[test]
    fn a_bouncing_level_settles() {
        // Measured: L14 renders in 14.3 ms, L15 in 22 ms; it bounced 14 <-> 15 for minutes.
        let mut automatic = Automatic { level: 14, up_delay: 0, ..Automatic::default() };
        let mut ups = 0;
        for _ in 0..20_000 {
            let before = automatic.level;
            if automatic.level >= 15 {
                automatic.observe(26.5, Some(22.0));
            } else {
                automatic.observe(20.5, Some(14.3));
            }
            ups += usize::from(automatic.level > before);
        }
        assert_eq!(automatic.level, 14);
        assert!(ups <= 8, "climbed {ups} times");
    }

    /// Plays `frames` frames on a 60 Hz screen where a level's rendering takes
    /// `cost` ms at full sharpness; how often the picture changed.
    fn play(automatic: &mut Automatic, frames: usize, cost: impl Fn(u8) -> f32) -> usize {
        let mut changes = 0;
        for _ in 0..frames {
            let before = (automatic.level, automatic.softer);
            let render = cost(automatic.level) * automatic.sharpness().powi(2);
            automatic.observe_for((render / 16.67).ceil().max(1.0) * 16.67, Some(render), MAX_LEVEL);
            changes += usize::from(before != (automatic.level, automatic.softer));
        }
        changes
    }

    #[test]
    fn with_render_times_every_level_is_for_60_frames() {
        let mut automatic = Automatic { level: 10, down_delay: 0, ..Automatic::default() };
        for _ in 0..HISTORY + 1 {
            automatic.observe_for(25.0, Some(24.0), MAX_LEVEL);
        }
        assert_eq!(automatic.level, 9);
        let mut untimed = Automatic { level: 10, down_delay: 0, up_delay: 1000, ..Automatic::default() };
        for _ in 0..HISTORY + 1 {
            untimed.observe_for(25.0, None, MAX_LEVEL);
        }
        assert_eq!(untimed.level, 10);
    }

    #[test]
    fn rendering_that_fits_a_refresh_is_not_blamed() {
        // in-and-out at L15: 14.5 ms of drawing in a 21 ms frame.
        let mut automatic = Automatic { level: 15, down_delay: 0, ..Automatic::default() };
        for _ in 0..HISTORY * 10 {
            automatic.observe_for(21.0, Some(14.5), MAX_LEVEL);
        }
        assert_eq!(automatic.level, 15);
    }

    #[test]
    fn a_fast_machine_reaches_the_top_in_half_a_minute() {
        let mut automatic = Automatic::default();
        play(&mut automatic, 30 * 60, |level| if level < 15 { 4.0 } else { 9.0 });
        assert_eq!(automatic.level, MAX_LEVEL);
    }

    #[test]
    fn a_dense_screen_needs_no_extra_pixels() {
        assert_eq!(supersampling(1.5, 1.0), 1.5);
        assert_eq!(supersampling(2.0, 1.0), 2.0);
        assert_eq!(supersampling(1.5, 1.6), 1.25);
        assert_eq!(supersampling(1.5, 2.0), 1.0);
        assert_eq!(supersampling(1.0, 3.0), 1.0);
        assert_eq!(supersampling(0.5, 2.0), 0.5, "fewer is the player's choice");
    }

    #[test]
    fn a_dense_screen_gives_up_pixels_before_a_level() {
        // L15 is 19 ms at every pixel, 12 at 80 % of each side.
        let cost = |level: u8| if level < 15 { 6.0 } else if level == 15 { 19.0 } else { 40.0 };
        let mut dense = Automatic { level: 15, dense_screen: true, ..Automatic::default() };
        play(&mut dense, 1200, cost);
        assert_eq!(dense.level, 15);
        assert!(dense.sharpness() < 1.0);
        assert!(play(&mut dense, 20_000, cost) <= 2, "it settles");
        // Room again: every pixel is back, and levels after that.
        play(&mut dense, 200, |_| 7.0);
        assert!(dense.level >= 15 && dense.sharpness() == 1.0);
        let mut coarse = Automatic { level: 15, ..Automatic::default() };
        play(&mut coarse, 1200, cost);
        assert_eq!((coarse.level, coarse.sharpness()), (14, 1.0));
    }

    #[test]
    fn a_long_idle_gap_does_not_lower_quality() {
        let mut automatic = Automatic::default();
        for _ in 0..200 {
            automatic.observe(1000.0, None);
        }
        assert_eq!(automatic.level, START_LEVEL);
    }

    #[test]
    fn lower_levels_reduce_draw_distance_and_optional_passes() {
        assert_eq!(Profile(1).distance(), 500.0);
        assert!(!Profile(1).ssao());
        assert!(!Profile(1).clouds());
        assert!(!Profile(10).clouds() && Profile(11).clouds());
        assert_eq!(Profile(21).distance(), 100000.0);
        assert!(Profile(21).ssao());
        assert_eq!(
            Profile(21).particle_budget(),
            renge_core::mech::FX_PARTICLES_MAX
        );
    }

    #[test]
    fn small_part_cull_cutoff_endpoints_hold() {
        // At 1080p, diameter cutoff interpolates linearly from 8.0 px (L0) to
        // 1.0 px (L21), with radius = half diameter.
        assert!((Profile::at(21).lod_radius_pixels(1080) - 0.5).abs() < 1e-5);
        assert!((Profile::at(8).lod_radius_pixels(1080) - (0.5 * (8.0 - 7.0 * 8.0 / 21.0))).abs() < 1e-5);
        assert!((Profile::at(1).lod_radius_pixels(1080) - (0.5 * (8.0 - 7.0 / 21.0))).abs() < 1e-5);
    }

    #[test]
    fn post_fx_tier_and_cutoffs_hold() {
        assert_eq!(Profile::at(1).post_fx_tier(), 0);
        assert_eq!(Profile::at(7).post_fx_tier(), 0);
        assert_eq!(Profile::at(8).post_fx_tier(), 1);
        assert_eq!(Profile::at(11).post_fx_tier(), 1);
        assert_eq!(Profile::at(12).post_fx_tier(), 2);
        assert_eq!(Profile::at(15).post_fx_tier(), 2);
        assert_eq!(Profile::at(16).post_fx_tier(), 3);
        assert_eq!(Profile::at(21).post_fx_tier(), 3);
        assert!(!Profile::at(5).bloom());
        assert!(Profile::at(6).bloom());
        assert!(!Profile::at(15).depth_of_field());
        assert!(Profile::at(16).depth_of_field());
        assert!(!Profile::at(15).sun_rays());
        assert!(Profile::at(16).sun_rays());
    }

    #[test]
    fn particle_overdraw_budget_scales_monotonically_with_quality() {
        let mut prev = Profile::at(1).particle_overdraw_budget();
        assert!(prev >= 16.0 && prev <= 40.0, "L1 overdraw budget out of range: {prev}");
        for lvl in 2..=21 {
            let cur = Profile::at(lvl).particle_overdraw_budget();
            assert!(cur >= prev, "L{lvl} overdraw budget {cur} < L{} {prev}", lvl - 1);
            prev = cur;
        }
        assert!(prev <= 160.0, "L21 overdraw budget should stay bounded: {prev}");
        assert!(default_particle_overdraw_budget() >= Profile::at(1).particle_overdraw_budget());
    }

    static AUTO_KEY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn automatic_persists_and_restores_learned_level_per_gpu() {
        let _guard = AUTO_KEY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        renge_core::renge_settings::set(AUTO_QUALITY_KEY, None);
        let mut first = Automatic::for_gpu("TestGPU-Alpha");
        assert_eq!(first.level, START_LEVEL);
        // Trigger a fast downshift so the ladder learns START_LEVEL - 1.
        for _ in 0..5 {
            first.observe(80.0, None);
        }
        assert_eq!(first.level, START_LEVEL - 1);

        // Next session on the same GPU starts at the learned level.
        let restored = Automatic::for_gpu("TestGPU-Alpha");
        assert_eq!(restored.level, START_LEVEL - 1);

        // A different GPU ignores the saved level and starts at the default.
        let other = Automatic::for_gpu("TestGPU-Beta");
        assert_eq!(other.level, START_LEVEL);

        // A place keeps its own learned level (same test: the setting is global).
        renge_core::renge_settings::set(AUTO_QUALITY_KEY, None);
        let mut heavy = Automatic::for_gpu("TestGPU-Places");
        heavy.enter_place(1, || Some("heavy.renge".into()));
        for _ in 0..5 {
            heavy.observe(80.0, None);
        }
        assert_eq!(heavy.level, START_LEVEL - 1);
        // Another place raises the GPU's last level.
        let mut light = Automatic::for_gpu("TestGPU-Places");
        light.enter_place(2, || Some("light.renge".into()));
        light.step(true, false, 1);
        light.step(true, false, 1);
        assert_eq!(light.level, START_LEVEL + 1);
        // The heavy place comes back at its own level, a new one at the GPU's.
        let mut again = Automatic::for_gpu("TestGPU-Places");
        assert_eq!(again.level, START_LEVEL + 1);
        again.enter_place(3, || Some("heavy.renge".into()));
        assert_eq!(again.level, START_LEVEL - 1);
        again.enter_place(4, || Some("new.renge".into()));
        assert_eq!(again.level, START_LEVEL - 1);
        // Clean up global in-memory setting.
        renge_core::renge_settings::set(AUTO_QUALITY_KEY, None);
    }

    #[test]
    fn rendering_over_its_budget_lowers_quality_whatever_else_is_slow() {
        let mut automatic = Automatic::default();
        automatic.level = 17;
        for _ in 0..5 {
            automatic.observe(136.0, Some(56.0));
        }
        assert_eq!(automatic.level, 15);
    }

    #[test]
    fn far_over_budget_drops_several_levels() {
        let mut automatic = Automatic::default();
        automatic.level = 17;
        for _ in 0..5 {
            automatic.observe(140.0, None);
        }
        assert_eq!(automatic.level, 13);
    }

    #[test]
    fn editor_quality_level_and_frm_selection_honors_level01_and_frm_off() {
        // Explicit Editor Quality Level = Level 01 with FRM Off or Automatic
        // must pin strictly to L1 and disable FRM observation (even if the
        // automatic ladder previously sat at L10).
        let sel_off = resolve_editor_quality(1, FRM_OFF, 21, true, 10, 10);
        assert_eq!(sel_off.profile, Some(Profile::at(1)));
        assert!(!sel_off.observe_auto);

        let sel_auto = resolve_editor_quality(1, FRM_AUTOMATIC, 21, true, 10, 10);
        assert_eq!(sel_auto.profile, Some(Profile::at(1)));
        assert!(!sel_auto.observe_auto);

        // Explicit Level 01 with FRM On caps FRM at L1 so it never climbs above L1.
        let sel_on = resolve_editor_quality(1, FRM_ON, 21, true, 10, 10);
        assert_eq!(sel_on.profile, Some(Profile::at(1)));
        assert!(sel_on.observe_auto);
        assert_eq!(sel_on.auto_cap, 1);

        // Explicit Level 05 with FRM Off pins to L5.
        let sel_l5 = resolve_editor_quality(5, FRM_OFF, 21, true, 10, 10);
        assert_eq!(sel_l5.profile, Some(Profile::at(5)));
        assert!(!sel_l5.observe_auto);

        // Default Level 21 + FRM Off disables automatic FRM (Manual mode).
        let sel_default_frm_off = resolve_editor_quality(21, FRM_OFF, 21, true, 10, 10);
        assert_eq!(sel_default_frm_off.profile, None);
        assert!(!sel_default_frm_off.observe_auto);

        // Default Level 21 + FRM Automatic preserves renge_settings "quality".
        let sel_default_auto = resolve_editor_quality(21, FRM_AUTOMATIC, 21, true, 7, 10);
        assert_eq!(sel_default_auto.profile, Some(Profile::at(7)));
        assert!(sel_default_auto.observe_auto);
        assert_eq!(sel_default_auto.auto_cap, 10);

        let sel_default_manual = resolve_editor_quality(21, FRM_AUTOMATIC, 21, false, 7, 10);
        assert_eq!(sel_default_manual.profile, None);
        assert!(!sel_default_manual.observe_auto);

        // Auto FRM Level caps Automatic FRM ceiling.
        let sel_capped = resolve_editor_quality(QUALITY_LEVEL_AUTOMATIC, FRM_AUTOMATIC, 4, true, 10, 10);
        assert_eq!(sel_capped.profile, Some(Profile::at(4)));
        assert!(sel_capped.observe_auto);
        assert_eq!(sel_capped.auto_cap, 4);

        // Play mode: manual slider disables FRM observation; Automatic enables it.
        let play_manual = resolve_play_quality(Some(3), FRM_AUTOMATIC, 21, true, 10, 10);
        assert_eq!(play_manual.profile, Some(Profile::at(6)));
        assert!(!play_manual.observe_auto);

        let play_auto = resolve_play_quality(Some(0), FRM_AUTOMATIC, 21, true, 5, 10);
        assert_eq!(play_auto.profile, Some(Profile::at(5)));
        assert!(play_auto.observe_auto);
    }

    #[test]
    fn effective_render_ms_catches_a_gpu_stall_without_penalizing_cpu_load() {
        // GPU-bound at 15 FPS: 65ms wall, 5ms total CPU, 4ms render CPU, gpu_ms=6ms.
        let stall = effective_render_ms(65.0, Some(6.0), 4.0, Some(5.0)).unwrap();
        assert!(stall >= 60.0, "expected stall >= 60ms, got {stall}");

        // CPU-bound asset/script loading: 90ms wall, 85ms total CPU, 10ms render CPU, gpu_ms=8ms.
        let cpu_load = effective_render_ms(90.0, Some(8.0), 10.0, Some(85.0)).unwrap();
        assert!(cpu_load <= 16.0, "CPU loading must not inflate render_ms, got {cpu_load}");

        // Normal 60 Hz vsync frame: 16.67ms wall, 5ms total CPU, gpu_ms=6ms.
        let vsync = effective_render_ms(16.67, Some(6.0), 4.0, Some(5.0)).unwrap();
        assert!((vsync - 6.0).abs() < 1e-4, "vsync sleep must not inflate render_ms, got {vsync}");
    }

    #[test]
    fn weak_gpu_starts_at_level_1_ignoring_global_saved_level() {
        let _guard = AUTO_KEY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        renge_core::renge_settings::set(
            AUTO_QUALITY_KEY,
            Some(serde_json::json!({ "gpu": "TestWeakMali", "level": 10, "places": [] })),
        );
        let auto = Automatic::for_gpu_with("TestWeakMali", true, 10);
        renge_core::renge_settings::set(AUTO_QUALITY_KEY, None);
        assert_eq!(auto.level, WEAK_START_LEVEL);
    }

    #[test]
    fn low_detail_fast_path_covers_manual_low_and_weak_medium() {
        // Automatic mode: L1..=L14 use the low-detail path; L15..=L21 use full PBR.
        assert!(use_low_detail_path_for(Some(Profile::at(1)), 2.0, false));
        assert!(use_low_detail_path_for(Some(Profile::at(10)), 2.0, false));
        assert!(use_low_detail_path_for(Some(Profile::at(14)), 2.0, false));
        assert!(!use_low_detail_path_for(Some(Profile::at(15)), 0.0, true));

        // Manual Low always uses the low-detail path.
        assert!(use_low_detail_path_for(None, 0.0, false));
        assert!(use_low_detail_path_for(None, 0.0, true));

        // Manual Medium uses the low-detail path on weak GPUs,
        // while capable desktops keep their desktop Medium shader path.
        assert!(use_low_detail_path_for(None, 1.0, true));
        assert!(!use_low_detail_path_for(None, 1.0, false));

        // Manual High always uses full PBR (even on weak GPUs).
        assert!(!use_low_detail_path_for(None, 2.0, true));
        assert!(!use_low_detail_path_for(None, 2.0, false));
    }

}
