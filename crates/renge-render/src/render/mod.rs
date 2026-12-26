//! wgpu viewport renderer. Draws the scene into a float (HDR, MSAA-resolved)
//! target, then a post pass tone-maps it into the texture egui shows as an
//! image, so the 3D view docks like any other panel. The sun's shadow map is
//! drawn first.
//!
//! The renderer itself is `Renderer`, below; what it does is in the files next
//! to this one, each adding its own part of it. `frame` draws a frame and is
//! the place to start reading.

pub mod env_probe_gpu;
/// Builds the renderer on an adapter and draws frames through every pass
/// (renge-render's GPU tests and tests/dx12.rs): panics with the adapter
/// and wgpu's error when something is refused.
#[doc(hidden)]
pub mod gpu_check;
mod sky_env_filter;
mod static_cells;
pub mod vf;

mod culling;
mod diagnostics;
mod draws;
mod frame;
mod globals;
mod ground;
mod items;
mod light_shadows;
mod materials;
mod mesh;
mod motion_pass;
mod pipelines;
mod post;
mod setup;
mod shader_source;
mod shapes;
mod sky;
mod sun_cache;
mod targets;
mod textures;

#[cfg(test)]
pub(crate) mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use renge_core::time::Instant;
use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use rbx_dom_weak::types::Ref;
use wgpu::util::DeviceExt;
use renge_core::math::Xform;
use crate::custom_shader::gpu as custom;
pub use renge_core::vertex::Vertex;

pub use culling::*;
pub use diagnostics::*;
pub use draws::*;
pub use globals::*;
pub use ground::*;
pub use items::*;
pub use light_shadows::*;
use materials::*;
pub(crate) use mesh::*;
use motion_pass::*;
pub(crate) use pipelines::*;
pub(crate) use shader_source::*;
pub use shapes::*;
pub use sky::*;
use sun_cache::*;
use targets::*;
pub use textures::*;

/// Main viewport scene buffer: Studio's R10G10B10A2_UNORM holding
/// `sqrt(clamp(L * 0.25 * exposure, 0, 1))`, cutting MSAA bandwidth in half
/// and blending opaque, decals, and see-through parts in one pass.
pub(crate) const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;

/// Linear HDR float format for env probes, ViewportFrames, and PostFx buffers.
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// ...and the post pass writes display values (gamma 2.0) here.
pub(crate) const DISPLAY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const SAMPLES: u32 = 4;

const SHADOW_SIZE: u32 = renge_core::mech::SHADOW_MAP_TEXELS;

