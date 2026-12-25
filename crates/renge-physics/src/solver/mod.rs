//! The joint maths `ik.rs` (IKControl) poses limbs with: a joint's limits and a
//! limb's contacts as rows (`joints`, `rows`), solved for a handful of bodies at once
//! (`dual`, `linsys`), the shapes' contacts (`narrow`), and the mass of a part by its
//! shape (`mass`).
//!
//! This is what is left of the solver that once stepped the world. The world's bodies
//! are rapier's (`stepping.rs`, `drives.rs`); those read a constraint's description
//! (`joints::instance::Desc`) from here too, and the gyro's and rocket's steering.

pub(crate) mod body;
pub(crate) mod dual;
pub(crate) mod joints;
pub(crate) mod linsys;
pub mod mass;
pub(crate) mod narrow;
pub(crate) mod narrow_poly;
pub(crate) mod rows;
