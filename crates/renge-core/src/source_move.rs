//! How players run, jump and strafe: the way a Source engine game does it.
//! Friction and acceleration pull at the velocity instead of setting it, the
//! air keeps the speed you jumped with and lets you add to it by strafing,
//! and slopes too steep to walk on are for surfing.
//!
//! The numbers are the engine's own (mech.rs `SOURCE_*`) unless the place says
//! otherwise: attributes of StarterPlayer.Character for everyone, or of one
//! Humanoid for that character alone. Speeds among them are shares of the
//! Humanoid's WalkSpeed, so a faster character keeps the same feel.

use glam::Vec3;
use rbx_dom_weak::types::{Attributes, Ref, Variant};

use crate::doc::Document;
use crate::{default_scripts, mech};

/// The attribute that picks the way of moving, and what it can say.
pub const STYLE: &str = "Movement";
pub const SOURCE: &str = "Source";
pub const CLASSIC: &str = "Classic";

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceMove {
    pub accelerate: f32,
    pub friction: f32,
    /// Friction bites as if going at least this fast.
    pub stop_speed: f32,
    pub air_accelerate: f32,
    /// The most speed the air gives in the direction asked for.
    pub air_speed: f32,
    /// Strafing gains no more past this; 0 for no limit.
    pub max_speed: f32,
    /// The up part of the steepest walkable floor's normal.
    pub surf_cos: f32,
    /// Holding jump jumps again on landing.
    pub auto_hop: bool,
}

impl Default for SourceMove {
    fn default() -> Self {
        SourceMove {
            accelerate: mech::SOURCE_ACCELERATE,
            friction: mech::SOURCE_FRICTION,
            stop_speed: mech::SOURCE_STOP_SPEED,
            air_accelerate: mech::SOURCE_AIR_ACCELERATE,
            air_speed: mech::SOURCE_AIR_SPEED,
            max_speed: mech::SOURCE_MAX_SPEED,
            surf_cos: mech::SOURCE_SURF_ANGLE.to_radians().cos(),
            auto_hop: true,
        }
    }
}

fn attributes(doc: &Document, r: Ref) -> Option<&Attributes> {
    match doc.dom.get_by_ref(r)?.properties.get(&crate::ukey!("Attributes"))? {
        Variant::Attributes(a) => Some(a),
        _ => None,
    }
}

impl SourceMove {
    /// How `humanoid` moves; None for the classic way. Players take the
    /// place's settings, and Source without any; everyone else walks the
    /// classic way unless their Humanoid itself says Source, so that what
    /// follows a path stays on it.
    pub fn of(doc: &Document, humanoid: Ref, player: bool) -> Option<SourceMove> {
        let own = attributes(doc, humanoid);
        let style = |a: &Attributes| match a.get(STYLE)? {
            Variant::String(s) => Some(!s.eq_ignore_ascii_case(CLASSIC)),
            _ => None,
        };
        let own_style = own.and_then(style);
        if own_style == Some(false) || (!player && own_style.is_none()) {
            return None;
        }
        let place = default_scripts::character_settings(doc).and_then(|f| attributes(doc, f));
        if own_style.or_else(|| place.and_then(style)) == Some(false) {
            return None;
        }
        let find = |name: &str| own.and_then(|a| a.get(name)).or_else(|| place.and_then(|a| a.get(name)));
        let number = |name: &str, usual: f32| {
            let v = match find(name) {
                Some(Variant::Float64(v)) => *v as f32,
                Some(Variant::Float32(v)) => *v,
                _ => return usual,
            };
            if v.is_finite() { v.max(0.0) } else { usual }
        };
        let usual = SourceMove::default();
        Some(SourceMove {
            accelerate: number("Acceleration", usual.accelerate),
            friction: number("Friction", usual.friction),
            stop_speed: number("StopSpeed", usual.stop_speed),
            air_accelerate: number("AirAcceleration", usual.air_accelerate),
            air_speed: number("AirSpeed", usual.air_speed),
            max_speed: number("MaxSpeed", usual.max_speed),
            surf_cos: number("SurfAngle", mech::SOURCE_SURF_ANGLE).min(90.0).to_radians().cos(),
            auto_hop: !matches!(find("AutoHop"), Some(Variant::Bool(false))),
        })
    }

