use super::*;
use rbx_dom_weak::types::Vector3;
use renge_steam::local;

struct Editor {
    session: CoEdit,
    doc: Option<Document>,
}

impl Editor {
    fn poll(&mut self) {
        for e in self.session.poll(self.doc.as_mut()) {
            match e {
                Event::Loaded(d) => self.doc = Some(*d),
                Event::Ended(why) => panic!("session ended: {why}"),
                _ => {}
            }
        }
    }

    fn doc(&mut self) -> &mut Document {
        self.doc.as_mut().unwrap()
    }

    fn set(&mut self, r: Ref, key: &str, v: impl Into<Variant>) {
        self.doc().set_props("edit", vec![(r, ustr(key), v.into())], None);
    }

    fn rename(&mut self, r: Ref, name: &str) {
        self.doc().rename(r, name);
    }

    fn move_to(&mut self, r: Ref, parent: Ref) {
        self.doc().dom.transfer_within(r, parent);
        self.doc().mark_tree(r);
    }

    fn add(&mut self, parent: Ref, name: &str) -> Ref {
        let r = self.doc().dom.insert(parent, InstanceBuilder::new("Folder").with_name(name));
        self.doc().mark_tree(r);
        r
    }

    fn delete(&mut self, r: Ref) {
        self.doc().remove(&[r]);
    }
}

/// What the others should have too: every shared instance with its place,
/// name and properties.
fn dump(d: &Document) -> std::collections::BTreeMap<String, String> {
    Tree::of(d)
        .parents
        .iter()
        .map(|(r, parent)| {
            let i = d.dom.get_by_ref(*r).unwrap();
            let mut props: Vec<String> = wire_props(i).into_iter().map(|(k, v)| format!("{k}={v:?}")).collect();
            props.sort();
            (r.to_string(), format!("{} {} in {parent}: {}", i.class, i.name, props.join(" ")))
        })
        .collect()
}

fn session(guests: usize) -> Vec<Editor> {
    let (listener, door) = local::listener();
    let doc = Document::new_place();
    let mut all = vec![Editor { session: CoEdit::host_on(listener, &doc), doc: Some(doc) }];
    for _ in 0..guests {
        all.push(Editor { session: CoEdit::join_on(door.join()), doc: None });
    }
    until(&mut all, |all| all.iter().all(|e| e.doc.is_some()));
    settle(&mut all);
    all
}

