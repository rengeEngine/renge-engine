//! The Device Simulator's devices: computer screens and PC handhelds, the
//! rules they are sized by, and the input each one reports.

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Form {
    Desktop,
    /// A handheld PC: a small screen with its own gamepad.
    Handheld,
}

impl Form {
    /// The simulator bar's form buttons, in the bar's order.
    pub const ALL: [Form; 2] = [Form::Desktop, Form::Handheld];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

/// `UserInputService.PreferredInput`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Preferred {
    KeyboardAndMouse,
    Gamepad,
}

impl Preferred {
    pub fn enum_name(self) -> &'static str {
        match self {
            Self::KeyboardAndMouse => "KeyboardAndMouse",
            Self::Gamepad => "Gamepad",
        }
    }
}

/// What `UserInputService` reports. (There is always a keyboard and mouse,
/// and never a touch screen.)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct InputFlags {
    pub gamepad: bool,
    pub preferred: Preferred,
}

impl InputFlags {
    /// No device simulated: keyboard and mouse.
    pub const DESKTOP: Self = Self { gamepad: false, preferred: Preferred::KeyboardAndMouse };
}

/// `GuiService.ViewportDisplaySize`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum DisplaySize {
    Small,
    Medium,
    Large,
}

impl DisplaySize {
    pub fn enum_name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub form: Form,
    pub platform: Platform,
    pub memory_mb: u32,
    /// Width and height in points.
    pub size: [u32; 2],
    pub ppi: f32,
    pub resolution_scale: f32,
    /// The default graphics quality level (the bar's Q##).
    pub quality: u8,
    pub display_size: DisplaySize,
    /// Made in Manage devices, not one of the presets.
    pub custom: bool,
}

struct Row {
    id: &'static str,
    name: &'static str,
    form: Form,
    platform: Platform,
    memory_mb: u32,
    size: [u32; 2],
    ppi: f32,
    resolution_scale: f32,
    quality: u8,
    display_size: DisplaySize,
}

use DisplaySize::{Medium, Small};
use Form::{Desktop, Handheld};
use Platform::{MacOs, Windows};

#[rustfmt::skip]
const ROWS: &[Row] = &[
    Row { id: "average_windows", name: "Average Windows", form: Desktop, platform: Windows, memory_mb: 8192, size: [1366, 768], ppi: 96.0, resolution_scale: 1.0, quality: 17, display_size: Medium },
    Row { id: "average_macbook", name: "Average MacBook", form: Desktop, platform: MacOs, memory_mb: 8192, size: [1440, 900], ppi: 96.0, resolution_scale: 1.0, quality: 21, display_size: Medium },
    Row { id: "hd_720", name: "HD 720", form: Desktop, platform: Windows, memory_mb: 8192, size: [1280, 720], ppi: 96.0, resolution_scale: 1.0, quality: 17, display_size: Medium },
    Row { id: "hd_1080", name: "HD 1080", form: Desktop, platform: Windows, memory_mb: 8192, size: [1920, 1080], ppi: 96.0, resolution_scale: 1.0, quality: 17, display_size: Medium },
    Row { id: "vga", name: "VGA", form: Desktop, platform: Windows, memory_mb: 8192, size: [640, 480], ppi: 96.0, resolution_scale: 1.0, quality: 17, display_size: Small },
    Row { id: "generic_handheld_720", name: "Generic Handheld HD 720", form: Handheld, platform: Windows, memory_mb: 16384, size: [1280, 720], ppi: 274.0, resolution_scale: 1.5, quality: 21, display_size: Small },
    Row { id: "generic_handheld_1080", name: "Generic Handheld HD 1080", form: Handheld, platform: Windows, memory_mb: 16384, size: [1920, 1080], ppi: 411.0, resolution_scale: 1.5, quality: 21, display_size: Small },
];

pub fn presets() -> &'static [Device] {
    static LIST: OnceLock<Vec<Device>> = OnceLock::new();
    LIST.get_or_init(|| {
        ROWS.iter()
            .map(|r| Device {
                id: r.id.to_string(),
                name: r.name.to_string(),
                form: r.form,
                platform: r.platform,
                memory_mb: r.memory_mb,
                size: r.size,
                ppi: r.ppi,
                resolution_scale: r.resolution_scale,
                quality: r.quality,
                display_size: r.display_size,
                custom: false,
            })
            .collect()
    })
}