    /// How the place has its players move.
    pub fn for_players(doc: &Document) -> Option<SourceMove> {
        SourceMove::of(doc, Ref::none(), true)
    }

    /// The level velocity over the floor after `dt` on it.
    pub fn ground(&self, v: Vec3, wish: Vec3, walk_speed: f32, dt: f32) -> Vec3 {
        let stop = self.stop_speed * usual_walk(walk_speed);
        let speed = v.length();
        let slowed = if speed > 0.0 {
            v * ((speed - speed.max(stop) * self.friction * dt).max(0.0) / speed)
        } else {
            v
        };
        // (as if asked for at least the stop speed: a stick barely tilted
        // still beats the friction)
        let wished = wish.length();
        speed_up(slowed, wish, wished, self.accelerate * wished.max(stop) * dt)
    }

    /// The level velocity after `dt` in the air. Only what is missing in the
    /// direction asked for is added, and little of it: turning while strafing
    /// keeps some missing, so it keeps adding.
    pub fn air(&self, v: Vec3, wish: Vec3, walk_speed: f32, dt: f32) -> Vec3 {
        let walk = usual_walk(walk_speed);
        let wished = wish.length();
        let next = speed_up(v, wish, wished.min(self.air_speed * walk), self.air_accelerate * wished * dt);
        let (before, after) = (v.length(), next.length());
        let most = before.max(self.max_speed * walk);
        if self.max_speed > 0.0 && after > most { next * (most / after) } else { next }
    }

    /// Whether a floor is one to surf on instead of stand on.
    pub fn surfs(&self, normal: Vec3) -> bool {
        normal.y < self.surf_cos
    }

    /// The velocity on a slope the feet are `depth` under the surface of:
    /// nothing goes into it, and nothing along it is lost.
    pub fn surf(&self, v: Vec3, normal: Vec3, depth: f32) -> Vec3 {
        let out = v.dot(normal);
        if depth < 0.0 || out > mech::SOURCE_SURF_LEAVE {
            return v;
        }
        let up = (depth * mech::SOURCE_SURF_LIFT).min(mech::SOURCE_SURF_LEAVE);
        v + normal * (up - out)
    }
}

/// A character told to stand still (WalkSpeed 0) stops as others do.
fn usual_walk(walk_speed: f32) -> f32 {
    if walk_speed < 1.0 { mech::WALK_SPEED } else { walk_speed }
}

