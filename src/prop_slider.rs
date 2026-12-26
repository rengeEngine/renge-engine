//! The slider for number properties that have a useful range (`RANGES`):
//! transparency, brightness, volume, time of day and so on. A value outside
//! the range can still be typed.
//!
//! How it looks: a 65-px spin box
//! (the value, then up / down arrows in its last 12 px) on (40, 41, 49),
//! then the slider: a 9 × 14 handle (53, 55, 65) with a (32, 34, 39) edge
//! over a 2-px (53, 55, 65) groove, the handle's centre running from 4 px
//! after the slider's start (minimum) to 4 px before its end (maximum).

use std::collections::HashMap;
use std::sync::OnceLock;

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

pub const SPIN_W: f32 = 65.0;
pub const SPIN_BG: Color32 = Color32::from_rgb(40, 41, 49);
pub const HANDLE: Color32 = Color32::from_rgb(53, 55, 65);
pub const HANDLE_EDGE: Color32 = Color32::from_rgb(32, 34, 39);
pub const HANDLE_W: f32 = 9.0;
pub const HANDLE_H: f32 = 14.0;
/// Steps across the range unless `RANGES` says otherwise.
pub const DEFAULT_TICKS: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderSpec {
    pub min: f64,
    pub max: f64,
    pub ticks: f64,
    pub square: bool,
}

impl SliderSpec {
    pub fn step(&self) -> f64 {
        (self.max - self.min) / self.ticks
    }

    /// The value at track fraction `t` (0..1), on a tick.
    pub fn value_at(&self, t: f64) -> f64 {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let pos = (t * self.ticks).round() / self.ticks;
        let f = if self.square { pos * pos } else { pos };
        let v = self.min + (self.max - self.min) * f;
        // Keep decimal steps clean (0.05 · 7 = 0.35, not 0.35000000000000003).
        (v * 1e6).round() / 1e6
    }

    /// The track fraction of a value.
    pub fn fraction(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return 0.0;
        }
        let f = ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0);
        if self.square { f.sqrt() } else { f }
    }

    /// One arrow click / wheel notch from `v` (the spin box's step).
    pub fn nudge(&self, v: f64, dir: f64) -> f64 {
        let n = ((v - self.min) / self.step()).round() + dir;
        ((self.min + n * self.step()).clamp(self.min, self.max) * 1e6).round() / 1e6
    }
}

