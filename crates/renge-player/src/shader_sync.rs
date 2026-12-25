//! Hands the shaders a scene uses to the renderer (renge-render's
//! custom_shader): their code, values and pictures, whenever they change, and
//! what's wrong with them to the Output.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};

use rbx_dom_weak::types::{Ref, Variant};
use renge_core::assets::{AssetStore, Fetch};
use renge_core::doc::{Document, Mark};
use renge_core::shader_class as class;
use renge_core::texture::{self, Decoded, Rgba};
use renge_core::time::Instant;
use renge_render::custom_shader::{CustomShaders, Look, Message, Mistake};
use renge_render::scene::{Scene, SceneChanges};

/// Shaders one document's scene uses.
#[derive(Default)]
struct Used {
    /// Read up to here in the document's journal.
    pos: u64,
    /// The shader each part is drawn with.
    parts: HashMap<Ref, Ref>,
    /// Name and look, as the renderer has them.
    looks: HashMap<Ref, (String, Look)>,
    /// The frame it was last drawn in.
    seen: u64,
}

pub struct ShaderSync {
    used: HashMap<u64, Used>,
    /// Shaders that stopped being used while the program ran.
    off: HashSet<Ref>,
    /// Pictures that can't be loaded, and those being decoded.
    missing: HashSet<String>,
    decoding: HashSet<String>,
    decoded: (Sender<(String, Decoded)>, Receiver<(String, Decoded)>),
    /// What to tell, once the code has stayed the same for a moment.
    untold: Vec<(Instant, Message)>,
    /// Told lately, and when.
    told: HashMap<String, Instant>,
    /// Code changed since it was first drawn, and when: somebody is writing it.
    edited: HashMap<Ref, Instant>,
    /// What's wrong with each shader's code as it is now.
    pub mistakes: HashMap<Ref, Option<Mistake>>,
}

impl Default for ShaderSync {
    fn default() -> Self {
        ShaderSync {
            used: HashMap::new(),
            off: HashSet::new(),
            missing: HashSet::new(),
            decoding: HashSet::new(),
            decoded: std::sync::mpsc::channel(),
            untold: Vec::new(),
            told: HashMap::new(),
            edited: HashMap::new(),
            mistakes: HashMap::new(),
        }
    }
}

/// The Shaders over the whole picture, in order: Lighting's, then the camera's.
fn screens(doc: &Document) -> Vec<Ref> {
    let camera = doc.workspace().and_then(|w| match doc.dom.get_by_ref(w)?.properties.get(&rbx_dom_weak::ustr("CurrentCamera")) {
        Some(Variant::Ref(c)) => Some(*c),
        _ => None,
    });
    let lighting = doc.find_child(doc.dom.root_ref(), "Lighting");
    let children = |r: Ref| doc.dom.get_by_ref(r).into_iter().flat_map(|i| i.children().iter().copied());
    lighting
        .into_iter()
        .chain(camera)
        .flat_map(children)
        .filter(|c| doc.dom.get_by_ref(*c).is_some_and(|i| i.class == class::CLASS) && class::enabled(doc, *c))
        .take(renge_core::mech::SHADER_SCREENS)
        .collect()
}

/// `r` as it is now; the code only when `old` isn't up to date with it.
fn read(doc: &Document, r: Ref, old: Option<&Look>) -> Option<(String, Look)> {
    let name = doc.dom.get_by_ref(r)?.name.clone();
    let source = match old {
        Some(l) => l.source.clone(),
        None => class::source(doc, r).into(),
    };
    Some((name, Look { source, params: class::params(doc, r), textures: std::array::from_fn(|k| class::texture(doc, r, k)) }))
}

