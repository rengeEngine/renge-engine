//! Small helpers between rapier's vectors and glam's.

use glam::{Quat, Vec3};
use rapier3d::prelude as rp;

/// No body: the world's end of a constraint.
pub const NONE: u32 = u32::MAX;

#[inline]
pub fn v(x: rp::Vector) -> Vec3 {
    Vec3::new(x.x, x.y, x.z)
}

#[inline]
pub fn q(r: rp::Rotation) -> Quat {
    Quat::from_xyzw(r.x, r.y, r.z, r.w)
}
