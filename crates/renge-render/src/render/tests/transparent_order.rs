use super::{transparent_axis, transparent_order};
use glam::{Mat4, Vec3};
use std::cmp::Ordering;

#[test]
fn transparent_depth_matches_effects_off_axis_in_both_projections() {
    let forward = Vec3::new(1.0, 0.0, -1.0).normalize();
    let view = Mat4::look_to_rh(Vec3::splat(1e5), forward, Vec3::Y);
    for proj in [
        Mat4::perspective_rh(1.2, 1.5, 0.1, 10000.0),
        Mat4::orthographic_rh(-20.0, 20.0, -20.0, 20.0, 0.0, 10000.0),
    ] {
        let axis = transparent_axis(proj * view);
        let offset = forward * 10.0 + forward.cross(Vec3::Y) * 8.0;
        assert!((axis.dot(offset) - 10.0).abs() < 1e-5);
    }
}

#[test]
fn glass_precedes_other_transparents_regardless_of_distance() {
    assert_eq!(transparent_order(3.0, 1.0, 0.0, 100.0), Ordering::Less);
    assert_eq!(transparent_order(6.0, 100.0, 3.0, 1.0), Ordering::Greater);
}

#[test]
fn each_group_remains_back_to_front() {
    for kind in [0.0, 3.0, 6.0] {
        assert_eq!(transparent_order(kind, 100.0, kind, 1.0), Ordering::Less);
        assert_eq!(transparent_order(kind, 1.0, kind, 1.0), Ordering::Equal);
    }
}
