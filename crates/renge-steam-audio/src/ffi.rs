//! The part of phonon.h 4.8.1 that renge uses, by hand. The sizes and offsets
//! are held by `layouts` below, from Valve's header.
#![allow(non_snake_case)]
use std::ffi::{c_char, c_void};

pub type Handle = *mut c_void;

/// 4.8.1
pub const VERSION: u32 = (4 << 16) | (8 << 8) | 1;
pub const BANDS: usize = 3;

pub const SIMULATE_DIRECT: i32 = 1;
pub const SIMULATE_REFLECTIONS: i32 = 1 << 1;
pub const DIRECT_OCCLUSION: i32 = 1 << 3;
pub const DIRECT_TRANSMISSION: i32 = 1 << 4;
pub const OCCLUSION_VOLUMETRIC: i32 = 1;
pub const TRANSMISSION_BY_FREQUENCY: i32 = 1;
pub const INTERPOLATION_BILINEAR: i32 = 1;
pub const REFLECTION_CONVOLUTION: i32 = 0;
pub const REFLECTION_PARAMETRIC: i32 = 1;
pub const SPEAKERS_STEREO: i32 = 1;

#[repr(C)]
pub struct ContextSettings {
    pub version: u32,
    pub log: Option<unsafe extern "C" fn(i32, *const c_char)>,
    pub allocate: *mut c_void,
    pub free: *mut c_void,
    pub simd: i32,
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Vector3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl From<[f32; 3]> for Vector3 {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self { x, y, z }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Space {
    pub right: Vector3,
    pub up: Vector3,
    pub ahead: Vector3,
    pub origin: Vector3,
}

#[repr(C)]
pub struct AudioSettings {
    pub rate: i32,
    pub frame: i32,
}

#[repr(C)]
pub struct AudioBuffer {
    pub channels: i32,
    pub samples: i32,
    pub data: *mut *mut f32,
}

#[repr(C)]
pub struct HrtfSettings {
    pub kind: i32,
    pub sofa_file: *const c_char,
    pub sofa_data: *const u8,
    pub sofa_size: i32,
    pub volume: f32,
    pub norm: i32,
}

#[repr(C)]
pub struct BinauralSettings {
    pub hrtf: Handle,
}

#[repr(C)]
pub struct BinauralParams {
    pub direction: Vector3,
    pub interpolation: i32,
    pub blend: f32,
    pub hrtf: Handle,
    pub peak_delays: *mut f32,
}

#[repr(C)]
pub struct DirectSettings {
    pub channels: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DirectParams {
    pub flags: i32,
    pub transmission_type: i32,
    pub distance: f32,
    pub air: [f32; BANDS],
    pub directivity: f32,
    pub occlusion: f32,
    pub transmission: [f32; BANDS],
}

#[repr(C)]
pub struct ReflectionSettings {
    pub kind: i32,
    pub ir_size: i32,
    pub channels: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReflectionParams {
    pub kind: i32,
    pub ir: Handle,
    pub times: [f32; BANDS],
    pub eq: [f32; BANDS],
    pub delay: i32,
    pub channels: i32,
    pub ir_size: i32,
    pub tan: Handle,
    pub tan_slot: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpeakerLayout {
    pub kind: i32,
    pub count: i32,
    pub speakers: *mut Vector3,
}

#[repr(C)]
pub struct DecodeSettings {
    pub layout: SpeakerLayout,
    pub hrtf: Handle,
    pub order: i32,
}

#[repr(C)]
pub struct DecodeParams {
    pub order: i32,
    pub hrtf: Handle,
    pub orientation: Space,
    pub binaural: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub absorption: [f32; BANDS],
    pub scattering: f32,
    pub transmission: [f32; BANDS],
}

#[repr(C)]
pub struct SceneSettings {
    pub kind: i32,
    pub callbacks: [*mut c_void; 4],
    pub user: *mut c_void,
    pub embree: Handle,
    pub radeon: Handle,
}

#[repr(C)]
pub struct MeshSettings {
    pub vertices: i32,
    pub triangles: i32,
    pub materials: i32,
    pub vertex: *const Vector3,
    pub triangle: *const [i32; 3],
    pub material_of: *const i32,
    pub material: *const Material,
}

#[repr(C)]
pub struct SimulationSettings {
    pub flags: i32,
    pub scene_type: i32,
    pub reflection_type: i32,
    pub max_occlusion_samples: i32,
    pub max_rays: i32,
    pub diffuse_samples: i32,
    pub max_duration: f32,
    pub max_order: i32,
    pub max_sources: i32,
    pub threads: i32,
    pub ray_batch: i32,
    pub vis_samples: i32,
    pub rate: i32,
    pub frame: i32,
    pub open_cl: Handle,
    pub radeon: Handle,
    pub tan: Handle,
}

#[repr(C)]
pub struct SourceSettings {
    pub flags: i32,
}

#[repr(C)]
pub struct DistanceModel {
    pub kind: i32,
    pub min: f32,
    pub callback: *mut c_void,
    pub user: *mut c_void,
    pub dirty: i32,
}

#[repr(C)]
pub struct AirModel {
    pub kind: i32,
    pub coefficients: [f32; BANDS],
    pub callback: *mut c_void,
    pub user: *mut c_void,
    pub dirty: i32,
}

#[repr(C)]
pub struct Directivity {
    pub weight: f32,
    pub power: f32,
    pub callback: *mut c_void,
    pub user: *mut c_void,
}

#[repr(C)]
pub struct SimulationInputs {
    pub flags: i32,
    pub direct_flags: i32,
    pub source: Space,
    pub distance: DistanceModel,
    pub air: AirModel,
    pub directivity: Directivity,
    pub occlusion_type: i32,
    pub occlusion_radius: f32,
    pub occlusion_samples: i32,
    pub reverb_scale: [f32; BANDS],
    pub hybrid_transition: f32,
    pub hybrid_overlap: f32,
    pub baked: i32,
    pub baked_type: i32,
    pub baked_variation: i32,
    pub baked_influence: [f32; 4],
    pub probes: Handle,
    pub vis_radius: f32,
    pub vis_threshold: f32,
    pub vis_range: f32,
    pub pathing_order: i32,
    pub validation: i32,
    pub alternate_paths: i32,
    pub transmission_rays: i32,
    pub deviation: *mut c_void,
}

#[repr(C)]
pub struct SharedInputs {
    pub listener: Space,
    pub rays: i32,
    pub bounces: i32,
    pub duration: f32,
    pub order: i32,
    pub irradiance_min: f32,
    pub path_callback: *mut c_void,
    pub path_user: *mut c_void,
}

#[repr(C)]
pub struct SimulationOutputs {
    pub direct: DirectParams,
    pub reflections: ReflectionParams,
    /// (pathing, which renge doesn't use: the library may write here)
    pub pathing: [u64; 16],
}

macro_rules! functions {
    ($($name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// Valve's functions, by their own names.
        pub struct Functions { $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl Functions {
            /// # Safety
            /// `library` is Steam Audio 4.8.
            pub unsafe fn load(library: &libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Self { $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())?,)* })
            }
        }
    };
}

functions! {
    iplContextCreate(*mut ContextSettings, *mut Handle) -> i32;
    iplHRTFCreate(Handle, *mut AudioSettings, *mut HrtfSettings, *mut Handle) -> i32;

    iplBinauralEffectCreate(Handle, *mut AudioSettings, *mut BinauralSettings, *mut Handle) -> i32;
    iplBinauralEffectRelease(*mut Handle);
    iplBinauralEffectApply(Handle, *mut BinauralParams, *mut AudioBuffer, *mut AudioBuffer) -> i32;
    iplBinauralEffectGetTail(Handle, *mut AudioBuffer) -> i32;
    iplBinauralEffectGetTailSize(Handle) -> i32;

    iplDirectEffectCreate(Handle, *mut AudioSettings, *mut DirectSettings, *mut Handle) -> i32;
    iplDirectEffectRelease(*mut Handle);
    iplDirectEffectApply(Handle, *mut DirectParams, *mut AudioBuffer, *mut AudioBuffer) -> i32;

    iplReflectionEffectCreate(Handle, *mut AudioSettings, *mut ReflectionSettings, *mut Handle) -> i32;
    iplReflectionEffectRelease(*mut Handle);
    iplReflectionEffectApply(Handle, *mut ReflectionParams, *mut AudioBuffer, *mut AudioBuffer, Handle) -> i32;

    iplAmbisonicsDecodeEffectCreate(Handle, *mut AudioSettings, *mut DecodeSettings, *mut Handle) -> i32;
    iplAmbisonicsDecodeEffectRelease(*mut Handle);
    iplAmbisonicsDecodeEffectApply(Handle, *mut DecodeParams, *mut AudioBuffer, *mut AudioBuffer) -> i32;

    iplSceneCreate(Handle, *mut SceneSettings, *mut Handle) -> i32;
    iplSceneRelease(*mut Handle);
    iplSceneCommit(Handle);
    iplStaticMeshCreate(Handle, *mut MeshSettings, *mut Handle) -> i32;
    iplStaticMeshRelease(*mut Handle);
    iplStaticMeshAdd(Handle, Handle);

    iplSimulatorCreate(Handle, *mut SimulationSettings, *mut Handle) -> i32;
    iplSimulatorRelease(*mut Handle);
    iplSimulatorSetScene(Handle, Handle);
    iplSimulatorSetSharedInputs(Handle, i32, *mut SharedInputs);
    iplSimulatorCommit(Handle);
    iplSimulatorRunDirect(Handle);
    iplSimulatorRunReflections(Handle);
    iplSourceCreate(Handle, *mut SourceSettings, *mut Handle) -> i32;
    iplSourceRelease(*mut Handle);
    iplSourceAdd(Handle, Handle);
    iplSourceRemove(Handle, Handle);
    iplSourceSetInputs(Handle, i32, *mut SimulationInputs);
    iplSourceGetOutputs(Handle, i32, *mut SimulationOutputs);
}

/// As a C compiler lays out Valve's header on 64-bit systems.
#[cfg(target_pointer_width = "64")]
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<ContextSettings>() == 40);
    assert!(size_of::<Space>() == 48);
    assert!(size_of::<AudioBuffer>() == 16);
    assert!(size_of::<HrtfSettings>() == 40);
    assert!(offset_of!(HrtfSettings, volume) == 28);
    assert!(size_of::<BinauralParams>() == 40);
    assert!(size_of::<DirectParams>() == 44);
    assert!(size_of::<ReflectionParams>() == 72);
    assert!(size_of::<DecodeSettings>() == 32);
    assert!(size_of::<DecodeParams>() == 72);
    assert!(size_of::<Material>() == 28);
    assert!(size_of::<SceneSettings>() == 64);
    assert!(size_of::<MeshSettings>() == 48);
    assert!(size_of::<SimulationSettings>() == 80);
    assert!(size_of::<SimulationInputs>() == 264);
    assert!(offset_of!(SimulationInputs, air) == 88);
    assert!(offset_of!(SimulationInputs, directivity) == 128);
    assert!(offset_of!(SimulationInputs, occlusion_type) == 152);
    assert!(offset_of!(SimulationInputs, reverb_scale) == 164);
    assert!(offset_of!(SimulationInputs, probes) == 216);
    assert!(offset_of!(SimulationInputs, transmission_rays) == 248);
    assert!(offset_of!(SimulationInputs, deviation) == 256);
    assert!(size_of::<SharedInputs>() == 88);
    assert!(offset_of!(SimulationOutputs, reflections) == 48);
    assert!(offset_of!(SimulationOutputs, pathing) == 120);
    // (Valve's own ends at 216)
    assert!(size_of::<SimulationOutputs>() >= 216);
};
