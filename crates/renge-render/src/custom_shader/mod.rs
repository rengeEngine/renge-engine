//! A game's own shaders (the Shader class: renge-core's shader_class.rs; for
//! people who write them: docs/SHADERS.md).
//!
//! `check` reads the code before any graphics driver does and says what is
//! wrong and where, `compose` puts it into the engine's shader, `gpu` compiles
//! and draws it, `trial` remembers what took the graphics driver down.

pub mod check;
pub mod compose;
pub mod gpu;
pub mod text;
pub mod trial;

pub use check::{Checked, Mistake};
pub use gpu::{CustomShaders, Look, Message, View};