fn speed_up(v: Vec3, wish: Vec3, up_to: f32, by: f32) -> Vec3 {
    let direction = wish.normalize_or_zero();
    let missing = up_to - v.dot(direction);
    if missing > 0.0 { v + direction * by.min(missing) } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::InstanceBuilder;

    const DT: f32 = 1.0 / 240.0;
    const WALK: f32 = 16.0;

    #[test]
    fn running_speeds_up_and_slides_to_a_stop() {
        let m = SourceMove::default();
        let mut v = Vec3::ZERO;
        for _ in 0..12 {
            v = m.ground(v, Vec3::NEG_Z * WALK, WALK, DT);
        }
        assert!((3.0..10.0).contains(&v.length()), "not at once: {v}");
        for _ in 0..200 {
            v = m.ground(v, Vec3::NEG_Z * WALK, WALK, DT);
        }
        assert!((v.length() - WALK).abs() < 1e-3, "{v}");
        let (mut slid, mut time) = (0.0, 0.0);
        while v != Vec3::ZERO {
            v = m.ground(v, Vec3::ZERO, WALK, DT);
            slid += v.length() * DT;
            time += DT;
            assert!(time < 1.0);
        }
        assert!((1.5..3.5).contains(&slid) && (0.25..0.5).contains(&time), "{slid} studs in {time} s");
        // A stick barely tilted still walks.
        for _ in 0..240 {
            v = m.ground(v, Vec3::X * 1.0, WALK, DT);
        }
        assert!((v.x - 1.0).abs() < 1e-3, "{v}");
    }

    #[test]
    fn only_strafing_gains_speed_in_the_air() {
        let m = SourceMove::default();
        let start = Vec3::NEG_Z * WALK;
        let mut v = start;
        for _ in 0..240 {
            v = m.air(v, Vec3::NEG_Z * WALK, WALK, DT);
        }
        assert_eq!(v, start, "ahead alone adds nothing, and nothing is lost");
        for _ in 0..240 {
            v = m.air(v, Vec3::ZERO, WALK, DT);
        }
        assert_eq!(v, start);
        // Asking a little ahead of square to the velocity, sixty times a second.
        let mut last = v.length();
        for _ in 0..60 {
            let across = Vec3::new(-v.z, 0.0, v.x).normalize() * WALK;
            for _ in 0..4 {
                v = m.air(v, across, WALK, DT);
            }
            assert!(v.length() >= last);
            last = v.length();
        }
        assert!(last > WALK * 1.4, "{last}");
        for _ in 0..2400 {
            let across = Vec3::new(-v.z, 0.0, v.x).normalize() * WALK;
            v = m.air(v, across, WALK, DT);
        }
        assert!((v.length() - WALK * m.max_speed).abs() < 0.1, "up to the limit: {}", v.length());
    }

    #[test]
    fn a_steep_slope_turns_a_fall_into_speed() {
        let m = SourceMove::default();
        let normal = Vec3::new(0.0, 0.5, -0.866_025_4);
        assert!(m.surfs(normal) && !m.surfs(Vec3::new(0.0, 0.707_2, -0.707)));
        let v = m.surf(Vec3::new(20.0, -30.0, 0.0), normal, 0.0);
        assert!(v.dot(normal).abs() < 1e-4 && v.x == 20.0 && v.z < -5.0, "{v}");
        let away = normal * 30.0;
        assert_eq!(m.surf(away, normal, 0.5), away, "leaving it is left alone");
    }

    #[test]
    fn a_place_and_a_humanoid_can_change_it() {
        let mut doc = Document::new_place();
        let workspace = doc.workspace().unwrap();
        let hum = doc.dom.insert(workspace, InstanceBuilder::new("Humanoid"));
        assert_eq!(SourceMove::of(&doc, hum, true), Some(SourceMove::default()));
        assert_eq!(SourceMove::of(&doc, hum, false), None, "an NPC keeps to its path");

        let sp = default_scripts::child_named(&doc, doc.dom.root_ref(), "StarterPlayer").unwrap();
        let mut say = Attributes::new();
        say.insert("Friction".into(), Variant::Float64(2.0));
        say.insert(STYLE.into(), Variant::String(CLASSIC.into()));
        let folder = InstanceBuilder::new("Folder")
            .with_name(default_scripts::CHARACTER_SETTINGS)
            .with_property("Attributes", say);
        doc.dom.insert(sp, folder);
        assert_eq!(SourceMove::of(&doc, hum, true), None);

        let mut say = Attributes::new();
        say.insert(STYLE.into(), Variant::String(SOURCE.into()));
        say.insert("AutoHop".into(), Variant::Bool(false));
        doc.dom.get_by_ref_mut(hum).unwrap().properties.insert("Attributes".into(), Variant::Attributes(say));
        for player in [true, false] {
            let m = SourceMove::of(&doc, hum, player).unwrap();
            assert_eq!((m.friction, m.auto_hop, m.accelerate), (2.0, false, mech::SOURCE_ACCELERATE));
        }
    }
}