pub fn preset(id: &str) -> Option<&'static Device> {
    presets().iter().find(|d| d.id == id)
}

impl Device {
    /// The device's own input, with the Controller Emulator closed.
    pub fn flags(&self) -> InputFlags {
        match self.form {
            Form::Desktop => InputFlags::DESKTOP,
            Form::Handheld => InputFlags { gamepad: true, preferred: Preferred::Gamepad },
        }
    }

    /// Gamepad1 is connected while this device is simulated.
    pub fn native_gamepad(&self) -> bool {
        self.form == Form::Handheld
    }
}

/// The screen size scripts see at `k_px` window pixels per device point:
/// the scaled screen is floored to whole pixels, then divided back and
/// floored.
pub fn logical_size(points: [u32; 2], k_px: f64) -> [f32; 2] {
    let axis = |p: u32| {
        if k_px <= 0.0 {
            return p as f32;
        }
        // (1e-4: the scale comes from f32 window sizes; 768 points at
        // 718/768 must give 718 pixels, not 717)
        let px = (p as f64 * k_px + 1e-4).floor();
        (px / k_px + 1e-4).floor() as f32
    };
    [axis(points[0]), axis(points[1])]
}

/// `GuiService.ViewportDisplaySize` for a device, by the physical diagonal:
/// under 10.35 in Small, 40 in and up Large (it agrees with every preset).
pub fn display_size_for(size: [u32; 2], resolution_scale: f32, ppi: f32) -> DisplaySize {
    let inches = (size[0] as f32).hypot(size[1] as f32) * resolution_scale / ppi.max(1.0);
    if inches >= 40.0 {
        DisplaySize::Large
    } else if inches < 10.35 {
        DisplaySize::Small
    } else {
        DisplaySize::Medium
    }
}

// ------------------------------------------------------------ dropdown

/// A row of the device dropdown.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceRef {
    /// "Current device": the window itself.
    Current,
    Device(Device),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropdownGroup {
    pub title: &'static str,
    pub items: Vec<DeviceRef>,
}

fn by_name(list: &mut [Device]) {
    list.sort_by_key(|d| d.name.to_lowercase());
}

/// The device dropdown for a form button
/// (A to Z by name, ignoring case; custom devices first, under "Custom").
pub fn dropdown(form: Form, custom: &[Device]) -> Vec<DropdownGroup> {
    let of_form = |list: &[Device]| -> Vec<Device> { list.iter().filter(|d| d.form == form).cloned().collect() };
    let mut groups = Vec::new();
    let mut own = of_form(custom);
    by_name(&mut own);
    if !own.is_empty() {
        groups.push(DropdownGroup { title: "Custom", items: own.into_iter().map(DeviceRef::Device).collect() });
    }
    let mut list = of_form(presets());
    by_name(&mut list);
    let mut items: Vec<DeviceRef> = list.into_iter().map(DeviceRef::Device).collect();
    let title = match form {
        Form::Desktop => {
            items.insert(0, DeviceRef::Current);
            "Desktop computer"
        }
        Form::Handheld => "Handheld",
    };
    groups.push(DropdownGroup { title, items });
    groups
}

// ------------------------------------------------------- custom devices

/// Manage devices' Memory options, in GB, before "Custom".
pub const MEMORY_OPTIONS: [f32; 4] = [4.0, 8.0, 16.0, 32.0];

/// A Custom memory value as Studio keeps it: at least 0.5 GB.
pub fn clamp_memory_gb(gb: f32) -> f32 {
    if gb.is_finite() { gb.max(crate::mech::DEVICE_MEMORY_MIN_GB) } else { crate::mech::DEVICE_MEMORY_MIN_GB }
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Windows, Platform::MacOs, Platform::Linux];

    pub fn label(self) -> &'static str {
        match self {
            Platform::Windows => "Windows",
            Platform::MacOs => "macOS",
            Platform::Linux => "Linux",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::MacOs => "macos",
            Platform::Linux => "linux",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }
}