impl ShaderSync {
    /// Brings the renderer up to date with `doc`; the parts to draw again
    /// because their shader got another place there.
    pub fn sync(&mut self, doc: &Document, scene: &Scene, changes: &SceneChanges, shaders: &mut CustomShaders, frame: u64, editing: bool) -> Vec<Ref> {
        let over = screens(doc);
        let known = self.used.contains_key(&doc.id);
        if self.used.is_empty() && over.is_empty() && !Self::any_part(scene, changes) {
            return Vec::new();
        }
        if shaders.is_empty() {
            // (a new renderer knows none of them)
            self.used.values_mut().for_each(|u| u.looks.clear());
        }
        let used = self.used.entry(doc.id).or_default();
        used.seen = frame;
        let end = doc.journal_end();
        // Which shader each part has.
        let mut follow = |r: Ref| match scene.get(r).and_then(|p| p.shader) {
            Some(s) => _ = used.parts.insert(r, s),
            None => _ = used.parts.remove(&r),
        };
        if changes.full || !known {
            scene.parts.iter().for_each(|p| follow(p.r));
            used.parts.retain(|r, _| scene.get(*r).is_some());
        } else {
            changes.changed.iter().chain(&changes.removed).for_each(|r| follow(*r));
        }
        let mut now: HashSet<Ref> = used.parts.values().copied().collect();
        now.extend(&over);
        // What changed about them.
        let mut dirty: HashMap<Ref, bool> = now.iter().filter(|r| !used.looks.contains_key(r)).map(|r| (*r, true)).collect();
        match doc.marks_since(used.pos) {
            None => dirty.extend(now.iter().map(|r| (*r, true))),
            Some(marks) => {
                for m in marks {
                    if let Mark::Prop(r, name) = m {
                        if now.contains(r) {
                            *dirty.entry(*r).or_default() |= *name == "Source";
                        }
                    }
                }
            }
        }
        used.pos = end;
        let mut out: Vec<(Ref, Option<(String, Look)>)> = Vec::new();
        for (r, code) in dirty {
            let old = used.looks.get(&r);
            let Some(new) = read(doc, r, old.map(|o| &o.1).filter(|_| !code)) else { continue };
            if old == Some(&new) {
                continue;
            }
            if old.is_some_and(|o| o.1.source != new.1.source) {
                self.edited.insert(r, Instant::now());
            }
            if old.is_none() && self.off.remove(&r) && editing {
                shaders.retry(&new.1);
            }
            if !old.is_some_and(|o| o.1.same_code(&new.1)) {
                self.mistakes.remove(&r);
                self.untold.retain(|(_, m)| m.shader != r);
            }
            used.looks.insert(r, new.clone());
            out.push((r, Some(new)));
        }
        let gone: Vec<Ref> = used.looks.keys().copied().filter(|r| !now.contains(r)).collect();
        for r in gone {
            used.looks.remove(&r);
            self.off.insert(r);
            self.mistakes.remove(&r);
            out.push((r, None));
        }
        // A document that isn't drawn any more (Play ended, a closed place).
        let old: Vec<u64> = self.used.iter().filter(|(_, u)| u.seen + 120 < frame).map(|(id, _)| *id).collect();
        for id in old {
            if let Some(u) = self.used.remove(&id) {
                let elsewhere = |r: &Ref| self.used.values().any(|u| u.looks.contains_key(r));
                out.extend(u.looks.into_keys().filter(|r| !elsewhere(r)).map(|r| (r, None)));
            }
        }
        if self.used.get(&doc.id).is_some_and(|u| u.looks.is_empty()) {
            self.used.remove(&doc.id);
        }
        let moved: HashSet<Ref> = shaders.set(out).into_iter().collect();
        shaders.set_screens(&over);
        if moved.is_empty() {
            return Vec::new();
        }
        let parts = self.used.get(&doc.id).map(|u| &u.parts);
        parts.into_iter().flatten().filter(|(_, s)| moved.contains(s)).map(|(p, _)| *p).collect()
    }

    fn any_part(scene: &Scene, changes: &SceneChanges) -> bool {
        if changes.full {
            return scene.parts.iter().any(|p| p.shader.is_some());
        }
        changes.changed.iter().any(|r| scene.get(*r).is_some_and(|p| p.shader.is_some()))
    }

    /// Loads the pictures the shaders read. Gives back what to tell about them.
    pub fn load_pictures(&mut self, shaders: &mut CustomShaders, store: &mut AssetStore, dir: Option<&Path>) -> Vec<String> {
        let mut say = Vec::new();
        let mut take = |id: String, d: Result<Rgba, String>, missing: &mut HashSet<String>, shaders: &mut CustomShaders| match d {
            Ok(image) => shaders.add_image(&id, &image),
            Err(why) => {
                say.push(format!("A shader's picture {id} can't be used: {why}"));
                missing.insert(id);
            }
        };
        while let Ok((id, d)) = self.decoded.1.try_recv() {
            self.decoding.remove(&id);
            take(id, d.map(|d| d.0), &mut self.missing, shaders);
        }
        let wanted: Vec<String> = shaders.images_wanted().map(str::to_owned).collect();
        for id in wanted {
            if self.missing.contains(&id) || self.decoding.contains(&id) {
                continue;
            }
            if let Some((_, image)) = renge_core::editable_source::image_pixels(&id) {
                take(id, Ok(image), &mut self.missing, shaders);
                continue;
            }
            match store.texture_content(&id, dir) {
                Fetch::Pending => {}
                Fetch::Unavailable(why) => take(id, Err(why), &mut self.missing, shaders),
                Fetch::Ready(bytes) if renge_core::assets::sync_decode() => take(id, texture::decode(&bytes), &mut self.missing, shaders),
                Fetch::Ready(bytes) => {
                    texture::decode_async(bytes, self.decoded.0.clone(), id.clone());
                    self.decoding.insert(id);
                }
            }
        }
        say
    }

    /// What the Output should say about the shaders now: code somebody is
    /// writing is left alone until they stop for a moment.
    pub fn messages(&mut self, shaders: &mut CustomShaders) -> Vec<String> {
        for m in shaders.take_messages() {
            self.mistakes.insert(m.shader, m.mistake.clone());
            self.untold.push((Instant::now(), m));
        }
        if self.untold.is_empty() {
            return Vec::new();
        }
        let pause = std::time::Duration::from_secs_f32(renge_core::mech::SHADER_TELL_AFTER_S);
        let ready = |m: &Message| self.edited.get(&m.shader).is_none_or(|t| t.elapsed() >= pause);
        let (tell, keep) = std::mem::take(&mut self.untold).into_iter().partition(|(_, m)| ready(m));
        self.untold = keep;
        let tell: Vec<(Instant, Message)> = tell;
        let lines = tell.into_iter().map(|(_, m)| match m.mistake {
            Some(_) => format!("Shader {}, {}", m.name, m.text),
            None => format!("Shader {}: {}", m.name, m.text),
        });
        // (Play's copy of the place has the same mistakes as the place)
        let again = std::time::Duration::from_secs_f32(renge_core::mech::SHADER_TELL_AGAIN_S);
        self.told.retain(|_, t| t.elapsed() < again);
        lines.filter(|l| self.told.insert(l.clone(), Instant::now()).is_none()).collect()
    }

    /// Something is still on its way: draw again soon.
    pub fn waiting(&self) -> bool {
        !self.untold.is_empty() || !self.decoding.is_empty()
    }
}
