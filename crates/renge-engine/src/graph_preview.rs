//! An animation graph played on its own, on a player in a world of its own:
//! the picture in the graph window. The same code plays it as in a game.

use mlua::Function;
use rbx_dom_weak::types::{Ref, Variant};
use rbx_dom_weak::InstanceBuilder;
use renge_core::anim_graph::{self as graph, Param};
use renge_core::doc::Document;
use renge_core::math::{cf_mul, Xform};
use renge_core::{character, mech};

use crate::runtime::domains::anim::anim_tracks::{self, ActiveState};
use crate::runtime::{RunMode, Runtime, Side, World};

const DRIVER: &str = r#"
local animator, storage = ...
local track, graph
return function(what, a, b)
    if what == "play" then
        if track then track:Stop(0) end
        graph = storage:FindFirstChildOfClass("AnimationGraphDefinition")
        track = animator:LoadAnimation(graph)
        track.Looped = true
        return track
    elseif what == "start" then
        track:Play(0)
    elseif what == "set" then
        track:SetParameter(a, b)
    end
end
"#;

pub struct GraphPreview {
    runtime: Runtime,
    driver: Function,
    storage: Ref,
    animator: Ref,
    /// The player's bones, in the order of `character::library`.
    bones: Vec<Ref>,
    track: mlua::Value,
}

impl GraphPreview {
    pub fn new() -> Result<Self, String> {
        let runtime = Runtime::new()?;
        let mut doc = Document::new_place();
        doc.ensure_services();
        let root = doc.dom.root_ref();
        let (Some(space), Some(storage)) = (doc.workspace(), doc.find_child(root, "ReplicatedStorage")) else {
            return Err("no place for the preview".into());
        };
        let humanoid = InstanceBuilder::new("Humanoid").with_name("Humanoid").with_child(InstanceBuilder::new("Animator"));
        let model = crate::player_model::insert(&mut doc.dom, space, "Preview", mech::PLAYER_COLOR, humanoid);
        let find = |class: &str, name: &str| {
            let found = doc.dom.descendants_of(model).find(|i| i.class == class && i.name == name);
            found.map(|i| i.referent())
        };
        let bones: Option<Vec<Ref>> = character::library().bones.iter().map(|b| find("Bone", &b.name)).collect();
        let (Some(bones), Some(animator)) = (bones, find("Animator", "Animator")) else {
            return Err("the player has other bones".into());
        };
        let mut world = World::new(doc, RunMode::Edit);
        world.side = Side::Client;
        runtime.enter(world);
        let driver = (|| {
            runtime.bind_globals()?;
            let inst = |r| crate::runtime::inst_value(&runtime.lua, r);
            let args = (inst(animator)?, inst(storage)?);
            runtime.lua.load(DRIVER).set_name("=graph_preview").call::<Function>(args)
        })()
        .map_err(|e: mlua::Error| e.to_string())?;
        Ok(Self { runtime, driver, storage, animator, bones, track: mlua::Value::Nil })
    }

    fn call(&self, what: &str, a: impl mlua::IntoLua, b: impl mlua::IntoLua) -> Result<mlua::Value, String> {
        self.driver.call::<mlua::Value>((what, a, b)).map_err(|e| e.to_string())
    }

    /// Plays a graph (an encoded one) from its start, in place of the last.
    pub fn play(&mut self, graph: &[u8], params: &[(String, Param)]) -> Result<(), String> {
        {
            let mut world = self.runtime.world_mut().ok_or("no world")?;
            let doc = world.dm();
            let old = doc.dom.get_by_ref(self.storage).map(|i| i.children().to_vec()).unwrap_or_default();
            for r in old {
                doc.dom.destroy(r);
            }
            let made = doc.try_paste(graph, self.storage, "Preview")?;
            // (each its own address: what was loaded by the last one's is kept)
            let id = renge_core::anim_graph::new_guid().ok_or("no random numbers")?;
            for r in made {
                graph::set(doc, "", r, &[(graph::ID, Some(Variant::String(id.clone())))], None);
            }
            doc.mark_all();
        }
        self.track = self.call("play", mlua::Nil, mlua::Nil)?;
        for (name, value) in params {
            self.set(name, *value);
        }
        self.call("start", mlua::Nil, mlua::Nil).map(drop)
    }

    pub fn set(&self, name: &str, value: Param) {
        let _ = match value {
            Param::Number(n) => self.call("set", name, n),
            Param::Bool(b) => self.call("set", name, b),
        };
    }