/// "New device", then "New device 2", 3 … (Studio's names), counting every
/// custom device on every tab.
pub fn new_device_name(existing: &[Device]) -> String {
    let taken = |n: &str| existing.iter().any(|d| d.name == n);
    if !taken("New device") {
        return "New device".into();
    }
    (2..).map(|i| format!("New device {i}")).find(|n| !taken(n)).expect("a free name")
}

/// "{name} copy", then "{name} copy 2" … (Studio's names).
pub fn copy_name(name: &str, existing: &[Device]) -> String {
    let taken = |n: &str| existing.iter().any(|d| d.name == n) || presets().iter().any(|d| d.name == n);
    let first = format!("{name} copy");
    if !taken(&first) {
        return first;
    }
    (2..).map(|i| format!("{name} copy {i}")).find(|n| !taken(n)).expect("a free name")
}

/// A new custom device on a form's tab.
pub fn new_device(form: Form, existing: &[Device]) -> Device {
    let (memory_mb, size, ppi) = match form {
        Form::Desktop => (8192, [1920, 1080], 96.0),
        Form::Handheld => (16384, [1280, 800], 215.0),
    };
    let mut d = Device {
        id: custom_id(existing),
        name: new_device_name(existing),
        form,
        platform: Platform::Windows,
        memory_mb,
        size,
        ppi,
        resolution_scale: 1.0,
        quality: 21,
        display_size: DisplaySize::Medium,
        custom: true,
    };
    settle(&mut d);
    d
}

fn custom_id(existing: &[Device]) -> String {
    (1..).map(|i| format!("custom_{i}")).find(|id| !existing.iter().any(|d| &d.id == id)).expect("a free id")
}

/// What a custom device's display size follows from: its size and density.
pub fn settle(d: &mut Device) {
    d.display_size = display_size_for(d.size, d.resolution_scale, d.ppi);
}

/// Studio's checks on a custom device, with its messages.
pub fn validate(d: &Device, others: &[Device]) -> Result<(), String> {
    use crate::mech::*;
    let name = d.name.trim();
    if name.is_empty() {
        return Err("Name is required".into());
    }
    if name.chars().count() > DEVICE_NAME_MAX {
        return Err(format!("Name must be {DEVICE_NAME_MAX} characters or fewer"));
    }
    if presets().iter().any(|p| p.name.eq_ignore_ascii_case(name)) || name.eq_ignore_ascii_case("Current device") {
        return Err("This name is reserved".into());
    }
    if others.iter().any(|o| o.id != d.id && o.name.trim().eq_ignore_ascii_case(name)) {
        return Err("Device names must be unique".into());
    }
    let within = |v: u32, (lo, hi): (u32, u32)| (lo..=hi).contains(&v);
    if !within(d.size[0], DEVICE_WIDTH_RANGE) {
        return Err(format!("Width must be between {} and {}", DEVICE_WIDTH_RANGE.0, DEVICE_WIDTH_RANGE.1));
    }
    if !within(d.size[1], DEVICE_HEIGHT_RANGE) {
        return Err(format!("Height must be between {} and {}", DEVICE_HEIGHT_RANGE.0, DEVICE_HEIGHT_RANGE.1));
    }
    if !(d.ppi >= DEVICE_DENSITY_RANGE.0 as f32 && d.ppi <= DEVICE_DENSITY_RANGE.1 as f32) {
        return Err(format!("Pixel density must be between {} and {}", DEVICE_DENSITY_RANGE.0, DEVICE_DENSITY_RANGE.1));
    }
    if (d.memory_mb as f32) < DEVICE_MEMORY_MIN_GB * 1024.0 {
        return Err(format!("Memory must be {DEVICE_MEMORY_MIN_GB} GB or greater"));
    }
    Ok(())
}

/// Custom devices and the Standard devices hidden from the lists
/// (`devices.json` in Renge's config folder).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomDevices {
    pub devices: Vec<Device>,
    pub hidden_standard: Vec<String>,
}

pub fn custom_path() -> std::path::PathBuf {
    crate::paths::config().join("renge").join("devices.json")
}