/// Class, member, lowest, highest, steps. A subclass has its superclass's.
/// With `true` the steps are finer near the lowest value.
#[rustfmt::skip]
const RANGES: &[(&str, &str, f64, f64, f64, bool)] = &[
    ("Atmosphere", "Density", 0.0, 1.0, 100.0, false),
    ("Atmosphere", "Glare", 0.0, 10.0, 100.0, false),
    ("Atmosphere", "Haze", 0.0, 10.0, 100.0, false),
    ("Atmosphere", "Offset", 0.0, 1.0, 100.0, false),
    ("BasePart", "Reflectance", 0.0, 1.0, DEFAULT_TICKS, false),
    ("BasePart", "Transparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Beam", "Brightness", 0.0, 10.0, 100.0, false),
    ("Beam", "LightEmission", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Beam", "LightInfluence", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Beam", "Width0", 0.0, 10.0, 100.0, false),
    ("Beam", "Width1", 0.0, 10.0, 100.0, false),
    ("BloomEffect", "Intensity", 0.0, 1.0, 100.0, false),
    ("BloomEffect", "Size", 0.0, 56.0, 56.0, false),
    ("BloomEffect", "Threshold", 0.0, 4.0, 80.0, false),
    ("BlurEffect", "Size", 0.0, 56.0, 56.0, false),
    ("Camera", "FieldOfView", 1.0, 120.0, 119.0, false),
    ("CanvasGroup", "GroupTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Clouds", "Cover", 0.0, 1.0, 100.0, false),
    ("Clouds", "Density", 0.0, 1.0, 100.0, false),
    ("ColorCorrectionEffect", "Brightness", -1.0, 1.0, 200.0, false),
    ("ColorCorrectionEffect", "Contrast", -1.0, 1.0, 200.0, false),
    ("ColorCorrectionEffect", "Saturation", -1.0, 1.0, 200.0, false),
    ("Decal", "Transparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("DepthOfFieldEffect", "FarIntensity", 0.0, 1.0, DEFAULT_TICKS, false),
    ("DepthOfFieldEffect", "FocusDistance", 0.0, 200.0, 200.0, false),
    ("DepthOfFieldEffect", "InFocusRadius", 0.0, 50.0, 100.0, false),
    ("DepthOfFieldEffect", "NearIntensity", 0.0, 1.0, DEFAULT_TICKS, false),
    ("DistortionSoundEffect", "Level", 0.0, 1.0, DEFAULT_TICKS, false),
    ("EchoSoundEffect", "Delay", 0.01, 5.0, 499.0, false),
    ("EchoSoundEffect", "Feedback", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Fire", "Heat", -25.0, 25.0, 50.0, false),
    ("Fire", "Size", 2.0, 30.0, 28.0, false),
    ("GuiObject", "BackgroundTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("GuiObject", "Rotation", -180.0, 180.0, 72.0, false),
    ("Highlight", "FillTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Highlight", "OutlineTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Humanoid", "MaxSlopeAngle", 0.0, 89.0, 89.0, false),
    ("ImageButton", "ImageTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ImageLabel", "ImageTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Light", "Brightness", 0.0, 40.0, 400.0, true),
    ("Lighting", "AutoExposureSpeed", 0.0, 5.0, 100.0, false),
    ("Lighting", "AutoExposureStrength", 0.0, 1.0, 100.0, false),
    ("Lighting", "Brightness", 0.0, 10.0, 100.0, false),
    ("Lighting", "ClockTime", 0.0, 24.0, 96.0, false),
    ("Haze", "Clumps", 0.0, 1.0, 100.0, false),
    ("Haze", "Drift", 0.0, 20.0, 200.0, false),
    ("Haze", "Density", 0.0, 1.0, 100.0, false),
    ("Haze", "Fade", 0.0, 50.0, 100.0, false),
    ("Haze", "LightBeams", 0.0, 10.0, 100.0, false),
    ("Lighting", "EnvironmentDiffuseScale", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Lighting", "EnvironmentSpecularScale", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Lighting", "ExposureCompensation", -3.0, 3.0, 60.0, false),
    ("Lighting", "GeographicLatitude", -90.0, 90.0, 180.0, false),
    ("Lighting", "ShadowSoftness", 0.0, 1.0, 100.0, false),
    ("MaterialVariant", "StudsPerTile", 0.5, 50.0, 99.0, false),
    ("ParticleEmitter", "Brightness", 0.0, 10.0, 100.0, false),
    ("ParticleEmitter", "Drag", 0.0, 5.0, DEFAULT_TICKS, false),
    ("ParticleEmitter", "LightEmission", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ParticleEmitter", "LightInfluence", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ParticleEmitter", "Rate", 0.0, 500.0, 500.0, true),
    ("ParticleEmitter", "ShapePartial", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ParticleEmitter", "TimeScale", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ParticleEmitter", "VelocityInheritance", 0.0, 1.0, DEFAULT_TICKS, false),
    ("PitchShiftSoundEffect", "Octave", 0.5, 2.0, 30.0, false),
    ("PointLight", "Range", 0.0, 60.0, 60.0, false),
    ("ReverbSoundEffect", "Density", 0.0, 1.0, DEFAULT_TICKS, false),
    ("ReverbSoundEffect", "Diffusion", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Sky", "MoonAngularSize", 0.0, 60.0, 60.0, false),
    ("Sky", "StarCount", 0.0, 5000.0, 50.0, false),
    ("Sky", "SunAngularSize", 0.0, 60.0, 60.0, false),
    ("Smoke", "Opacity", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Smoke", "RiseVelocity", -25.0, 25.0, 50.0, false),
    ("Smoke", "Size", 0.1, 100.0, 999.0, true),
    ("Sound", "PlaybackSpeed", 0.0, 4.0, 80.0, false),
    ("Sound", "Volume", 0.0, 10.0, 1000.0, true),
    ("SoundGroup", "Volume", 0.0, 10.0, 1000.0, true),
    ("SpotLight", "Angle", 0.0, 180.0, 180.0, false),
    ("SpotLight", "Range", 0.0, 60.0, 60.0, false),
    ("SunRaysEffect", "Intensity", 0.0, 1.0, 100.0, false),
    ("SunRaysEffect", "Spread", 0.0, 1.0, 100.0, false),
    ("SurfaceGui", "Brightness", 0.0, 10.0, 100.0, false),
    ("SurfaceGui", "LightInfluence", 0.0, 1.0, DEFAULT_TICKS, false),
    ("SurfaceLight", "Angle", 0.0, 180.0, 180.0, false),
    ("SurfaceLight", "Range", 0.0, 60.0, 60.0, false),
    ("Terrain", "WaterReflectance", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Terrain", "WaterTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Terrain", "WaterWaveSize", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Terrain", "WaterWaveSpeed", 0.0, 100.0, 100.0, false),
    ("TextBox", "TextTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("TextButton", "TextTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("TextLabel", "TextTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Trail", "Brightness", 0.0, 10.0, 100.0, false),
    ("Trail", "Lifetime", 0.01, 20.0, 1999.0, true),
    ("Trail", "LightEmission", 0.0, 1.0, DEFAULT_TICKS, false),
    ("Trail", "LightInfluence", 0.0, 1.0, DEFAULT_TICKS, false),
    ("UIGradient", "Rotation", -180.0, 180.0, 72.0, false),
    ("UIStroke", "Thickness", 0.0, 10.0, DEFAULT_TICKS, false),
    ("UIStroke", "Transparency", 0.0, 1.0, DEFAULT_TICKS, false),
    ("VideoFrame", "Volume", 0.0, 10.0, 1000.0, true),
    ("ViewportFrame", "ImageTransparency", 0.0, 1.0, DEFAULT_TICKS, false),
];

/// `RANGES` by class and member.
pub fn ranges() -> &'static HashMap<(&'static str, &'static str), SliderSpec> {
    static M: OnceLock<HashMap<(&'static str, &'static str), SliderSpec>> = OnceLock::new();
    M.get_or_init(|| {
        RANGES.iter().map(|&(class, name, min, max, ticks, square)| ((class, name), SliderSpec { min, max, ticks, square })).collect()
    })
}

/// The slider for `class.prop`, looking through its superclasses.
pub fn spec_for(class: &str, prop: &str) -> Option<SliderSpec> {
    let map = ranges();
    let db = renge_core::doc::db();
    let desc = db.classes.get(class)?;
    db.superclasses_iter(desc).find_map(|c| map.get(&(c.name.as_ref(), prop)).copied())
}

/// The slider's track: the handle's centre runs from `min_x` to `max_x`.
pub fn track(slider: Rect) -> (f32, f32) {
    (slider.min.x + HANDLE_W * 0.5, slider.max.x - HANDLE_W * 0.5)
}

/// Draws the slider (groove and handle at fraction `t`).
pub fn paint_slider(painter: &egui::Painter, slider: Rect, t: f64) {
    let (a, b) = track(slider);
    if b <= a || !t.is_finite() {
        return;
    }
    let cx = a + (b - a) * t.clamp(0.0, 1.0) as f32;
    let cy = slider.center().y;
    let groove = Rect::from_min_max(Pos2::new(a, cy), Pos2::new(slider.max.x, cy + 2.0));
    painter.rect_filled(groove, 0.0, HANDLE);
    let h = Rect::from_center_size(Pos2::new(cx, cy + 0.5), Vec2::new(HANDLE_W, HANDLE_H));
    painter.rect_filled(h, 0.0, HANDLE);
    painter.rect_stroke(h, 0.0, Stroke::new(1.0, HANDLE_EDGE), egui::StrokeKind::Inside);
}

/// The fraction under the pointer's x on the slider.
pub fn fraction_at(slider: Rect, x: f32) -> f64 {
    let (a, b) = track(slider);
    if b <= a + 1e-3 {
        return 0.0;
    }
    (((x - a) / (b - a)) as f64).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.05 steps on 0–1, 0.25 on 0–5, 0.01 with 100 steps; `square` spaces
    /// the values quadratically.
    #[test]
    fn slider_steps() {
        let t = SliderSpec { min: 0.0, max: 1.0, ticks: DEFAULT_TICKS, square: false };
        assert_eq!(t.value_at(0.26), 0.25);
        assert_eq!(t.value_at(0.537), 0.55);
        assert_eq!(t.nudge(0.35, 1.0), 0.4);
        let d = SliderSpec { min: 0.0, max: 5.0, ticks: DEFAULT_TICKS, square: false };
        assert_eq!(d.value_at(0.49), 2.5);
        let s = SliderSpec { min: 0.0, max: 1.0, ticks: 100.0, square: false };
        assert_eq!(s.value_at(0.033), 0.03);
        let sq = SliderSpec { min: 0.0, max: 10.0, ticks: 1000.0, square: true };
        assert_eq!(sq.value_at(0.5), 2.5);
        assert!((sq.fraction(2.5) - 0.5).abs() < 1e-9);
    }

    /// Every range is for a number property that exists and can be set, and
    /// a new instance's own value is inside it.
    #[test]
    fn ranges_fit_their_properties() {
        let db = renge_core::doc::db();
        assert_eq!(ranges().len(), RANGES.len(), "a property is listed twice");
        for &(class, name, min, max, ticks, _) in RANGES {
            let c = db.classes.get(class).unwrap_or_else(|| panic!("no class {class}"));
            assert!(c.properties.contains_key(name), "no property {class}.{name}");
            assert!(max > min && ticks >= 1.0, "{class}.{name}");
            let value = match c.default_properties.get(name) {
                Some(rbx_dom_weak::types::Variant::Float32(v)) => Some(*v as f64),
                Some(rbx_dom_weak::types::Variant::Float64(v)) => Some(*v),
                Some(rbx_dom_weak::types::Variant::Int32(v)) => Some(*v as f64),
                _ => None,
            };
            if let Some(v) = value {
                assert!((min..=max).contains(&v), "{class}.{name} starts at {v}, outside {min} to {max}");
            }
        }
        assert!(spec_for("Part", "Transparency").is_some_and(|s| (s.step() - 0.05).abs() < 1e-9));
        assert!(spec_for("Part", "Name").is_none());
    }
}