    /// Goes on by `dt` seconds. What it had to say is given back.
    pub fn step(&mut self, dt: f64) -> Vec<String> {
        let failed = anim_tracks::step_animator(&self.runtime.lua, self.animator, dt).err().map(|e| e.to_string());
        let Some(mut world) = self.runtime.world_mut() else { return Vec::new() };
        let said = std::mem::take(&mut world.output);
        said.into_iter().map(|(_, line)| line).chain(failed).collect()
    }

    /// Whether all of the graph's animations have arrived.
    pub fn ready(&self) -> bool {
        anim_tracks::graph_ready(&self.runtime.lua, &self.track)
    }

    pub fn states(&self) -> Vec<ActiveState> {
        anim_tracks::active_states(&self.runtime.lua, &self.track)
    }

    /// Every bone from the feet, as `renge_core::pose::skinned` takes them.
    pub fn pose(&self) -> Vec<Xform> {
        let Some(world) = self.runtime.world_mut() else { return character::rest_pose().to_vec() };
        let mut out: Vec<Xform> = Vec::with_capacity(self.bones.len());
        for (bone, r) in character::library().bones.iter().zip(&self.bones) {
            let turned = match world.d().prop(*r, "Transform") {
                Some(Variant::CFrame(cf)) => cf_mul(&bone.rest, &Xform::from_cframe(&cf)),
                _ => bone.rest,
            };
            out.push(match bone.parent {
                Some(p) => cf_mul(&out[p], &turned),
                None => turned,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The player's graph goes through all of its states, and looks like it.
    #[test]
    fn the_player_graph_does_what_players_do() {
        let mut d = Document::new_place();
        d.ensure_services();
        let g = graph::new_player(&mut d).unwrap();
        let bytes = d.encode_local(&[g], false).unwrap();
        let mut p = GraphPreview::new().unwrap();
        p.play(&bytes, &graph::params(&d, g)).unwrap();
        let mut said = Vec::new();
        for _ in 0..400 {
            if p.ready() {
                break;
            }
            said.extend(p.step(0.0));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(p.ready(), "the animations arrive: {said:?}");
        let mut go = |p: &mut GraphPreview, seconds: f64| {
            for _ in 0..(seconds * 60.0) as usize {
                said.extend(p.step(1.0 / 60.0));
            }
            p.states()[0].name.clone()
        };
        assert_eq!(go(&mut p, 0.5), "Ground");
        let standing = p.pose();
        let foot = character::library().bones.iter().position(|b| b.name == "foot_l").unwrap();
        let moved = |a: &[Xform], b: &[Xform]| a[foot].pos.distance(b[foot].pos);
        p.set("Speed", Param::Number(16.0));
        let mut most = 0.0f32;
        for _ in 0..40 {
            go(&mut p, 0.05);
            most = most.max(moved(&standing, &p.pose()));
        }
        assert!(most > 0.8, "the feet run: {most}");
        p.set("InAir", Param::Bool(true));
        assert_eq!(go(&mut p, 0.05), "Jump");
        assert_eq!(p.states()[0].from, Some("s1".into()));
        assert_eq!(go(&mut p, 2.0), "Air");
        p.set("InAir", Param::Bool(false));
        p.set("Speed", Param::Number(0.0));
        assert_eq!(go(&mut p, 0.05), "Land");
        assert_eq!(go(&mut p, 2.0), "Ground");
        for (name, state) in [("Climbing", "Climb"), ("Swimming", "Swim"), ("Sitting", "Sit")] {
            p.set(name, Param::Bool(true));
            assert_eq!(go(&mut p, 0.5), state);
            p.set(name, Param::Bool(false));
            assert_eq!(go(&mut p, 0.5), "Ground");
        }
        p.set("Dead", Param::Bool(true));
        assert_eq!(go(&mut p, 4.0), "Dead");
        let head = character::library().bones.iter().position(|b| b.name == "head").unwrap();
        assert!(p.pose()[head].pos.y < 0.5 * standing[head].pos.y, "lies down");
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn formulas_are_checked() {
        let params = [("Speed".to_string(), Param::Number(0.0)), ("InAir".into(), Param::Bool(false))];
        let ok = |t: &str, yes_no| anim_tracks::formula_ok(t, &params, yes_no);
        assert!(ok("Speed > 5 and not InAir", true) && ok("InAir", true) && ok("Speed / 2", false));
        assert!(!ok("Speed", true) && !ok("InAir", false) && !ok("Sped > 5", true) && !ok("Speed >", true) && !ok("", true));
    }
}