/// Reads `devices.json`; a broken file or entry is skipped with one log
/// line, never reaching the simulator.
pub fn load_custom(path: &std::path::Path) -> CustomDevices {
    let Ok(text) = std::fs::read_to_string(path) else { return CustomDevices::default() };
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Renge Engine: Device Simulator: ignoring {}: {e}", path.display());
            return CustomDevices::default();
        }
    };
    let mut out = CustomDevices::default();
    let mut skipped = 0;
    for e in v["devices"].as_array().into_iter().flatten() {
        match device_from_json(e) {
            Some(d) if validate(&d, &out.devices).is_ok() && !out.devices.iter().any(|o| o.id == d.id) => out.devices.push(d),
            _ => skipped += 1,
        }
    }
    if skipped > 0 {
        eprintln!("Renge Engine: Device Simulator: skipped {skipped} bad device(s) in {}", path.display());
    }
    out.hidden_standard = v["hidden_standard"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().filter(|id| preset(id).is_some()).map(str::to_string))
        .collect();
    out
}

pub fn save_custom(path: &std::path::Path, list: &CustomDevices) -> std::io::Result<()> {
    let devices: Vec<serde_json::Value> = list.devices.iter().map(device_to_json).collect();
    let v = serde_json::json!({ "version": 1, "devices": devices, "hidden_standard": list.hidden_standard });
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap_or_default())?;
    std::fs::rename(tmp, path)
}

fn form_key(f: Form) -> &'static str {
    match f {
        Form::Desktop => "desktop",
        Form::Handheld => "handheld",
    }
}

fn device_to_json(d: &Device) -> serde_json::Value {
    serde_json::json!({
        "id": d.id,
        "name": d.name,
        "form": form_key(d.form),
        "platform": d.platform.key(),
        "memory_mb": d.memory_mb,
        "width": d.size[0],
        "height": d.size[1],
        "ppi": d.ppi,
    })
}

