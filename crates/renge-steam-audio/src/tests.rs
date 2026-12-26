use super::*;
use std::time::Instant;

/// Noise that is the same every time.
fn noise(seed: &mut u32) -> Block {
    std::array::from_fn(|_| {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / (1 << 23) as f32 - 1.0
    })
}

fn power(b: &Block) -> f32 {
    b.iter().map(|s| s * s).sum::<f32>() / FRAME as f32
}

/// The library is there wherever Valve has one.
fn phonon() -> Option<&'static Phonon> {
    let p = get();
    let has = cfg!(any(target_os = "macos", all(target_arch = "x86_64", any(windows, target_os = "linux"))));
    assert_eq!(p.is_some(), has, "the library should be beside the test (see build.rs)");
    p
}

/// Loudness at the left and right ear of noise from `direction`.
fn heard(p: &'static Phonon, direction: [f32; 3], blend: f32) -> [f32; 2] {
    let mut b = Binaural::new(p).unwrap();
    let (mut seed, mut out, mut sum, mut from) = (1, [[0.0; FRAME]; 2], [0.0; 2], 0.0);
    for n in 0..200 {
        let sound = noise(&mut seed);
        b.apply(direction, blend, &sound, &mut out);
        if n > 4 {
            from += power(&sound);
            sum[0] += power(&out[0]);
            sum[1] += power(&out[1]);
        }
    }
    sum.map(|s| (s / from).sqrt())
}

#[test]
fn a_sound_comes_from_its_side() {
    let Some(p) = phonon() else { return };
    let right = heard(p, [1.0, 0.0, 0.0], 1.0);
    let left = heard(p, [-1.0, 0.0, 0.0], 1.0);
    let front = heard(p, [0.0, 0.0, -1.0], 1.0);
    let back = heard(p, [0.0, 0.0, 1.0], 1.0);
    eprintln!("right {right:?} left {left:?} front {front:?} back {back:?}");
    assert!(right[1] > right[0] * 1.5 && left[0] > left[1] * 1.5);
    assert!((front[0] / front[1] - 1.0).abs() < 0.3, "a real head: nearly the same on both sides");
}

