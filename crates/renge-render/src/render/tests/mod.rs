//! Tests of the renderer. The ones of a single file are at its end.

use super::*;

mod gpu;
mod sky_env;
pub(crate) mod cull;
mod caster;
mod transparent_order;
mod texture_budget;
mod sort;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod gles_shader;
mod pipeline_binder;
mod separate_surface_maps;
