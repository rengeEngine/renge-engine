//! Which ropes and rods there are; drives.rs joins and winds them.
use super::*;

impl Physics {
    /// Drops ropes destroyed or moved out of Workspace since they were seen.
    /// Once per frame (Physics::step): the document doesn't change between
    /// the frame's world steps.
    pub(super) fn prune_ropes(&mut self, doc: &Document) {
        if self.ropes.is_empty() { return; }
        let Some(ws) = self.root_of(doc) else { return; };
        self.ropes.retain(|&r| {
            let Some(i) = doc.dom.get_by_ref(r) else { return false };
            if i.class != "RopeConstraint" && i.class != "RodConstraint" { return false; }
            let mut p = i.parent();
            while let Some(a) = doc.dom.get_by_ref(p) {
                if p == ws { return true; }
                p = a.parent();
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbx_dom_weak::{InstanceBuilder, types::{CFrame, Vector3}};
    fn fixture(winch: bool) -> (Document, Physics, Ref) {
        let mut d = Document::new_place();
        let ws = d.workspace().unwrap();
        let anchor = d.dom.insert(ws, InstanceBuilder::new("Part").with_property("Anchored", true)
            .with_property("CFrame", CFrame::new(Vector3::new(0.0, 30.0, 0.0), CFrame::identity().orientation)));
        let bob = d.dom.insert(ws, InstanceBuilder::new("Part").with_property("CanCollide", false)
            .with_property("Size", Vector3::new(1.0, 1.0, 1.0))
            .with_property("CFrame", CFrame::new(Vector3::new(1.0, 20.05, 0.0), CFrame::identity().orientation)));
        let a = d.dom.insert(anchor, InstanceBuilder::new("Attachment"));
        let b = d.dom.insert(bob, InstanceBuilder::new("Attachment"));
        d.dom.insert(ws, InstanceBuilder::new("RopeConstraint").with_property("Attachment0", a)
            .with_property("Attachment1", b).with_property("Length", 10.0f32)
            .with_property("WinchEnabled", winch).with_property("WinchTarget", 5.0f32)
            .with_property("WinchResponsiveness", 50.0f32).with_property("WinchForce", 100000.0f32));
        let p = Physics::new(&mut d);
        (d, p, bob)
    }
    #[test]
    fn pendulum_period() {
        let (mut d, mut p, bob) = fixture(false);
        let dt = 1.0/240.0;
        let mut crossings = Vec::new();
        let mut previous = 1.0;
        for step in 0..2400 {
            p.step(&mut d, dt);
            let x = xform_of(&d, bob).unwrap().pos.x;
            if x < 0.0 && previous >= 0.0 { crossings.push(step as f32*dt); }
            previous=x;
        }
        let expected = std::f32::consts::TAU*(10.0/196.2f32).sqrt();
        assert!(crossings.len()>=3, "{crossings:?}");
        let period = crossings[2]-crossings[1];
        assert!((period-expected).abs()<0.12, "{period} vs {expected}");
    }
    #[test]
    fn winch_lifts_bob() {
        let (mut d, mut p, bob) = fixture(true);
        for _ in 0..600 { p.step(&mut d, 1.0/60.0); }
        let distance = xform_of(&d, bob).unwrap().pos.distance(Vec3::new(0.0,30.0,0.0));
        assert!(distance<6.0, "distance={distance}");
    }
}