fn device_from_json(v: &serde_json::Value) -> Option<Device> {
    let num = |k: &str| v[k].as_f64();
    let form = Form::ALL.into_iter().find(|f| Some(form_key(*f)) == v["form"].as_str())?;
    let u = |k: &str| num(k).filter(|n| *n >= 0.0 && *n <= u32::MAX as f64).map(|n| n as u32);
    let mut d = Device {
        id: v["id"].as_str()?.to_string(),
        name: v["name"].as_str()?.to_string(),
        form,
        platform: Platform::from_key(v["platform"].as_str()?)?,
        memory_mb: u("memory_mb")?,
        size: [u("width")?, u("height")?],
        ppi: num("ppi")? as f32,
        resolution_scale: 1.0,
        quality: 21,
        display_size: DisplaySize::Medium,
        custom: true,
    };
    if !d.id.starts_with("custom_") {
        return None;
    }
    settle(&mut d);
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_floors_to_whole_pixels() {
        assert_eq!(logical_size([1920, 1080], 718.0 / 1080.0), [1919.0, 1080.0]);
        assert_eq!(logical_size([1280, 720], 1.0), [1280.0, 720.0]);
        // desktops filling a 718 px panel (the scale as f32 math gives it)
        let k = |h: f32| f64::from(718.0f32 / h);
        assert_eq!(logical_size([1366, 768], k(768.0)), [1365.0, 768.0]);
        assert_eq!(logical_size([1280, 720], k(720.0)), [1279.0, 720.0]);
        assert_eq!(logical_size([1920, 1080], k(1080.0)), [1919.0, 1080.0]);
    }

    #[test]
    fn only_handhelds_have_a_gamepad() {
        let f = |id| preset(id).unwrap().flags();
        assert_eq!(f("hd_1080"), InputFlags::DESKTOP);
        assert_eq!(f("generic_handheld_720"), InputFlags { gamepad: true, preferred: Preferred::Gamepad });
        assert!(presets().iter().all(|d| d.native_gamepad() == (d.form == Form::Handheld)));
    }

    #[test]
    fn display_size_rule_agrees_with_every_preset() {
        for d in presets() {
            assert_eq!(display_size_for(d.size, d.resolution_scale, d.ppi), d.display_size, "{}", d.id);
        }
    }

    fn names(g: &DropdownGroup) -> Vec<String> {
        g.items.iter().map(|i| match i {
            DeviceRef::Current => "Current device".to_string(),
            DeviceRef::Device(d) => d.name.clone(),
        }).collect()
    }

    #[test]
    fn dropdown_lists_computers_and_handhelds() {
        let d = dropdown(Form::Desktop, &[]);
        assert_eq!(d[0].title, "Desktop computer");
        assert_eq!(names(&d[0]), ["Current device", "Average MacBook", "Average Windows", "HD 1080", "HD 720", "VGA"]);
        assert_eq!(names(&dropdown(Form::Handheld, &[])[0]), ["Generic Handheld HD 1080", "Generic Handheld HD 720"]);
        let mut mine = preset("hd_720").unwrap().clone();
        mine.name = "My screen".into();
        mine.custom = true;
        let g = dropdown(Form::Desktop, &[mine]);
        assert_eq!((g[0].title, names(&g[0])), ("Custom", vec!["My screen".to_string()]));
    }

    #[test]
    fn new_device_names_count_up_across_tabs() {
        let a = new_device(Form::Desktop, &[]);
        assert_eq!(a.name, "New device");
        let b = new_device(Form::Handheld, std::slice::from_ref(&a));
        assert_eq!((b.name.as_str(), b.size, b.memory_mb), ("New device 2", [1280, 800], 16384));
        assert_eq!((a.display_size, b.display_size), (DisplaySize::Medium, DisplaySize::Small));
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn duplicate_names_get_copy_suffix() {
        let mut a = new_device(Form::Desktop, &[]);
        a.name = "Tester".into();
        assert_eq!(copy_name("Tester", std::slice::from_ref(&a)), "Tester copy");
        let mut c = a.clone();
        c.name = "Tester copy".into();
        assert_eq!(copy_name("Tester", &[a, c]), "Tester copy 2");
    }

    #[test]
    fn validation_names_the_problem() {
        let mut d = new_device(Form::Desktop, &[]);
        assert_eq!(validate(&d, &[]), Ok(()));
        d.name = " ".into();
        assert_eq!(validate(&d, &[]).unwrap_err(), "Name is required");
        d.name = "HD 720".into();
        assert_eq!(validate(&d, &[]).unwrap_err(), "This name is reserved");
        d.name = "x".repeat(201);
        assert_eq!(validate(&d, &[]).unwrap_err(), "Name must be 200 characters or fewer");
        d.name = "Mine".into();
        let mut other = d.clone();
        other.id = "custom_9".into();
        assert_eq!(validate(&d, &[other]).unwrap_err(), "Device names must be unique");
        d.size = [0, 390];
        assert_eq!(validate(&d, &[]).unwrap_err(), "Width must be between 1 and 7680");
        d.size = [844, 5000];
        assert_eq!(validate(&d, &[]).unwrap_err(), "Height must be between 1 and 4320");
        d.size = [844, 390];
        d.ppi = 50.0;
        assert_eq!(validate(&d, &[]).unwrap_err(), "Pixel density must be between 72 and 10000");
    }

    #[test]
    fn custom_devices_round_trip_and_skip_bad_entries() {
        let dir = std::env::temp_dir().join(format!("renge-devices-{}", std::process::id()));
        let path = dir.join("devices.json");
        let a = new_device(Form::Handheld, &[]);
        let list = CustomDevices { devices: vec![a.clone()], hidden_standard: vec!["vga".into()] };
        save_custom(&path, &list).unwrap();
        assert_eq!(load_custom(&path), list);
        // broken JSON: nothing, no panic
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(load_custom(&path), CustomDevices::default());
        // a 0x0, a huge one, a duplicate name and a phone from an older
        // version are dropped; the good one stays
        let good = device_to_json(&a);
        let with = |id: &str, name: &str, size: u32| {
            let mut v = good.clone();
            v["id"] = id.into();
            v["name"] = name.into();
            v["width"] = size.into();
            v["height"] = size.into();
            v
        };
        let mut phone = with("custom_5", "Phone", 400);
        phone["form"] = "phone".into();
        let all = [good.clone(), with("custom_2", "Zero", 0), with("custom_3", "Huge", 100000), with("custom_4", "New device", 400), phone];
        std::fs::write(&path, serde_json::json!({ "devices": all }).to_string()).unwrap();
        let back = load_custom(&path);
        assert_eq!(back.devices.len(), 1);
        assert_eq!(back.devices[0].name, "New device");
        let _ = std::fs::remove_dir_all(dir);
    }
}