#[test]
fn walls_muffle_and_openings_do_not() {
    let Some(p) = phonon() else { return };
    // A wall across x = 0, from z = -5 to 5.
    let mesh = Mesh {
        vertices: vec![[0.0, -5.0, -5.0], [0.0, 5.0, -5.0], [0.0, 5.0, 5.0], [0.0, -5.0, 5.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        material_of: vec![0, 0],
        materials: vec![Material { absorption: [0.1; 3], scattering: 0.5, transmission: [0.5, 0.25, 0.125] }],
    };
    let scene = Scene::new(p, &mesh).unwrap();
    let mut between = Between::new(p, 16).unwrap();
    let ways = between.run(Some(&scene), [-3.0, 0.0, 0.0], &[(1, [3.0, 0.0, 0.0], 0.5), (2, [-3.0, 0.0, 4.0], 0.5)]);
    eprintln!("{ways:?}");
    assert_eq!(ways[0].open, 0.0);
    assert!((ways[0].through[0] - 0.5).abs() < 0.01 && (ways[0].through[2] - 0.125).abs() < 0.01);
    assert_eq!(ways[1].open, 1.0);
    // Sources come and go.
    let ways = between.run(Some(&scene), [-3.0, 0.0, 0.0], &[(2, [3.0, 0.0, 0.0], 0.5)]);
    assert_eq!(ways[0].open, 0.0);
    assert_eq!(between.run(None, [0.0; 3], &[(9, [1.0; 3], 0.5)]), [Way::CLEAR]);

    let mut walls = Walls::new(p).unwrap();
    let (mut seed, mut out) = (1, [0.0; FRAME]);
    let mut level = |way| {
        let (mut from, mut to) = (0.0, 0.0);
        for n in 0..50 {
            let sound = noise(&mut seed);
            walls.apply(way, &sound, &mut out);
            if n > 4 {
                from += power(&sound);
                to += power(&out);
            }
        }
        (to / from as f32).sqrt()
    };
    assert!((level(Way::CLEAR) - 1.0).abs() < 0.02);
    let through = level(Way { open: 0.0, through: [0.5, 0.25, 0.125] });
    assert!((0.05..0.5).contains(&through), "{through}");
}

fn box_of(size: f32, absorption: f32) -> Mesh {
    let h = size / 2.0;
    let vertices = (0..8).map(|i| [0, 1, 2].map(|k| if i >> k & 1 == 1 { h } else { -h })).collect();
    let quads = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
    let triangles: Vec<[i32; 3]> = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    Mesh {
        vertices,
        material_of: vec![0; triangles.len()],
        triangles,
        materials: vec![Material { absorption: [absorption; 3], scattering: 0.5, transmission: [0.0; 3] }],
    }
}

/// How loud a click is answered, early and after a third of a second.
fn answer(p: &'static Phonon, mesh: &Mesh) -> [f32; 2] {
    let quality = RoomQuality { rays: 2048, bounces: 16, seconds: 1.0, threads: 2 };
    let room = Arc::new(std::sync::Mutex::new(Room::new(p, quality).unwrap()));
    let scene = Scene::new(p, mesh).unwrap();
    let mut sound = RoomSound::new(&room).unwrap();
    let began = Instant::now();
    let found = room.lock().unwrap().run(&scene, &Ear::default());
    eprintln!("a room took {:?}", began.elapsed());
    let mut energy = [0.0; 2];
    let mut out = [[0.0; FRAME]; 2];
    // (it fades over to a new answer first)
    for _ in 0..40 {
        sound.apply(&found, &Ear::default(), true, &[0.0; FRAME], &mut out);
    }
    for n in 0..RATE as usize / FRAME {
        let mut click = [0.0; FRAME];
        click[0] = if n == 0 { 1.0 } else { 0.0 };
        sound.apply(&found, &Ear::default(), true, &click, &mut out);
        assert!(out.iter().flatten().all(|s| s.is_finite()));
        energy[(n * FRAME > RATE as usize / 3) as usize] += (power(&out[0]) + power(&out[1])) * FRAME as f32;
    }
    energy
}

#[test]
fn a_bare_room_rings_longer_than_a_soft_one_and_the_open_not_at_all() {
    let Some(p) = phonon() else { return };
    let (bare, soft, open) = (answer(p, &box_of(10.0, 0.05)), answer(p, &box_of(10.0, 0.7)), answer(p, &Mesh::default()));
    eprintln!("bare {bare:?} soft {soft:?} open {open:?}");
    assert!(bare[1] > soft[1] * 10.0);
    assert!(bare[0] > 0.0 && open[0] < bare[0] * 1e-3);
}

#[test]
fn a_reverb_rings_as_long_as_it_is_told() {
    let Some(p) = phonon() else { return };
    let ring = |seconds: f32| {
        let mut r = Reverb::new(p).unwrap();
        let mut out = [0.0; FRAME];
        let mut early = 0.0;
        let mut late = 0.0;
        for n in 0..2 * RATE as usize / FRAME {
            let mut click = [0.0; FRAME];
            click[0] = if n == 0 { 1.0 } else { 0.0 };
            r.apply([seconds; 3], &click, &mut out);
            let at = n * FRAME;
            if at < RATE as usize / 4 { early += power(&out) } else if at > RATE as usize { late += power(&out) }
        }
        (early * FRAME as f32, late * FRAME as f32)
    };
    let (short, long) = (ring(0.4), ring(3.0));
    eprintln!("short {short:?} long {long:?}");
    assert!(long.0 > 0.0 && long.1 > short.1 * 100.0);
}

/// It looks from both ends, and the two looks overlap in the last wall: `n`
/// closed walls let through what one side does to the power n + 1/2.
/// (renge-engine's acoustics.rs makes its materials from this.)
#[test]
fn every_wall_on_the_way_counts() {
    let Some(p) = phonon() else { return };
    let wall = |at: &[f32]| {
        let mut all = Mesh { materials: vec![Material { absorption: [0.1; 3], scattering: 0.5, transmission: [0.5; 3] }], ..Default::default() };
        for x in at {
            let mut one = box_of(1.0, 0.1);
            let from = all.vertices.len() as i32;
            all.vertices.extend(one.vertices.iter().map(|v| [x + v[0] * 0.3, v[1] * 20.0, v[2] * 20.0]));
            all.triangles.extend(one.triangles.iter().map(|t| t.map(|i| i + from)));
            all.material_of.append(&mut one.material_of);
        }
        let scene = Scene::new(p, &all).unwrap();
        Between::new(p, 16).unwrap().run(Some(&scene), [-5.0, 0.3, 0.7], &[(1, [5.0, 0.4, 0.9], 0.3)])[0].through[0]
    };
    let (one, two) = (wall(&[0.0]), wall(&[-1.0, 1.0]));
    assert!((one - 0.5f32.powf(1.5)).abs() < 0.01, "{one}");
    assert!((two - 0.5f32.powf(2.5)).abs() < 0.01, "{two}");
}