fn until(all: &mut [Editor], done: impl Fn(&[Editor]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(all) {
        all.iter_mut().for_each(Editor::poll);
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs until everything sent has arrived, and checks everyone has the same.
fn settle(all: &mut [Editor]) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut same = 0;
    while same < 3 {
        for _ in 0..CO_EDIT_SEND_MS + 15 {
            all.iter_mut().for_each(Editor::poll);
            std::thread::sleep(Duration::from_millis(1));
        }
        let quiet = all.iter().all(|e| match &e.session.role {
            Role::Guest(g) => g.pending.is_empty() && !g.astray && !g.asked,
            Role::Host(_) => true,
        });
        let dumps: Vec<_> = all.iter().map(|e| dump(e.doc.as_ref().unwrap())).collect();
        if quiet && dumps.iter().all(|d| *d == dumps[0]) {
            same += 1;
            continue;
        }
        same = 0;
        if Instant::now() > deadline {
            for (n, d) in dumps.iter().enumerate() {
                for (k, v) in d {
                    if dumps[0].get(k) != Some(v) {
                        eprintln!("editor {n} has {k} {v}\n   the host {:?}", dumps[0].get(k));
                    }
                }
                for k in dumps[0].keys().filter(|k| !d.contains_key(*k)) {
                    eprintln!("editor {n} lacks {k} {}", dumps[0][k]);
                }
            }
            panic!("the documents differ");
        }
    }
}

fn part(d: &Document) -> Ref {
    d.find_named(d.dom.root_ref(), "Baseplate").unwrap()
}

#[test]
fn edits_reach_everyone_and_undo_goes_with_them() {
    let mut all = session(2);
    let base = part(all[0].doc.as_ref().unwrap());
    let ws = all[0].doc().workspace().unwrap();
    all[0].set(base, "Transparency", 0.5f32);
    all[1].rename(base, "Ground");
    let folder = all[2].add(ws, "Things");
    settle(&mut all);
    for e in &mut all {
        assert_eq!(e.doc().dom.get_by_ref(base).unwrap().name, "Ground");
        assert_eq!(e.doc().prop(base, "Transparency"), Some(Variant::Float32(0.5)));
        assert!(e.doc().exists(folder));
    }
    all[0].move_to(base, folder);
    settle(&mut all);
    assert_eq!(all[2].doc().dom.get_by_ref(base).unwrap().parent(), folder);
    all[1].delete(folder);
    settle(&mut all);
    assert!(all.iter_mut().all(|e| !e.doc().exists(base)));
    all[1].doc().undo().unwrap();
    settle(&mut all);
    for e in &mut all {
        assert_eq!(e.doc().dom.get_by_ref(base).unwrap().parent(), folder);
        assert_eq!(e.doc().dom.get_by_ref(base).unwrap().name, "Ground");
    }
    // An undo of something someone else removed changes nothing.
    all[0].delete(folder);
    settle(&mut all);
    while all[1].doc().undo().is_some() {}
    while all[1].doc().redo().is_some() {}
    settle(&mut all);
}

#[test]
fn the_same_thing_edited_at_once_ends_the_same_everywhere() {
    let mut all = session(2);
    let base = part(all[0].doc.as_ref().unwrap());
    for round in 0..5 {
        for (n, e) in all.iter_mut().enumerate() {
            e.set(base, "Size", Vector3::new(round as f32 + 1.0, n as f32 + 1.0, 1.0));
        }
        settle(&mut all);
    }
    // Moves that together would make a loop.
    let ws = all[0].doc().workspace().unwrap();
    let (a, b) = (all[0].add(ws, "A"), all[0].add(ws, "B"));
    settle(&mut all);
    all[1].move_to(a, b);
    all[2].move_to(b, a);
    settle(&mut all);
    let inner = if all[0].doc().dom.get_by_ref(a).unwrap().parent() == b { a } else { b };
    all[0].move_to(inner, ws);
    settle(&mut all);
    // Into something being removed.
    all[0].delete(a);
    all[1].move_to(b, a);
    settle(&mut all);
}

#[test]
fn terrain_painted_by_two_people_keeps_both() {
    let mut all = session(1);
    let terrain = {
        let d = all[0].doc();
        let ws = d.workspace().unwrap();
        d.find_child(ws, "Terrain").unwrap_or_else(|| {
            let t = d.dom.insert(ws, InstanceBuilder::new("Terrain").with_name("Terrain"));
            d.mark_tree(t);
            t
        })
    };
    let paint = |e: &mut Editor, at: i32| {
        let now = e.doc().dom.get_by_ref(terrain).unwrap().properties.get(&ustr("SmoothGrid")).and_then(voxels);
        let mut v = now.unwrap_or_else(Voxels::empty);
        v.set([at, 0, 0], 1, 1.0);
        e.set(terrain, "SmoothGrid", Variant::BinaryString(v.encode().into()));
    };
    paint(&mut all[0], 0);
    settle(&mut all);
    paint(&mut all[0], 100);
    paint(&mut all[1], 200);
    settle(&mut all);
    for e in &mut all {
        let v = e.doc().dom.get_by_ref(terrain).unwrap().properties.get(&ustr("SmoothGrid")).and_then(voxels).unwrap();
        assert!([0, 100, 200].iter().all(|&x| v.get(x, 0, 0).0 == 1));
    }
}

#[test]
fn an_overflowed_journal_still_brings_everyone_in_line() {
    let mut all = session(1);
    let base = part(all[0].doc.as_ref().unwrap());
    let ws = all[0].doc().workspace().unwrap();
    for e in [1, 0] {
        all[e].add(ws, "New");
        let old = all[e].add(ws, "Old");
        settle(&mut all);
        let d = all[e].doc();
        d.dom.get_by_ref_mut(base).unwrap().name = format!("Renamed by {e}");
        d.dom.destroy(old);
        d.mark_all();
        settle(&mut all);
        assert!(all.iter_mut().all(|x| !x.doc().exists(old)));
        assert!(all.iter_mut().all(|x| x.doc().dom.get_by_ref(base).unwrap().name == format!("Renamed by {e}")));
    }
}

#[test]
fn each_editor_keeps_its_camera_and_shows_it() {
    let mut all = session(2);
    let ws = all[0].doc().workspace().unwrap();
    let cam = all[0].doc().find_child(ws, "Camera").unwrap();
    all[0].set(cam, "FieldOfView", 33.0f32);
    settle(&mut all);
    assert_ne!(all[1].doc().prop(cam, "FieldOfView"), Some(Variant::Float32(33.0)));
    let base = part(all[0].doc.as_ref().unwrap());
    all[1].session.show([1.0, 2.0, 3.0, 0.5, 0.25], &[base]);
    until(&mut all, |all| {
        [0, 2].iter().all(|&n| {
            let p = all[n].session.people().iter().find(|p| !p.selection.is_empty());
            p.is_some_and(|p| p.selection == [base] && p.view == Some([1.0, 2.0, 3.0, 0.5, 0.25]))
        })
    });
    assert!(all.iter().all(|e| e.session.people().len() == 2));
    all.remove(1);
    until(&mut all, |all| all.iter().all(|e| e.session.people().len() == 1));
}

/// Someone deletes a folder and takes it back while another renames it and
/// puts something in it: the edits meant for the first one land in the second.
#[test]
fn edits_to_what_was_deleted_and_undone_are_not_lost() {
    let mut all = session(2);
    let ws = all[0].doc().workspace().unwrap();
    let folder = all[0].add(ws, "Folder");
    settle(&mut all);
    all[1].delete(folder);
    // (until the host has it, and before the guest hears)
    until(&mut all[..2], |all| all[0].doc.as_ref().is_some_and(|d| !d.exists(folder)));
    all[1].doc().undo();
    until(&mut all[..2], |all| all[0].doc.as_ref().is_some_and(|d| d.exists(folder)));
    all[2].rename(folder, "Renamed");
    let inside = all[2].add(folder, "Inside");
    settle(&mut all);
    for e in &mut all {
        assert_eq!(e.doc().dom.get_by_ref(folder).unwrap().name, "Renamed");
        assert!(e.doc().exists(inside));
    }
}

/// Someone moves a thing into a folder while another, who hasn't heard yet,
/// moves it elsewhere and deletes that folder.
#[test]
fn what_was_moved_out_of_a_deleted_folder_stays() {
    let mut all = session(2);
    let ws = all[0].doc().workspace().unwrap();
    let (thing, deleted, kept) = (all[0].add(ws, "Thing"), all[0].add(ws, "Deleted"), all[0].add(ws, "Kept"));
    settle(&mut all);
    all[1].move_to(thing, deleted);
    until(&mut all[..2], |all| {
        all[0].doc.as_ref().is_some_and(|d| d.dom.get_by_ref(thing).unwrap().parent() == deleted)
    });
    all[2].move_to(thing, kept);
    all[2].delete(deleted);
    settle(&mut all);
    for e in &mut all {
        assert_eq!(e.doc().dom.get_by_ref(thing).unwrap().parent(), kept);
        assert!(!e.doc().exists(deleted));
    }
}

/// Files the document uses reach everyone, whoever brought them.
#[test]
fn imported_files_are_announced_and_sent() {
    let mut all = session(2);
    let base = part(all[0].doc.as_ref().unwrap());
    let uri = renge_core::custom_assets::register("co-edit.mesh", vec![7; 300_000]);
    all[1].set(base, "MeshId", rbx_dom_weak::types::ContentId::from(uri.clone()));
    settle(&mut all);
    // (the editors share this process's files, so what each was told is what
    // there is to see)
    let told = |e: &Editor| match &e.session.role {
        Role::Host(h) => h.seats.iter().all(|s| s.pipe.files.told(&uri) && s.pipe.files.idle() && s.pipe.coming.idle()),
        Role::Guest(g) => g.pipe.files.told(&uri) && g.pipe.files.idle() && g.pipe.coming.idle(),
    };
    until(&mut all, |all| all.iter().all(told));
}

/// Many random edits at once, structure above all.
#[test]
fn random_edits_by_three_people_end_the_same() {
    for seed in 1..=6u64 {
        let mut all = session(2);
        let ws = all[0].doc().workspace().unwrap();
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut rnd = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % n
        };
        for step in 0..250 {
            let e = &mut all[rnd(3)];
            let d = e.doc();
            let folders: Vec<Ref> =
                d.dom.descendants_of(ws).filter(|i| i.class == "Folder").map(|i| i.referent()).collect();
            let into = |k: usize| folders.get(k).copied().unwrap_or(ws);
            let (a, b) = (into(rnd(folders.len() + 1)), into(rnd(folders.len() + 1)));
            match rnd(10) {
                0..=3 => drop(e.add(a, &format!("F{step}"))),
                4 | 5 if a != ws && !d.is_ancestor(a, b) && a != b => e.move_to(a, b),
                6 if a != ws => e.delete(a),
                7 => drop(d.undo()),
                8 => drop(d.redo()),
                9 if a != ws => e.rename(a, &format!("N{step}")),
                _ => {}
            }
            if rnd(4) == 0 {
                all.iter_mut().for_each(Editor::poll);
                std::thread::sleep(Duration::from_millis(rnd(12) as u64));
            }
        }
        settle(&mut all);
    }
}

/// A team test shows up for everyone, for who joins later too, and goes away.
#[test]
fn a_team_test_is_told_to_everyone() {
    let mut all = session(2);
    // The host's own is passed on; a guest's is under the guest's own ID.
    all[0].session.set_testing(Some(1));
    until(&mut all, |all| all[1..].iter().all(|e| e.session.people().iter().any(|p| p.id == 0 && p.testing == Some(1))));
    all[0].session.set_testing(None);
    all[1].session.set_testing(Some(999));
    until(&mut all, |all| {
        let of = |e: &Editor| e.session.people().iter().filter_map(|p| p.testing).collect::<Vec<_>>();
        of(&all[0]) == [2] && of(&all[2]) == [2]
    });
    all[1].session.set_testing(None);
    until(&mut all, |all| all.iter().all(|e| e.session.people().iter().all(|p| p.testing.is_none())));
}