pub struct Renderer {
    water_clock: crate::water::WaterClock,
    /// The viewport's passes per sample count (`sample_slot`), each built
    /// on first use (`ensure_pipelines`): a frame needs the set for its
    /// quality level's samples (quality.rs `samples`: one a pixel up to
    /// level 16, as a weak GPU's levels are) and the probe/ViewportFrame
    /// passes use `probe_samples` (4x when sampled MSAA is supported, 1x on
    /// OpenGL); a set is some thirty pipelines through the driver's compiler.
    pipelines: [Option<Arc<ViewportPipelines>>; 3],
    /// Lazily-built `@group(3)` pixel-probe variant of `pipelines` (zero cost when unused).
    probe_pipelines: [Option<ViewportPipelines>; 3],
    /// Pixel Path Inspector capture/readback state (`pixel_probe.rs`).
    pixel_probe: crate::pixel_probe::PixelProbe,
    /// Sample count used by the env probe faces and ViewportFrame targets
    /// (`startup_samples(&caps)`: 4 with sampled MSAA, 1 on OpenGL).
    probe_samples: u32,
    /// Pipeline sets being made on a worker since startup, by sample slot
    /// (the startup count's, and the one-sample set for a session that will
    /// draw with it: Automatic on a weak GPU, Low): the frame that first
    /// needs one takes it instead of compiling it itself (seconds on Mesa
    /// ANV the first time a build's shaders are seen).
    pipelines_pending: [Option<std::sync::mpsc::Receiver<Arc<ViewportPipelines>>>; 3],
    terrain_layout: wgpu::BindGroupLayout,
    /// Skinned parts deformed on the GPU (skin_gpu.rs).
    skin: crate::skin_gpu::SkinGpu,
    /// Highlight instances over the finished image (highlight.rs).
    highlight: [Option<crate::highlight::HighlightPass>; 3],
    /// ForceField instances rendered into HDR before post-processing (forcefield.rs).
    forcefield: [Option<crate::forcefield::ForceFieldPass>; 3],
    /// 3D viewport adornments (collaborator camera gizmos, adorn.rs).
    adorn: [Option<crate::adorn::AdornPass>; 3],
    /// The last frame's camera-relative view-projection (Highlights & Adorn draw with it).
    /// How far things moved since the last frame (motion.rs).
    pub motion: crate::motion::Motion,
    last_view_proj: Mat4,
    /// The same, shifted as the frame is drawn (upscale.rs).
    drawn_view_proj: Mat4,
    shift: [f32; 2],
    upscaler: Option<crate::upscale::Upscaler>,
    /// Whatever the setting is (tests look at single frames).
    upscaling: Option<&'static str>,
    /// The last frame's world camera position matching `last_view_proj`.
    last_cam_pos: Vec3,
    /// The last frame's ordinary view-projection.
    last_cull_vp: Mat4,
    /// SurfaceGuis / BillboardGuis tested against the scene's depth (round 23).
    world_gui: [Option<crate::world_gui::WorldGuiPass>; 3],
    /// Terrain water (round 24, water.rs).
    glass_layout: wgpu::BindGroupLayout,
    material_epoch: Instant,
    /// Fog for the world GUI pass (gui_fog).
    gui_fog: ([f32; 4], [f32; 3]),
    /// Scene exposure (2^ExposureCompensation) for the world GUI / effects buffer.
    gui_exposure: f32,
    /// The cascades as the beams read them (matrices, spheres, tiles).
    gui_sun: crate::world_gui::SunCascades,
    gui_lightgrid: [f32; 4],
    gui_sun_params: [f32; 4],
    /// Studio CB0[13..17] world-GUI lighting terms snapshotted from `Globals`.
    gui_lighting: crate::world_gui::GuiLighting,
    /// Local lights in lights_buf this frame (the effects read them).
    gui_n_lights: u32,
    postfx: crate::postfx::PostFx,
    last_postfx: crate::postfx::PostFxParams,
    /// `render` recorded a frame whose post chain `finish_frame` hasn't yet,
    /// and the encoder the world GUIs and effects recorded into for it.
    post_due: bool,
    post_encoder: Option<wgpu::CommandEncoder>,
    shadow: wgpu::RenderPipeline,
    shadow_cutout: wgpu::RenderPipeline,
    /// Each sun cascade's static casters, kept between redraws (SunCache).
    sun_cache: SunCache,
    /// The games' own shaders.
    pub shaders: custom::CustomShaders,
    /// Local light shadow maps (Studio's Future path) and their pass.
    lshadow: LightShadows,
    lshadow_pipe: wgpu::RenderPipeline,
    lshadow_cutout_pipe: wgpu::RenderPipeline,
    /// The reduced binding set (gpu_caps::GpuCaps::reduced_bindings).
    reduced: bool,
    /// Ultra-tight binding set (gpu_caps::GpuCaps::tight_bindings, <= 13 fragment texture units).
    tight: bool,
    /// What the GPU can do (gpu_caps.rs).
    caps: crate::gpu_caps::GpuCaps,
    /// Sticky latch set when a multisampled (>1×) viewport target fails to
    /// allocate so subsequent frames stay at 1× instead of retrying MSAA.
    msaa_unavailable: bool,
    /// Bumped whenever the static instances change.
    static_gen: u64,
    /// Bumped when the static scene changes in a way the shadow casters
    /// can see (`casts_same`): the sun cascades' and light shadow maps'
    /// cache key.
    caster_gen: u64,
    /// Bumped when a mesh's vertices are rewritten in place (SunCache key).
    mesh_gen: u64,
    /// caster_gen bumps that came from in-place static writes (their
    /// spheres are in StaticLayout::caster_dirty).
    caster_flushes: u64,
    /// Bounding spheres of dynamic/pending shadow casters that changed since
    /// the last frame so touched distant cascades redraw immediately without
    /// waiting for the staggered moving-caster turn.
    dynamic_caster_dirty: Vec<(Vec3, f32)>,
    /// Smooth terrain (round 21): slab-pooled triangle buffers, drawn with
    /// Studio's terrain shading, and their per-palette parameters.
    terrain_shadow: wgpu::RenderPipeline,
    terrain_shadow_back: wgpu::RenderPipeline,
    grass_shadow: wgpu::RenderPipeline,
    terrain_params_buf: wgpu::Buffer,
    terrain_bg: wgpu::BindGroup,
    terrain_solid_pool: VertexSlabPool,
    terrain_grass_pool: VertexSlabPool,
    terrain_water_pool: VertexSlabPool,
    terrain_chunks: SpatialChunkMap<[i32; 3], SolidTerrainChunk>,
    /// Coarse terrain levels' chunks by (level, chunk of cells): distant
    /// terrain, drawn with `terrain_chunks`.
    terrain_lod_chunks: SpatialChunkMap<(u8, [i32; 3]), SolidTerrainChunk>,
    /// Distant macro-tile solid terrain fallback covering chunks outside LOD-0
    /// `ChunkStreamer` residency.
    terrain_distant_chunks: SpatialChunkMap<[i32; 3], SolidTerrainChunk>,
    /// Decoration grass blades by chunk (color and sun shadow passes).
    terrain_grass: SpatialChunkMap<[i32; 3], GrassChunk>,
    /// Streamed terrain water chunks (compact 28B `TerrainWaterVertex` slabs).
    terrain_water_chunks: SpatialChunkMap<[i32; 3], WaterChunk>,
    /// Coarse terrain levels' water by (level, chunk of cells), drawn with
    /// `terrain_water_chunks`.
    terrain_lod_water: SpatialChunkMap<(u8, [i32; 3]), WaterChunk>,
    /// Distant macro-tile water fallback covering chunks outside LOD-0
    /// `ChunkStreamer` residency.
    terrain_distant_water: SpatialChunkMap<[i32; 3], WaterChunk>,
    /// Linear WaterColor RGB + max(WaterReflectance, 0.0) packed as `f32::to_bits`
    /// so `set_terrain_water_look(&self, ...)` stays lock-free and `&self`.
    terrain_water_color_refl: [std::sync::atomic::AtomicU32; 4],
    /// Camera-nearest streaming & memory budget state for solid terrain and water.
    pub terrain_stream: crate::terrain_stream::TerrainStreamState,
    /// Bumped on any solid/lod/distant terrain chunk insert, update, remove, or
    /// clear — decoupled from `static_gen` / `caster_gen` so terrain streaming
    /// never invalidates local-light shadows, `per_frame_bounds`, or untouched
    /// sun cascades.
    terrain_gen: u64,
    /// Per-cascade terrain generation bumped only when a dirty terrain AABB
    /// intersects cascade `ci`'s caster frustum.
    terrain_sun_gen: [u64; crate::sun_shadow::CASCADES],
    /// Dirty solid/lod/distant terrain AABBs awaiting localized sun shadow
    /// cascade & `SunCache` invalidation.
    terrain_dirty_boxes: Vec<(Vec3, Vec3)>,
    /// Set on `clear_terrain()` or dirty-box overflow to invalidate all cascades.
    terrain_dirty_all: bool,
    /// Bumped when a dirty terrain chunk falls within `env_probe_gpu::FAR` of
    /// the probe origin (checked in `probe_revision`).
    terrain_probe_gen: u64,
    terrain_probe_dirty: Vec<(Vec3, Vec3)>,
    /// Cached O(1) triangle count for `terrain_chunks` + `terrain_distant_chunks`.
    terrain_tris_count: usize,
    /// Cached O(1) triangle and byte counts for `terrain_water_chunks`.
    terrain_water_tris_count: usize,
    terrain_water_bytes_count: usize,
    /// Bumped when decoration grass chunks stream in/out (without invalidating
    /// static_gen / caster_gen / SunCache / lshadow / EnvProbe).
    grass_shadow_gen: u64,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    /// The globals alone, for the shadow pass (its map can't be bound there).
    shadow_globals_bg: wgpu::BindGroup,
    globals_layout: wgpu::BindGroupLayout,
    /// The reduced binding set's clouds globals: the uniforms and the sky
    /// alone (bindings 0, 2, 3), so the clouds' 6 textures fit in 16.
    sky_globals: Option<(wgpu::BindGroupLayout, wgpu::BindGroup)>,
    lights_buf: wgpu::Buffer,
    /// The local lights listed per world cell (light_cells.rs), and this
    /// frame's listing (written only when it changes).
    light_cells_buf: wgpu::Buffer,
    light_cells: Vec<u32>,
    light_cells_prev: Vec<u32>,
    light_cells_key: Option<([i32; 3], [i32; 3], usize, u64)>,
    /// The depth map the sun's cascades are drawn into, one at a time.
    shadow_tex: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    /// The sun's shadow cascades: the atlas the shaders read (sun_shadow.rs).
    sun: crate::sun_shadow::SunShadows,
    /// Terrain.Clouds' passes (clouds.rs), made on first use.
    clouds: [Option<crate::clouds::CloudsGpu>; 3],
    sky_tex: wgpu::Texture,
    sky_view: wgpu::TextureView,
    /// Raw 128px base mip of the current skybox (for baking Atmosphere into
    /// mips base..levels before GGX prefiltering, matching Studio's
    /// PrefilteredEnvTexture).
    sky_base_raw: Option<std::sync::Arc<Vec<u8>>>,
    sky_gen: u64,
    sky_env_key: Option<SkyEnvKey>,
    /// In-flight background GGX prefilter of `sky_base_raw`:
    /// `(desired_key, receiver of (sky_gen, base_mip, key, mips))`.
    /// Keeps the main thread from stalling ~40 ms whenever sky/atmosphere changes.
    sky_env_job: Option<(
        Option<SkyEnvKey>,
        std::sync::mpsc::Receiver<(u64, u32, Option<SkyEnvKey>, Vec<(u32, Vec<u8>)>)>,
    )>,
    /// Studio's indoor environment (textures/sky/indoor512); white 1×1 until
    /// loaded. The scene probe's slots start as it (env_probe_gpu).
    indoor_view: wgpu::TextureView,
    /// Studio's scene environment probe (env_probe.rs) and the globals its
    /// faces are drawn with.
    probe: env_probe_gpu::ProbeGpu,
    probe_globals_bg: wgpu::BindGroup,
    /// Studio's split-sum BRDF table (brdfLUT.dds, RG16F).
    brdf_view: wgpu::TextureView,
    sky_sampler: wgpu::Sampler,
    /// Cached `Sky.SunTextureId` / `Sky.MoonTextureId` GPU bind group (`@group(1)`) for `fs_sky`.
    sun_tex_token: u32,
    sun_tex_view: Option<wgpu::TextureView>,
    sun_tex_pending: bool,
    moon_tex_token: u32,
    moon_tex_view: Option<wgpu::TextureView>,
    moon_tex_pending: bool,
    sun_tex_bg: Option<wgpu::BindGroup>,
    /// Studio's light grid: skylight and sun per 4-stud voxel (lightgrid.rs).
    lightgrid_tex: wgpu::Texture,
    lightgrid_view: wgpu::TextureView,
    localgrid_tex: wgpu::Texture,
    localgrid_view: wgpu::TextureView,
    /// Light grid copies taken since the last frame (lightgrid_gpu.rs),
    /// recorded at the start of the next frame's encoder in arrival order.
    grid_uploads: Vec<crate::lightgrid_gpu::GridUpload>,
    /// How much of each voxel parts fill, for local lights (lightocc.rs).
    lightocc_tex: wgpu::Texture,
    lightocc_view: wgpu::TextureView,
    /// Light that bounces (bounce.rs), None while the setting is off.
    bounce: Option<crate::bounce::Bounce>,
    bounce_view: wgpu::TextureView,
    /// Reflections of the last frame (mirror.rs), None while the setting is
    /// off; the picture of the scene they are made from.
    mirror: Option<crate::mirror::Mirror>,
    /// Exposure that adapts (exposure.rs), None while Lighting has it off.
    exposure: Option<crate::exposure::Exposure>,
    mirror_of: Option<wgpu::TextureView>,
    mirror_view: wgpu::TextureView,
    /// Haze and light beams (haze.rs), None while there is none to draw; the
    /// globals its cells are filled with, and where the place has haze.
    haze: Option<crate::haze::Haze>,
    haze_bg: Option<wgpu::BindGroup>,
    haze_view: wgpu::TextureView,
    haze_areas: Vec<crate::haze::Area>,
    /// Studio's legacy surface atlas (studs.dds); grey (no change) until loaded.
    studs_view: wgpu::TextureView,
    studs_sampler: wgpu::Sampler,
    low_material_sampler: wgpu::Sampler,
    /// Material texture packs (matpack.rs): one array layer per pack,
    /// colour + height and normal + roughness + metalness.
    materials: MaterialArrays,
    /// Material layers uploaded since this frame began (`MATERIAL_LAYERS_PER_FRAME`).
    material_uploads: usize,
    /// A layer was put off by that budget: the parts waiting on it are
    /// resolved again next frame (`take_material_deferred`).
    material_deferred: bool,
    /// Frames to wait before retrying `MaterialArrays` growth after an OOM
    /// failure, preventing per-frame OOM retry thrashing.
    material_oom_cooldown: u32,
    /// Size of the loaded skybox faces (0 = none, draw the gradient).
    pub sky_size: u32,
    /// 1×1 black: the emissive mask of textures without one.
    black_view: wgpu::TextureView,
    /// 1×1 flat tangent-space surface `[128, 128, 255, 0]`: shared fallback for
    /// textures without a SurfaceAppearance normal/surface map.
    flat_surface_view: wgpu::TextureView,
    /// 1×1 marker bound to `roughness_tex`/`metalness_tex` on packed/plain
    /// textures so `textureDimensions(roughness_tex).x == 1` distinguishes them
    /// from separate-map SurfaceAppearances.
    packed_marker_view: wgpu::TextureView,
    /// 2×1 default roughness (1.0) bound when a separate-map SurfaceAppearance
    /// has no RoughnessMap (Studio `Fallback_RoughnessMap`), signaling separate mode.
    default_roughness_view: wgpu::TextureView,
    /// 2×1 default metalness (0.0) bound when a separate-map SurfaceAppearance
    /// has no MetalnessMap (Studio `Fallback_MetalnessMap`), signaling separate mode.
    default_metalness_view: wgpu::TextureView,
    /// True when the adapter has full fragment texture bindings (`!reduced && !tight`)
    /// and `@group(1)` binds separate `roughness_tex` / `metalness_tex` views.
    full_bindings: bool,
    /// Per-slot owned channel textures for EditableImage separate-map SurfaceAppearances.
    surface_slots: HashMap<u32, SurfaceSlot>,
    meshes: Vec<Mesh>,
    /// The built-in shapes cut finer (`fine_meshes`), once a shader moves points.
    fine_meshes: Vec<Mesh>,
    /// Recycled `meshes` indices (without `BUILTIN_MESHES`) freed when skinned
    /// parts are destroyed, so spawning/despawning skinned rigs in Play never
    /// grows `meshes` or leaks `STORAGE` vertex buffers unboundedly.
    free_skin_slots: Vec<u32>,
    /// The slabs loaded meshes are placed in.
    pool: MeshPool,
    /// (mesh, cull back) -> the second slot drawing it the other way.
    cull_alias: HashMap<(u32, bool, MeshFidelity), u32>,
    /// Lazily built `LineList` triangle-edge index buffers for View > Show
    /// Wireframe Rendering, keyed by `(bind_key, first_index, base_vertex,
    /// corners_start, corners_end)`. Cleared when wireframe mode is off.
    wire_indices: HashMap<(u64, u32, u32, u32, u32), (wgpu::Buffer, u32)>,
    /// Shared sequential `LineList` index buffer (`0,1,1,2,2,0,...`) for
    /// non-indexed meshes and terrain chunks in wireframe mode.
    wire_seq: Option<(wgpu::Buffer, u32)>,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Texture bind groups; index 0 is plain white.
    textures: Vec<wgpu::BindGroup>,
    /// Estimated GPU bytes held by each slot in `textures`.
    texture_slot_bytes: Vec<usize>,
    /// Total estimated GPU bytes across `textures`.
    texture_vram_bytes: usize,
    /// Soft VRAM budget for part textures (from `GpuCaps::texture_vram_budget`).
    texture_vram_budget: usize,
    /// Logged once when `texture_vram_budget` is reached.
    texture_budget_warned: bool,
    /// Unsubmitted texture upload bytes since the last staging flush.
    pending_upload_bytes: usize,
    /// Shared GPU mipmap generator and queued level-0 textures awaiting mip generation.
    mipgen: egui_wgpu::mipgen::MipGenerator,
    pending_mips: Vec<egui_wgpu::mipgen::MipJob>,
    /// See-through draws in Studio's encoded blend (SeeThrough).
    /// Per-frame instances: moving and see-through parts, overlay.
    instance_buf: wgpu::Buffer,
    instance_cap: usize,
    static_buf: wgpu::Buffer,
    static_cap: usize,
    items: RefMap<Item>,
    /// Bumped by every change to `items` (set / move / remove / clear):
    /// whether any part's draws may differ from when it was last read.
    items_generation: u64,
    /// Items drawn from the per-frame list (pending and dynamic).
    per_frame: RefSet,
    /// Subset of `per_frame` items containing an opaque solid occluder candidate.
    dyn_occluders: RefSet,
    /// `CustomShaders::rev` the items' shader tags are from.
    shader_rev: u64,
    /// Invisible Glass parts (`Transparency >= 1`) kept alive by an enabled `Highlight`.
    highlighted_glass: RefSet,
    /// ViewportFrames' parts (render/vf.rs): never in the world's lists;
    /// each frame's items, and a generation bumped whenever one changes.
    vf: vf::Layers,
    st: StaticLayout,
    occlusion: crate::occlusion::OcclusionBuffer,
    /// Last quiet-part scan (rate-limited).
    last_quiet_scan: Instant,
    pub stats: RenderStats,
    line_buf: wgpu::Buffer,
    line_cap: usize,
    target: Option<Target>,
    pub texture_id: Option<egui::TextureId>,
    /// Persistent per-window render targets (`Target`, `TextureId`, and
    /// `PostFxTargets`) for detached Client OS windows in multi-window
    /// Server & Clients mode. Each window keeps its own target at its own size
    /// with zero per-frame reallocations or texture copies.
    extra_viewports: HashMap<u64, ExtraViewportTarget>,
    /// When set before `render()` with `shadows == false`, skip sun shadow
    /// passes without invalidating the cached shadow cascades of the focused
    /// window.
    preserve_shadow_cache: bool,
    cull_scratch: CullScratch,
}

// ----------------------------------------------------------------- meshes
