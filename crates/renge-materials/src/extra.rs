//! The extra materials, in their own colors: ready-made MaterialVariants.

use crate::base::{self, Fired, Glaze, Lawn, Rust, Stones, Wall};
use crate::canvas::{Canvas, Look, Px, Stroke};
use crate::field::Field;
use crate::math::*;
use crate::shapes::*;
use crate::wood::{self, Grain};
use crate::{Material, Set};

const fn m(key: &'static str, name: &'static str, base: u32, studs: f32, relief: f32, average: u32, loose: bool, paint: fn(&Canvas) -> Look) -> Material {
    Material {
        key,
        name,
        base,
        set: Set::Extra,
        studs,
        relief,
        average: [(average >> 16) as u8, (average >> 8) as u8, average as u8],
        loose,
        glow: [0.0; 3],
        paint,
    }
}

pub static LIST: &[Material] = &[
    m("red-bricks", "Red bricks", 848, 8.0, 0.08, 0xa78475, false, red_bricks),
    m("white-bricks", "White bricks", 848, 8.0, 0.08, 0xd7d1cd, false, white_bricks),
    m("mossy-bricks", "Mossy bricks", 848, 8.0, 0.15, 0x625f50, false, mossy_bricks),
    m("castle-wall", "Castle wall", 880, 10.0, 0.15, 0x7d776c, false, castle_wall),
    m("grassy-cobblestone", "Grassy cobblestone", 880, 10.0, 0.12, 0x989174, false, grassy_cobblestone),
    m("wet-stone", "Wet stone", 896, 8.0, 0.2, 0x555a60, false, wet_stone),
    m("gravel", "Gravel", 864, 6.0, 0.06, 0x878275, true, gravel),
    m("cracked-earth", "Cracked earth", 1360, 10.0, 0.12, 0x614732, false, cracked_earth),
    m("forest-floor", "Forest floor", 1360, 6.0, 0.08, 0x896739, true, forest_floor),
    m("stylized-grass", "Stylized grass", 1280, 10.0, 0.05, 0x587326, true, stylized_grass),
    m("trampled-snow", "Trampled snow", 1328, 10.0, 0.2, 0xd1dfeb, false, trampled_snow),
    Material { glow: [4.2, 1.15, 0.16], ..m("lava", "Lava", 804, 12.0, 0.2, 0xb04730, false, lava) },
    m("herringbone-wood", "Herringbone wood", 528, 8.0, 0.02, 0x936f4d, false, herringbone_wood),
    m("painted-wood", "Painted wood", 528, 8.0, 0.02, 0x6c6c6d, false, painted_wood),
    m("weathered-planks", "Weathered planks", 528, 8.0, 0.05, 0x574e45, false, weathered_planks),
    m("wooden-shingles", "Wooden shingles", 2308, 8.0, 0.12, 0x504a3f, false, wooden_shingles),
    m("bark", "Bark", 512, 6.0, 0.15, 0x867751, false, bark),
    m("bamboo", "Bamboo", 512, 6.0, 0.15, 0xa48e47, false, bamboo),
    m("woven-basket", "Woven basket", 512, 4.0, 0.08, 0x9a8266, false, woven_basket),
    m("rusty-metal", "Rusty metal", 1040, 8.0, 0.02, 0x884b27, true, rusty_metal),
    m("brushed-steel", "Brushed steel", 1088, 6.0, 0.0, 0x929598, false, brushed_steel),
    m("gold", "Gold", 1088, 8.0, 0.0, 0xdea650, true, gold),
    m("old-copper", "Old copper", 1088, 8.0, 0.0, 0x90b8ab, true, old_copper),
    m("corrugated-iron", "Corrugated iron", 1088, 8.0, 0.2, 0x8c8e90, false, corrugated_iron),
    m("carbon-fiber", "Carbon fiber", 1088, 2.0, 0.01, 0x2f2f32, false, carbon_fiber),
    m("hazard-stripes", "Hazard stripes", 1088, 8.0, 0.01, 0x796411, false, hazard_stripes),
    m("sci-fi-panels", "Sci-fi panels", 1088, 12.0, 0.1, 0x707273, false, sci_fi_panels),
    Material { glow: [0.4, 2.6, 1.2], ..m("circuit-board", "Circuit board", 1088, 6.0, 0.05, 0x3f7258, false, circuit_board) },
    m("hexagon-tiles", "Hexagon tiles", 2306, 8.0, 0.04, 0xd7d9da, false, hexagon_tiles),
    m("bathroom-tiles", "Bathroom tiles", 2306, 8.0, 0.03, 0x43b5d3, false, bathroom_tiles),
    m("crackled-ceramic", "Crackled ceramic", 2306, 6.0, 0.0, 0xa3bbae, true, crackled_ceramic),
    m("checkered-marble", "Checkered marble", 784, 8.0, 0.0, 0x6d5f54, false, checkered_marble),
    m("terrazzo", "Terrazzo", 784, 6.0, 0.0, 0xcac3bd, true, terrazzo),
    m("stucco", "Stucco", 2310, 8.0, 0.03, 0xbebfbb, true, stucco),
    m("quilted-leather", "Quilted leather", 2309, 4.0, 0.08, 0x84523a, false, quilted_leather),
    m("denim", "Denim", 1312, 2.0, 0.005, 0x4a6785, false, denim),
    m("knitted-wool", "Knitted wool", 1312, 3.0, 0.02, 0xcfc3b2, false, knitted_wool),
];

// ------------------------------------------------------------------ bricks

fn red_bricks(c: &Canvas) -> Look {
    let fired = Fired::new(c, 1010);
    let soot = c.clouds(3, 4, 1015);
    let w = Wall { cols: 4, rows: 12, seed: 1000, joint: 0.1, worn: 1.0, depth: 0.17 };
    base::wall(c, &w, rgb(0xb8ada0), 0.4, |p, i, _| {
        let color = ramp(&[(0.0, rgb(0x8a4434)), (0.35, rgb(0xa9543c)), (0.75, rgb(0xb8664a)), (1.0, rgb(0xc88566))], rnd(p.id, 9));
        let mut px = fired.face(p, i, color, 0.09);
        px.color = mul(px.color, 1.0 - smooth(0.55, 0.9, soot.v[i]) * 0.2);
        px
    })
}

fn white_bricks(c: &Canvas) -> Look {
    let fired = Fired::new(c, 1030);
    let peel = c.rough(9, 6, 1035);
    let w = Wall { cols: 4, rows: 12, seed: 1020, joint: 0.08, worn: 0.6, depth: 0.12 };
    base::wall(c, &w, rgb(0xcfcbc3), 1.0, |p, i, _| {
        let paint = Px { color: mul(rgb(0xf4f2ec), 1.0 + srnd(p.id, 1) * 0.035), rough: 0.55, ..fired.face(p, i, [0.93, 0.92, 0.89], 0.03) };
        let bare = fired.face(p, i, rgb(0xb27a63), 0.1);
        let k = smooth(0.76, 0.8, peel.v[i] + srnd(p.id, 8) * 0.06);
        let mut px = paint.under(bare, k);
        px.height -= k * 0.05;
        px
    })
}

fn mossy_bricks(c: &Canvas) -> Look {
    let fired = Fired::new(c, 1050);
    let w = Wall { cols: 4, rows: 12, seed: 1040, joint: 0.12, worn: 1.3, depth: 0.2 };
    let mut look = base::wall(c, &w, rgb(0x8f877a), 0.5, |p, i, _| {
        fired.face(p, i, ramp(&[(0.0, rgb(0x7d5645)), (0.6, rgb(0x9a6b54)), (1.0, rgb(0xa99078))], rnd(p.id, 9)), 0.1)
    });
    // Moss starts in the joints and spreads over whole patches.
    let big = c.clouds(3, 5, 1056);
    let tuft = c.rough(44, 4, 1057);
    let grit = c.grain(1058);
    for (i, p) in look.px.iter_mut().enumerate() {
        let k = smooth(0.52, 0.72, big.v[i] * 0.85 + (0.75 - p.height) * 0.42 + (tuft.v[i] - 0.5) * 0.3);
        let t = tuft.v[i] * 0.8 + grit.v[i] * 0.2;
        let moss = Px {
            color: ramp(&[(0.1, rgb(0x33421c)), (0.5, rgb(0x5c7030)), (0.9, rgb(0x94a550))], t),
            tint: 0.3,
            rough: 0.97,
            height: p.height * 0.72 + 0.2 + (t - 0.4) * 0.34,
            ..Px::default()
        };
        *p = p.under(moss, k);
    }
    look
}

// ------------------------------------------------------------------ stone

/// Courses of blocks of uneven height and length.
fn castle_wall(c: &Canvas) -> Look {
    const COURSES: [(f32, i32); 6] = [(0.0, 3), (0.2, 4), (0.36, 3), (0.55, 5), (0.68, 3), (0.86, 4)];
    let bx = c.clouds(9, 4, 1060);
    let by = c.clouds(9, 4, 1061);
    let fine = c.rough(22, 5, 1062);
    let blot = c.clouds(6, 4, 1063);
    let grit = c.rough(70, 3, 1064);
    let damp = c.streaks(8, 3, 4, 1065);
    c.paint(0.4, 0.9, |i, u, v| {
        let (x, y) = (fract(u + (bx.v[i] - 0.5) * 0.02), fract(v + (by.v[i] - 0.5) * 0.02));
        let row = COURSES.iter().rposition(|r| y >= r.0).unwrap_or(0);
        let top = COURSES[row].0;
        let tall = COURSES.get(row + 1).map_or(1.0, |r| r.0) - top;
        let mut p = boards(x, 0.5, COURSES[row].1, 1, 0.55, 1066 + row as u32);
        p.y = (y - top) / tall;
        let wide = p.edge / p.x.min(1.0 - p.x).max(1e-4);
        let e = rounded(&p, wide.min(1.0), tall, 0.025) * c.studs - 0.07 + (fine.v[i] - 0.5) * 0.08;
        let on = smooth(-0.01, 0.05, e);
        let t = sat(e / 0.42);
        let dome = 1.0 - (1.0 - t) * (1.0 - t);
        let tone = 0.62 + srnd(p.id, 1) * 0.12 + (blot.v[i] - 0.5) * 0.2 + (fine.v[i] - 0.5) * 0.22 - smooth(0.6, 0.9, damp.v[i]) * 0.1;
        let stone = Px {
            color: warm(gray(tone), 0.05 + srnd(p.id, 2) * 0.06),
            rough: 0.84 + (fine.v[i] - 0.5) * 0.16,
            height: 0.42 + dome * 0.34 + srnd(p.id, 3) * 0.07 + (fine.v[i] - 0.5) * 0.24,
            ..Px::default()
        };
        let mortar = Px { color: mul(rgb(0x8d8678), 0.72 + grit.v[i] * 0.4), rough: 0.96, height: 0.2 + grit.v[i] * 0.12, ..Px::default() };
        mortar.under(stone, on)
    })
}

fn grassy_cobblestone(c: &Canvas) -> Look {
    let s = base::lawn(c, &Lawn { seed: 1070, count: 90.0, length: 0.42, width: 0.028, bend: 0.8 });
    let fine = c.rough(30, 5, 1071);
    let blot = c.clouds(12, 4, 1072);
    let wild = c.clouds(5, 4, 1073);
    let grit = c.rough(60, 3, 1074);
    let set = Stones { cells: 7, seed: 1075, jitter: 0.7, reach: 0.66, round: 0.34, gap: 0.05 };
    let mut look = base::stones(
        c,
        &set,
        |q, i| {
            let t = mix(0.56, 0.78, rnd(q.id, 1)) + (blot.v[i] - 0.5) * 0.2 + (fine.v[i] - 0.5) * 0.18;
            Px { color: warm(gray(t), 0.03 + srnd(q.id, 2) * 0.05), rough: 0.78 + (fine.v[i] - 0.5) * 0.16, height: 0.9 + (fine.v[i] - 0.5) * 0.14, ..Px::default() }
        },
        |i| Px { color: mul(rgb(0x5a4d38), 0.6 + grit.v[i] * 0.7), tint: 0.3, rough: 0.97, height: 0.06 + grit.v[i] * 0.16, ..Px::default() },
        0.42,
    );
    for (i, p) in look.px.iter_mut().enumerate() {
        let id = s.id[i];
        if id == 0 {
            continue;
        }
        let h = 0.1 + s.height[i] * 0.52 + (wild.v[i] - 0.5) * 0.34;
        if h > p.height {
            let t = s.height[i];
            let blade = Px {
                color: mul(mix3(rgb(0x4c6a26), rgb(0xa3bd58), sat(t * 0.9 + srnd(id, 12) * 0.16)), 0.85),
                tint: 0.3,
                rough: 0.75,
                height: h,
                ..Px::default()
            };
            *p = p.under(blade, smooth(0.0, 0.04, h - p.height));
        }
    }
    look
}

fn wet_stone(c: &Canvas) -> Look {
    // Flags of slate with water standing in the joints.
    let bx = c.clouds(6, 5, 1080);
    let by = c.clouds(6, 5, 1081);
    let line = c.streaks(5, 20, 5, 1082);
    let fine = c.rough(26, 5, 1083);
    let pool = c.clouds(4, 4, 1084);
    let cells = Cells::new(5, 0.75, 1085);
    c.paint(0.2, 0.7, |i, u, v| {
        let (q, e) = cells.border(u + (bx.v[i] - 0.5) * 0.05, v + (by.v[i] - 0.5) * 0.05);
        let e = e * c.studs / 5.0;
        let top = smooth(0.05, 0.2, e);
        let h = 0.12 + top * (0.42 + srnd(q.id, 1) * 0.08) + (line.v[i] - 0.5) * 0.26 * top + (fine.v[i] - 0.5) * 0.14;
        let level = 0.3 + (pool.v[i] - 0.5) * 0.4;
        let water = smooth(level + 0.06, level - 0.03, h);
        let t = 0.52 + srnd(q.id, 2) * 0.1 + (line.v[i] - 0.5) * 0.2 + (fine.v[i] - 0.5) * 0.16;
        Px {
            color: mul(warm(gray(t), srnd(q.id, 3) * 0.05 - 0.02), mix(1.0, 0.78, water) * mix(0.75, 1.0, top)),
            rough: mix(0.26 + (fine.v[i] - 0.5) * 0.16 + (1.0 - line.v[i]) * 0.1, 0.03, water),
            height: mix(h, level, water),
            ..Px::default()
        }
    })
}

fn gravel(c: &Canvas) -> Look {
    let n = c.n;
    // Sharp little stones, three sizes over each other.
    let fine = c.rough(50, 4, 1090);
    let grit = c.grain(1091);
    let bx = c.clouds(40, 2, 1092);
    let layers: Vec<Vec<(f32, u32)>> = [(38, 0.55), (24, 0.5), (15, 0.34)]
        .into_iter()
        .enumerate()
        .map(|(k, (cells, share))| {
            let q = Cells::new(cells, 1.0, 1093 + k as u32);
            let mut stones = vec![(0.0f32, 0u32); n * n];
            crate::field::rows(n, &mut stones, |y, row| {
                for (x, o) in row.iter_mut().enumerate() {
                    let (u, v) = ((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32);
                    let w = (bx.v[y * n + x] - 0.5) * 0.1 / cells as f32;
                    let (a, e) = q.border(u + w, v - w);
                    if (rnd(a.id, 1) < share || k == 0) && e > 0.03 {
                        // Flat faces meeting in an edge.
                        let tilt = a.dx * srnd(a.id, 2) + a.dy * srnd(a.id, 3);
                        *o = (sat((e - 0.03) / 0.3).min(0.75 + tilt * 0.9), a.id);
                    }
                }
            });
            stones
        })
        .collect();
    c.paint(0.4, 1.0, |i, _, _| {
        let mut p = Px { color: mul(rgb(0x5c5348), 0.7 + grit.v[i] * 0.4), rough: 0.96, height: 0.02 + grit.v[i] * 0.04, ..Px::default() };
        for (k, stones) in layers.iter().enumerate() {
            let (h, id) = stones[i];
            if h <= 0.0 {
                continue;
            }
            let t = mix(0.46, 0.84, rnd(id, 4)) + (fine.v[i] - 0.5) * 0.16 + (grit.v[i] - 0.5) * 0.05;
            let stone = Px { color: warm(gray(t), srnd(id, 5) * 0.09 + 0.02), rough: 0.82, height: 0.1 + k as f32 * 0.16 + h * (0.24 + k as f32 * 0.12), ..Px::default() };
            p = p.under(stone, smooth(0.0, 0.12, h));
        }
        p
    })
}

// ------------------------------------------------------------------ ground

fn cracked_earth(c: &Canvas) -> Look {
    let bx = c.clouds(8, 5, 1100);
    let by = c.clouds(8, 5, 1101);
    let big = Cells::new(6, 0.9, 1102);
    let small = Cells::new(17, 0.95, 1103);
    let fine = c.rough(30, 5, 1104);
    let blot = c.clouds(4, 5, 1105);
    let grit = c.grain(1106);
    c.paint(0.36, 0.9, |i, u, v| {
        let (x, y) = (u + (bx.v[i] - 0.5) * 0.045, v + (by.v[i] - 0.5) * 0.045);
        let (q, e) = big.border(x, y);
        let e = e * c.studs / 6.0;
        let (_, s) = small.border(x, y);
        let w = 0.03 + blot.v[i] * 0.07;
        let crack = smooth(w, w * 0.3, e);
        let hair = smooth(0.05, 0.0, s) * smooth(0.35, 0.65, blot.v[i]) * 0.55;
        // Plates curl up at the rim.
        let curl = smooth(0.5, 0.08, e) * 0.16;
        let t = 0.72 + srnd(q.id, 1) * 0.06 + (blot.v[i] - 0.5) * 0.16 + (fine.v[i] - 0.5) * 0.16 + curl * 0.35 + (grit.v[i] - 0.5) * 0.05;
        Px {
            color: mix3(mul(rgb(0xe2bf96), t * 1.1), rgb(0x3d2c1e), sat(crack * 0.9 + hair * 0.35)),
            rough: 0.92,
            height: (0.56 + curl + srnd(q.id, 2) * 0.05 + (fine.v[i] - 0.5) * 0.12) * (1.0 - crack * 0.9) - hair * 0.16,
            ..Px::default()
        }
    })
}

fn forest_floor(c: &Canvas) -> Look {
    let mut s = c.strokes();
    let k = 1.0 / c.studs;
    let needles = (60.0 * c.studs * c.studs) as u32;
    for i in 0..needles {
        let h = hash(i as i32, 1, 1110);
        let from = i as f32 / needles as f32 * 0.3;
        s.draw(
            &Stroke { u: rnd(h, 1), v: rnd(h, 2), turn: rnd(h, 3), length: mix(0.2, 0.5, rnd(h, 4)) * k, width: 0.009 * k, bend: srnd(h, 5) * 0.3, from, to: from + 0.05, round: 0.04 },
            h | 1,
            |_| 1.0,
        );
    }
    let leaves = (18.0 * c.studs * c.studs) as u32;
    for i in 0..leaves {
        let h = hash(i as i32, 2, 1111);
        let from = 0.3 + i as f32 / leaves as f32 * 0.5;
        s.draw(
            &Stroke { u: rnd(h, 1), v: rnd(h, 2), turn: rnd(h, 3), length: mix(0.32, 0.62, rnd(h, 4)) * k, width: mix(0.09, 0.16, rnd(h, 5)) * k, bend: srnd(h, 6) * 0.35, from, to: from + srnd(h, 7) * 0.12, round: srnd(h, 8) * 0.12 },
            (h | 1) & !2,
            // Broad with a wavy edge and a point.
            |t| 1.9 * (t * (1.0 - t)).max(0.0).sqrt() * (1.0 - t * 0.3) * (0.88 + 0.12 * sin_turn(t * 5.0)),
        );
    }
    let soil = c.rough(24, 5, 1112);
    let fine = c.rough(50, 3, 1113);
    let blot = c.clouds(4, 4, 1114);
    c.paint(0.4, 0.7, |i, _, _| {
        let earth = Px { color: mix3(rgb(0x40332a), rgb(0x655240), soil.v[i]), rough: 0.96, height: soil.v[i] * 0.16, ..Px::default() };
        let id = s.id[i];
        if id == 0 {
            return earth;
        }
        let [t, a] = s.at[i];
        if id & 2 != 0 {
            return Px { color: mix3(rgb(0x5f4326), rgb(0x9a7440), rnd(id, 9)), rough: 0.85, height: s.height[i], ..Px::default() };
        }
        let age = rnd(id, 9);
        let color = ramp(&[(0.0, rgb(0x5e4430)), (0.35, rgb(0x7d5a3a)), (0.6, rgb(0x966a42)), (0.85, rgb(0x9a7c4e)), (1.0, rgb(0x80774c))], age);
        let rib = smooth(0.09, 0.0, a.abs());
        let veins = smooth(0.72, 1.0, tri(t * 7.0 - a.abs() * 1.6)) * 0.6;
        let tone = 0.82 + (fine.v[i] - 0.5) * 0.35 + (blot.v[i] - 0.5) * 0.2 + rib * 0.16 + veins * 0.1 - a * a * 0.12;
        Px { color: mul(color, tone), rough: 0.72 + srnd(id, 10) * 0.12, height: s.height[i] - rib * 0.02, ..Px::default() }
    })
}

/// Flat, bright tufts in a few clear tones.
fn stylized_grass(c: &Canvas) -> Look {
    let mut s = c.strokes();
    let k = 1.0 / c.studs;
    let count = (11.0 * c.studs * c.studs) as u32;
    for i in 0..count {
        let tuft = hash(i as i32, 1, 1120);
        let (u, v) = (rnd(tuft, 1), rnd(tuft, 2));
        let from = i as f32 / count as f32 * 0.6;
        // A fan of three to five blades.
        let blades = 3 + (rnd(tuft, 3) * 3.0) as i32;
        for b in 0..blades {
            let h = hash(b, tuft as i32, 1121);
            let fan = (b as f32 + 0.5) / blades as f32 - 0.5;
            s.draw(
                &Stroke { u: u + fan * 0.12 * k, v, turn: 0.75 + fan * 0.3 + srnd(h, 1) * 0.03, length: mix(0.4, 0.8, rnd(h, 2)) * k, width: mix(0.055, 0.085, rnd(h, 3)) * k, bend: fan * 0.7, from, to: from + 0.3, round: 0.05 },
                (tuft | 1) ^ ((b as u32) << 1),
                |t| 1.0 - t * t,
            );
        }
    }
    let blot = c.clouds(3, 2, 1122);
    c.paint(0.22, 0.4, |i, _, _| {
        let id = s.id[i];
        let [t, a] = s.at[i];
        let patch = smooth(0.35, 0.65, blot.v[i]);
        let low = mix3(rgb(0x5a9a3c), rgb(0x6fae45), patch);
        if id == 0 {
            return Px { color: low, rough: 0.85, height: 0.02, ..Px::default() };
        }
        // Three tones, no in-between.
        let tone = (rnd(id >> 4, 5) * 3.0).floor() * 0.5;
        let tip = mix3(rgb(0x8cc957), rgb(0xb4e070), tone);
        let color = mix3(low, tip, smooth(0.0, 0.85, t));
        Px { color: mul(color, if a > 0.0 { 1.0 } else { 0.94 }), rough: 0.8, height: s.height[i], ..Px::default() }
    })
}

fn trampled_snow(c: &Canvas) -> Look {
    let drift = c.clouds(3, 4, 1130);
    let fine = c.rough(50, 4, 1131);
    let grit = c.grain(1132);
    let n = c.n;
    // Boot prints: two lines of steps, one each way. Depth pressed in, and
    // the snow pushed up around them.
    let mut dent = Field::new(n);
    let px = n as f32 / c.studs;
    let mut boot = |cx: f32, cy: f32, turn: f32, left: bool| {
        let (dx, dy) = (cos_turn(turn), sin_turn(turn));
        let r = (1.1 * px) as i32;
        for y in -r..=r {
            for x in -r..=r {
                let (qx, qy) = (x as f32 / px, y as f32 / px);
                // Along and across the boot, in studs.
                let a = qx * dx + qy * dy;
                let b = (qx * -dy + qy * dx) * if left { -1.0 } else { 1.0 };
                let half = if a > -0.12 { 0.24 - (a - 0.22) * (a - 0.22) * 0.35 } else { 0.2 };
                let waist = smooth(0.05, 0.16, (a + 0.16).abs());
                let end = (a / 0.68).abs();
                let e = ((half * (1.0 - end * end * end * end).max(0.0).sqrt() - (b - a * 0.06).abs()) * 1.0).min(0.68 - a.abs());
                if e < -0.2 {
                    continue;
                }
                let inside = smooth(-0.02, 0.06, e);
                let tread = smooth(0.35, 0.65, tri(a * 5.0)) * 0.16 * smooth(0.03, 0.07, e);
                let rim = smooth(-0.18, -0.03, e) * (1.0 - inside) * 0.16;
                let d = inside * (0.62 + 0.18 * waist - tread) - rim;
                let i = ((cy * n as f32) as i32 + y).rem_euclid(n as i32) as usize * n + ((cx * n as f32) as i32 + x).rem_euclid(n as i32) as usize;
                if d.abs() > dent.v[i].abs() && d > dent.v[i].min(0.0) - 1.0 {
                    dent.v[i] = d;
                }
            }
        }
    };
    for (line, (x0, turn)) in [(0.24, 0.75), (0.72, 0.25)].into_iter().enumerate() {
        for s in 0..6 {
            let left = s % 2 == 0;
            let h = hash(s, line as i32, 1133);
            let side = if left { -0.034 } else { 0.034 };
            boot(x0 + side + srnd(h, 1) * 0.01 + sin_turn(s as f32 / 6.0) * 0.05, (s as f32 + 0.5) / 6.0 + srnd(h, 2) * 0.012, turn + srnd(h, 3) * 0.03, left);
        }
    }
    let dent = dent.blur(0.0015);
    c.paint(0.36, 0.35, |i, _, _| {
        let d = dent.v[i];
        let h = sat(0.6 + (drift.v[i] - 0.5) * 0.3 + (fine.v[i] - 0.5) * 0.09 * (1.0 - sat(d)) - d * 0.55 + (grit.v[i] - 0.5) * 0.02);
        let sparkle = smooth(0.985, 1.0, grit.v[i]);
        Px {
            color: mix3(warm(gray(0.95 + (drift.v[i] - 0.5) * 0.05), -0.01), rgb(0xb9c9dd), sat(d) * 0.55),
            rough: 0.72 - sparkle * 0.5 - sat(d) * 0.18,
            height: h,
            ..Px::default()
        }
    })
}

fn lava(c: &Canvas) -> Look {
    let (crack, fine, edge) = base::crust(c, 1140, 5, 0.045);
    let rough = c.rough(14, 6, 1150);
    let flow = c.clouds(6, 5, 1151);
    let soft = crack.blur(0.012);
    c.paint(0.5, 0.7, |i, _, _| {
        let hot = sat(soft.v[i] * 1.25 - (flow.v[i] - 0.5) * 0.5);
        let glow = sat(hot * hot * 0.95 + fine.v[i] * soft.v[i] * 0.8 + fine.v[i] * 0.1);
        let rock = mul(rgb(0x5a4038), 0.55 + rough.v[i] * 0.8);
        Px {
            color: mix3(rock, ramp(&[(0.2, rgb(0xb8300c)), (0.55, rgb(0xff6a14)), (0.9, rgb(0xffc348))], glow), smooth(0.08, 0.45, glow)),
            tint: 1.0 - smooth(0.05, 0.4, glow),
            rough: mix(0.88, 0.5, glow),
            height: mix(smooth(0.02, 0.3, edge.v[i]) * 0.55 + rough.v[i] * 0.34, 0.12 + flow.v[i] * 0.1, smooth(0.3, 0.8, soft.v[i])),
            glow,
            metal: 0.0,
        }
    })
}

// -------------------------------------------------------------------- wood

fn herringbone_wood(c: &Canvas) -> Look {
    let grain = Grain::new(c, 1160);
    let long = 4;
    let turns = 1;
    // One block, in tiles.
    let wide = 1.0 / ((long * turns * 2) as f32 * std::f32::consts::SQRT_2) * 1.0;
    c.paint(0.03, 1.0, |i, u, v| {
        let _ = i;
        let (p, _) = herringbone(u, v, long, turns * 2, 1161);
        let cut = grain.cut(p.x * wide * long as f32, p.y * wide, p.id, 30.0, wide, wide * long as f32);
        let mut px = wood::board(&cut, p.id, rgb(0xcf9f6c), rgb(0x8a5a34), 0.13);
        let e = p.edge * c.studs;
        let top = smooth(0.004, 0.03, e);
        px.color = mul(px.color, mix(0.35, 1.0, top));
        px.rough = mix(0.8, 0.26 + cut.ring * 0.08 + cut.pore * 0.1, top);
        px.height = mix(0.2, 0.7 + (px.height - 0.75) * 0.4 + srnd(p.id, 6) * 0.03, smooth(0.0, 0.05, e));
        px
    })
}

fn painted_wood(c: &Canvas) -> Look {
    let (pieces, mut look) = base::planks(c, 1170, 1, 8, rgb(0xc7a884), rgb(0x85664a), 0.08, 0.02);
    let peel = c.streaks(8, 26, 6, 1180);
    let where_ = c.clouds(4, 4, 1181);
    let fine = c.streaks(10, 60, 3, 1182);
    for (i, p) in look.px.iter_mut().enumerate() {
        let piece = &pieces[i];
        let e = piece.edge * c.studs;
        // Paint goes first where boards rub, and in long flakes.
        let bare = peel.v[i] * 0.6 + where_.v[i] * 0.34 + smooth(0.14, 0.0, e) * 0.14 + rnd(piece.id, 7) * 0.08;
        let k = smooth(0.665, 0.645, bare) * smooth(0.012, 0.035, e);
        let coat = Px {
            color: mul(rgb(0xa3c4c0), 0.96 + srnd(piece.id, 8) * 0.05 + (fine.v[i] - 0.5) * 0.09 + (where_.v[i] - 0.5) * 0.08),
            rough: 0.46 + (fine.v[i] - 0.5) * 0.14,
            height: (p.height * 0.35 + 0.6).min(1.0),
            ..Px::default()
        };
        p.color = mul(p.color, 0.92);
        *p = p.under(coat, k);
    }
    look
}

fn weathered_planks(c: &Canvas) -> Look {
    let (pieces, mut look) = base::planks(c, 1190, 1, 6, rgb(0xb5aea4), rgb(0x6d655b), 0.12, 0.05);
    let split = c.streaks(5, 70, 3, 1200);
    let green = c.clouds(5, 5, 1201);
    for (i, p) in look.px.iter_mut().enumerate() {
        let open = smooth(0.74, 0.86, split.v[i] + srnd(pieces[i].id, 7) * 0.05);
        p.color = mul(p.color, 1.0 - open * 0.55);
        p.height = sat(p.height - open * 0.42 + (split.v[i] - 0.5) * 0.2);
        p.rough = 0.9;
        p.color = mix3(p.color, mul(rgb(0x7d8462), 0.6 + p.height * 0.5), smooth(0.62, 0.9, green.v[i]) * 0.5);
    }
    look
}

fn wooden_shingles(c: &Canvas) -> Look {
    let grain = Grain::new(c, 1210);
    let blot = c.clouds(5, 5, 1211);
    let ragged = c.streaks(60, 4, 2, 1212);
    let (cols, rows) = (9, 6);
    c.paint(0.36, 0.9, |i, u, v| {
        let ry = fract(v) * rows as f32;
        let row = ry.floor();
        let mut p = boards(u, (row + 0.5) / rows as f32, cols, rows, 0.75, 1213);
        // Lower ends at slightly different heights; under them the next row.
        p.y = ry - row + srnd(p.id, 1) * 0.05 + (ragged.v[i] - 0.5) * 0.03;
        let y = p.y;
        let cut = grain.cut(y / rows as f32, p.x / cols as f32, p.id, 40.0, 1.0 / cols as f32, 1.0);
        let mut px = wood::board(&cut, p.id, rgb(0xb0906c), rgb(0x6a4d36), 0.2);
        let side = p.x.min(1.0 - p.x) / cols as f32 * c.studs;
        let gap = smooth(0.05, 0.015, side);
        let lip = smooth(1.0, 0.965, y);
        let shadow = smooth(-0.02, 0.16, y);
        px.color = mul(px.color, mix(0.36, 1.0, shadow) * (1.0 - gap * 0.7) * (0.86 + blot.v[i] * 0.28));
        px.rough = 0.88;
        px.height = sat((0.14 + sat(y) * 0.5) * lip + (px.height - 0.75) * 0.3 + rnd(p.id, 4) * 0.1 - gap * 0.3);
        px
    })
}

fn bark(c: &Canvas) -> Look {
    let n = c.n;
    let bx = c.clouds(5, 5, 1220);
    let by = c.clouds(5, 5, 1221);
    // Long plates up the trunk with deep furrows between.
    let plates = Cells::wide(9, 3, 0.95, 1222);
    let small = Cells::wide(22, 8, 0.95, 1223);
    let ridge = c.streaks(42, 7, 4, 1224);
    let fine = c.rough(30, 5, 1225);
    let green = c.clouds(4, 5, 1226);
    let deep = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        let (x, y) = (u + (bx.v[i] - 0.5) * 0.075, v + (by.v[i] - 0.5) * 0.12);
        let (q, e) = plates.border(x, y);
        let (r, f) = small.border(x, y);
        sat(smooth(0.0, 0.26, e) * (0.62 + rnd(q.id, 1) * 0.22) + smooth(0.0, 0.2, f) * (0.1 + rnd(r.id, 1) * 0.14))
    });
    c.paint(0.72, 0.8, |i, _, _| {
        let h = sat(deep.v[i] * 0.86 + (ridge.v[i] - 0.5) * 0.26 + (fine.v[i] - 0.5) * 0.16);
        let color = ramp(&[(0.05, rgb(0x46382f)), (0.35, rgb(0x66503f)), (0.65, rgb(0x846b56)), (0.95, rgb(0xa18b75))], h + (fine.v[i] - 0.5) * 0.24);
        let lichen = smooth(0.66, 0.88, green.v[i]) * smooth(0.45, 0.75, h) * 0.35;
        Px { color: mix3(color, rgb(0x8f9a72), lichen), rough: 0.94, height: h, ..Px::default() }
    })
}

fn bamboo(c: &Canvas) -> Look {
    let fibre = c.streaks(150, 4, 3, 1230);
    let blot = c.clouds(5, 5, 1231);
    let canes = 9;
    c.paint(0.42, 0.7, |i, u, v| {
        let x = u * canes as f32;
        let k = x.floor() as i32;
        let id = hash(k.rem_euclid(canes), 0, 1232);
        let s = (x - k as f32) * 2.0 - 1.0;
        let round = (1.0 - s * s * 0.98).max(0.0).sqrt();
        // Knuckles, two or three to a cane.
        let joints = 2.0 + (rnd(id, 1) * 2.0).floor();
        let y = fract(v + rnd(id, 2)) * joints;
        let near = (fract(y + 0.5) - 0.5).abs() / joints;
        let knuckle = smooth(0.014, 0.004, near);
        let ring = smooth(0.005, 0.0015, near);
        let part = hash(y.floor() as i32, k.rem_euclid(canes), 1233);
        let old = smooth(0.5, 0.0, fract(y)) * 0.1 + smooth(0.06, 0.0, near) * 0.12;
        let tone = 0.9 + srnd(id, 3) * 0.08 + srnd(part, 1) * 0.05 + (fibre.v[i] - 0.5) * 0.14 + (blot.v[i] - 0.5) * 0.14 - old;
        let hue = mix3(rgb(0xd2b86a), rgb(0xb0ad5e), rnd(id, 4) * 0.7);
        Px {
            color: mul(hue, tone * mix(0.42, 1.0, smooth(0.0, 0.5, round)) * (1.0 - ring * 0.4)),
            rough: 0.4 + (fibre.v[i] - 0.5) * 0.14 + knuckle * 0.2,
            height: sat(round * 0.82 + knuckle * 0.09 - ring * 0.05 + (fibre.v[i] - 0.5) * 0.02),
            ..Px::default()
        }
    })
}

fn woven_basket(c: &Canvas) -> Look {
    let fibre_u = c.streaks(8, 130, 3, 1240);
    let fibre_v = c.streaks(130, 8, 3, 1241);
    let blot = c.clouds(5, 4, 1242);
    c.paint(0.13, 0.9, |i, u, v| {
        // Three splints side by side pass over and under three others.
        let w = weave(u, v, 12, 1, 1243);
        let bend = {
            let a = fract(w.along) * 2.0 - 1.0;
            (1.0 - a * a * a * a).max(0.0)
        };
        let s = fract(w.side * 2.0) * 2.0 - 1.0;
        let strip = hash(w.id as i32, (w.side * 2.0) as i32, 7);
        let flat = smooth(1.0, 0.72, s.abs());
        let fibre = if w.across { fibre_u.v[i] } else { fibre_v.v[i] };
        let h = sat((0.12 + bend * 0.72) * mix(0.5, 1.0, flat) + (fibre - 0.5) * 0.07);
        let tone = 0.84 + srnd(strip, 1) * 0.14 + (fibre - 0.5) * 0.3 + (blot.v[i] - 0.5) * 0.12;
        Px {
            color: mul(mix3(rgb(0xc99c62), rgb(0xa77a45), rnd(strip, 2)), tone * mix(0.34, 1.0, smooth(0.0, 0.7, h))),
            rough: 0.66 + (fibre - 0.5) * 0.16,
            height: h,
            ..Px::default()
        }
    })
}

// ------------------------------------------------------------------- metal

fn rusty_metal(c: &Canvas) -> Look {
    let rust = Rust::new(c, 1250, 0.86);
    let flake = c.rough(9, 6, 1256);
    let drip = c.streaks(26, 3, 4, 1257);
    c.paint(0.1, 1.0, |i, _, _| {
        let steel = Px { color: gray(0.5 + (flake.v[i] - 0.5) * 0.2), rough: 0.5, metal: 0.85, height: 0.62, ..Px::default() };
        let mut r = rust.px(i);
        r.tint = 1.0;
        let scab = smooth(0.6, 0.66, flake.v[i]);
        r.color = mul(r.color, 1.0 - scab * 0.3 + (drip.v[i] - 0.5) * 0.3);
        r.height = r.height * 0.7 + scab * 0.22;
        steel.under(r, rust.amount.v[i])
    })
}

fn brushed_steel(c: &Canvas) -> Look {
    let long = c.streaks(2, 330, 2, 1260);
    let short = c.streaks(12, 200, 2, 1261);
    let blot = c.clouds(3, 4, 1262);
    c.paint(0.007, 0.0, |i, _, _| {
        let b = long.v[i] * 0.6 + short.v[i] * 0.4;
        Px {
            color: gray(0.84 + (b - 0.5) * 0.13),
            rough: 0.27 + (b - 0.5) * 0.2 + (blot.v[i] - 0.5) * 0.08,
            metal: 1.0,
            height: 0.5 + (b - 0.5) * 0.9,
            ..Px::default()
        }
    })
}

fn gold(c: &Canvas) -> Look {
    // Beaten: shallow round dents.
    let dents = Cells::new(20, 1.0, 1270);
    let blot = c.clouds(4, 5, 1271);
    let scratch = c.scratches(c.n as u32 / 2, 0.0, 0.5, 0.06, 1272);
    let soft = c.clouds(9, 2, 1273);
    let h = c.field(|u, v| {
        let q = dents.at(u, v);
        sat(q.near * q.near * 1.1 + 0.1)
    });
    let h = h.blur(0.007);
    c.paint(0.055, 0.2, |i, _, _| Px {
        color: mul(rgb(0xe6c070), 0.95 + h.v[i] * 0.08 + (blot.v[i] - 0.5) * 0.06),
        rough: 0.2 + (blot.v[i] - 0.5) * 0.14 + scratch.v[i] * 0.12,
        metal: 1.0,
        height: h.v[i] + (soft.v[i] - 0.5) * 0.12 - scratch.v[i] * 0.01,
        ..Px::default()
    })
}

fn old_copper(c: &Canvas) -> Look {
    let big = c.clouds(4, 6, 1280);
    let run = c.streaks(22, 3, 5, 1281);
    let fine = c.rough(26, 5, 1282);
    let grit = c.grain(1283);
    c.paint(0.05, 0.8, |i, _, _| {
        let a = big.v[i] * 0.55 + run.v[i] * 0.3 + fine.v[i] * 0.15;
        let k = smooth(0.38, 0.54, a);
        let metal = Px {
            color: ramp(&[(0.25, rgb(0x74503f)), (0.45, rgb(0x9f6c50)), (0.75, rgb(0xc08e6e))], big.v[i] * 0.4 + fine.v[i] * 0.6 - smooth(0.3, 0.46, a) * 0.25),
            rough: 0.34 + (fine.v[i] - 0.5) * 0.24,
            metal: 0.9,
            height: 0.45 + (fine.v[i] - 0.5) * 0.1,
            ..Px::default()
        };
        let green = Px {
            color: ramp(&[(0.2, rgb(0x4d8a78)), (0.5, rgb(0x74b5a0)), (0.85, rgb(0xb2dcca))], fine.v[i] * 0.75 + grit.v[i] * 0.25),
            rough: 0.86,
            metal: 0.1,
            height: 0.5 + fine.v[i] * 0.34 + (grit.v[i] - 0.5) * 0.08,
            ..Px::default()
        };
        metal.under(green, k)
    })
}

fn corrugated_iron(c: &Canvas) -> Look {
    let rust = Rust::new(c, 1290, 0.2);
    let run = c.streaks(24, 2, 5, 1296);
    let flower = Cells::new(30, 1.0, 1297);
    let blot = c.clouds(4, 4, 1298);
    c.paint(0.42, 0.5, |i, u, v| {
        let wave = 0.5 + 0.5 * cos_turn(u * 10.0);
        // The crystals of galvanized sheet.
        let q = flower.at(u, v);
        let steel = Px {
            color: warm(gray(0.72 + srnd(q.id, 1) * 0.06 + (blot.v[i] - 0.5) * 0.1), -0.01),
            rough: 0.4 + srnd(q.id, 2) * 0.1,
            metal: 0.85,
            height: 0.0,
            ..Px::default()
        };
        // Sheets lap, and are screwed on along the lap.
        let lap = fract(v * 2.0);
        let edge = smooth(0.012, 0.0, lap);
        let (sx, sy) = (fract(u * 5.0) - 0.5, (lap - 0.07) * 2.0);
        let d = ((sx * sx) / 25.0 + (sy * sy) / 16.0).sqrt() * c.studs;
        let screw = smooth(0.11, 0.09, d);
        let stain = smooth(0.0, 0.05, lap) * smooth(0.45, 0.05, lap) * smooth(0.45, 0.85, run.v[i]);
        let k = sat(rust.amount.v[i] * 0.85 + stain * 0.75 + edge * 0.4);
        let mut p = steel.under(rust.px(i), k);
        p.tint = 1.0 - k * 0.5;
        p.color = mul(p.color, 1.0 - edge * 0.4 - smooth(0.15, 0.1, d) * (1.0 - screw) * 0.4);
        p.height = 0.08 + wave * 0.72 + (1.0 - lap) * 0.05 + screw * 0.12 + rust.amount.v[i] * 0.01;
        p
    })
}

fn carbon_fiber(c: &Canvas) -> Look {
    let strand = c.streaks(4, 200, 2, 1300);
    let strand2 = c.streaks(200, 4, 2, 1301);
    c.paint(0.012, 0.3, |i, u, v| {
        let w = weave(u, v, 16, 2, 1302);
        let fine = if w.across { strand.v[i] } else { strand2.v[i] };
        let sheen = if w.across { 0.40 } else { 0.24 };
        let edge = smooth(0.0, 0.35, w.round);
        Px {
            color: warm(gray((sheen + (fine - 0.5) * 0.12) * mix(0.45, 1.0, edge) * mix(0.7, 1.0, w.over)), -0.02),
            rough: if w.across { 0.16 } else { 0.24 } + (1.0 - edge) * 0.2,
            metal: 0.35,
            height: 0.3 + w.round * 0.3 + w.over * 0.25 + (fine - 0.5) * 0.1,
            ..Px::default()
        }
    })
}

fn hazard_stripes(c: &Canvas) -> Look {
    let rust = Rust::new(c, 1310, 0.3);
    let chip = c.rough(12, 6, 1316);
    let scratch = c.scratches(c.n as u32, 0.05, 0.4, 0.08, 1317);
    let blot = c.clouds(4, 5, 1318);
    c.paint(0.04, 1.0, |i, u, v| {
        let s = tri((u + v) * 2.0);
        let yellow = smooth(0.49, 0.51, s);
        let mut paint = Px {
            color: mul(mix3(rgb(0x2a2a2b), rgb(0xe9b41f), yellow), 0.95 + (blot.v[i] - 0.5) * 0.2),
            rough: 0.42 + (blot.v[i] - 0.5) * 0.2,
            height: 0.72,
            ..Px::default()
        };
        paint.color = mix3(paint.color, gray(0.6), scratch.v[i] * 0.35);
        let steel = Px { color: gray(0.52), rough: 0.45, metal: 0.8, height: 0.42, ..Px::default() };
        let under = steel.under(rust.px(i), rust.amount.v[i]);
        let gone = smooth(0.76, 0.78, chip.v[i] * 0.8 + blot.v[i] * 0.25);
        paint.under(under, gone)
    })
}

fn sci_fi_panels(c: &Canvas) -> Look {
    let blot = c.clouds(5, 5, 1320);
    let fine = c.streaks(6, 150, 2, 1321);
    let scratch = c.scratches(c.n as u32 / 2, 0.0, 0.5, 0.06, 1322);
    // (column, row, width, height, what is on it) in sixths of the tile.
    const PANELS: [(i32, i32, i32, i32, u8); 10] = [
        (0, 0, 3, 2, 1), (3, 0, 1, 4, 2), (4, 0, 2, 2, 0), (0, 2, 1, 2, 3), (1, 2, 2, 2, 0),
        (4, 2, 2, 1, 3), (4, 3, 2, 3, 1), (0, 4, 2, 2, 0), (2, 4, 2, 1, 2), (2, 5, 2, 1, 3),
    ];
    c.paint(0.12, 1.1, |i, u, v| {
        let (gx, gy) = (u * 6.0, v * 6.0);
        let (k, &(px, py, pw, ph, kind)) = PANELS
            .iter()
            .enumerate()
            .find(|(_, p)| gx >= p.0 as f32 && gy >= p.1 as f32 && gx < (p.0 + p.2) as f32 && gy < (p.1 + p.3) as f32)
            .unwrap_or((0, &PANELS[0]));
        let id = hash(k as i32, 0, 1323);
        let unit = c.studs / 6.0;
        let (x, y) = ((gx - px as f32) * unit, (gy - py as f32) * unit);
        let (w, h) = (pw as f32 * unit, ph as f32 * unit);
        // Corners cut off at an angle.
        let e = x.min(w - x).min(y.min(h - y));
        let corner = ((x.min(w - x) + y.min(h - y)) - 0.34) * 0.707;
        let e = e.min(corner);
        let gap = smooth(0.05, 0.03, e);
        let bevel = smooth(0.04, 0.13, e);
        let mut color = gray(0.62 + srnd(id, 1) * 0.1);
        let mut height = 0.3 + bevel * 0.4 + rnd(id, 2) * 0.12;
        let mut rough = 0.42 + srnd(id, 3) * 0.08;
        let mut glow = 0.0;
        let mut metal = 0.7;
        match kind {
            // A pressed-in field.
            1 => {
                let f = smooth(0.42, 0.5, e);
                height -= f * 0.18;
                color = mul(color, 1.0 - f * 0.22);
            }
            // A light strip down the middle.
            2 => {
                let (a, b) = if h > w { (x - w * 0.5, y.min(h - y)) } else { (y - h * 0.5, x.min(w - x)) };
                let bed = smooth(0.2, 0.16, a.abs()) * smooth(0.4, 0.46, b);
                let lamp = smooth(0.1, 0.07, a.abs()) * smooth(0.5, 0.56, b);
                height -= bed * 0.22;
                color = mix3(mul(color, 1.0 - bed * 0.6), rgb(0xbff2ff), lamp);
                glow = lamp;
                metal *= 1.0 - bed;
                rough = mix(rough, 0.3, lamp);
            }
            // Vent slots.
            3 => {
                let inside = smooth(0.3, 0.34, e);
                let s = tri(y * 2.6);
                let slot = inside * smooth(0.45, 0.6, s);
                height -= slot * 0.45;
                color = mul(color, 1.0 - slot * 0.72);
            }
            _ => {}
        }
        // Bolts in the corners.
        let (bx, by) = (x.min(w - x) - 0.3, y.min(h - y) - 0.3);
        let d = (bx * bx + by * by).sqrt();
        if kind != 2 {
            let bolt = smooth(0.075, 0.055, d);
            height += bolt * 0.12 - smooth(0.1, 0.08, d) * (1.0 - bolt) * 0.12;
            color = mul(color, 1.0 + bolt * 0.12 - smooth(0.11, 0.08, d) * (1.0 - bolt) * 0.4);
        }
        let worn = smooth(0.17, 0.06, e) * (1.0 - gap) * smooth(0.45, 0.75, blot.v[i]);
        color = mul(color, 0.94 + (blot.v[i] - 0.5) * 0.14 + (fine.v[i] - 0.5) * 0.05 + worn * 0.3 + scratch.v[i] * 0.06);
        Px {
            color: mix3(warm(color, -0.03), gray(0.1), gap),
            tint: 1.0 - glow,
            rough: mix(rough + (blot.v[i] - 0.5) * 0.18 - worn * 0.1, 0.9, gap),
            metal: mix(metal, 0.0, gap),
            height: mix(height, 0.05, gap),
            glow,
        }
    })
}

fn circuit_board(c: &Canvas) -> Look {
    let n = c.n;
    let grid = 48i32;
    // Tracks walked over a grid, turning at 45 degrees; 1 track, 2 pad, 3
    // hole, drawn as a distance to the middle line.
    let mut line = Field { n, v: vec![9.0; n * n] };
    let mut pad = Field { n, v: vec![9.0; n * n] };
    let mut lit = vec![false; n * n];
    let mut used = vec![false; (grid * grid) as usize];
    let cell = n as f32 / grid as f32;
    const TURN: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    // Chips take their place first.
    const CHIPS: [(i32, i32, i32, i32); 4] = [(6, 7, 11, 11), (29, 4, 13, 7), (31, 27, 8, 13), (8, 32, 13, 6)];
    let slot = |x: i32, y: i32| (y.rem_euclid(grid) * grid + x.rem_euclid(grid)) as usize;
    for &(x, y, w, h) in &CHIPS {
        for j in -1..=h {
            for i in -1..=w {
                used[slot(x + i, y + j)] = true;
            }
        }
    }
    let mut spot = |f: &mut Field, cx: f32, cy: f32, lit_now: bool| {
        let r = (cell * 0.75) as i32 + 1;
        for y in -r..=r {
            for x in -r..=r {
                let (qx, qy) = ((cx + x as f32).floor() + 0.5, (cy + y as f32).floor() + 0.5);
                let d = ((qx - cx) * (qx - cx) + (qy - cy) * (qy - cy)).sqrt() / cell;
                let i = (qy as i32).rem_euclid(n as i32) as usize * n + (qx as i32).rem_euclid(n as i32) as usize;
                if d < f.v[i] {
                    f.v[i] = d;
                    if d < 0.3 {
                        lit[i] = lit_now;
                    }
                }
            }
        }
    };
    for t in 0..420i32 {
        let h = hash(t, 0, 1330);
        let (mut x, mut y) = ((rnd(h, 1) * grid as f32) as i32, (rnd(h, 2) * grid as f32) as i32);
        let mut dir = (rnd(h, 3) * 4.0) as i32 * 2;
        if used[slot(x, y)] {
            continue;
        }
        let glows = rnd(h, 4) < 0.12;
        let start = (x, y);
        let mut steps = 0;
        let centre = |v: i32| (v as f32 + 0.5) * cell;
        for s in 0..26 {
            let r = rnd(h, 10 + s);
            let mut next = None;
            for d in [dir, if r < 0.5 { dir + 1 } else { dir - 1 }, if r < 0.5 { dir - 1 } else { dir + 1 }] {
                let (dx, dy) = TURN[d.rem_euclid(8) as usize];
                if !used[slot(x + dx, y + dy)] && (r < 0.86 || d != dir) {
                    next = Some((d, dx, dy));
                    break;
                }
            }
            let Some((d, dx, dy)) = next else { break };
            used[slot(x, y)] = true;
            let small = 2 + cell as i32;
            for k in 0..=small {
                let f = k as f32 / small as f32;
                spot(&mut line, centre(x) + dx as f32 * f * cell, centre(y) + dy as f32 * f * cell, glows);
            }
            (x, y, dir) = (x + dx, y + dy, d);
            used[slot(x, y)] = true;
            steps += 1;
        }
        if steps > 0 {
            spot(&mut pad, centre(start.0), centre(start.1), false);
            spot(&mut pad, centre(x), centre(y), false);
        }
    }
    let blot = c.clouds(5, 4, 1340);
    let mesh = c.grain(1341);
    c.paint(0.06, 0.9, |i, u, v| {
        let track = smooth(0.24, 0.18, line.v[i]);
        let ring = smooth(0.38, 0.33, pad.v[i]);
        let hole = smooth(0.17, 0.13, pad.v[i]);
        let mask = Px {
            color: mul(mix3(rgb(0x1f5a3c), rgb(0x3d8a5c), track), 0.94 + (blot.v[i] - 0.5) * 0.14 + (mesh.v[i] - 0.5) * 0.04),
            rough: 0.34 + (blot.v[i] - 0.5) * 0.1,
            height: 0.28 + track * 0.12,
            ..Px::default()
        };
        let tin = Px { color: rgb(0xd9c98a), rough: 0.3, metal: 0.95, height: 0.44, tint: 0.3, ..Px::default() };
        let mut p = mask.under(tin, ring).under(Px { color: gray(0.08), rough: 0.9, height: 0.1, ..Px::default() }, hole);
        if lit[i] && track > 0.0 {
            let g = track * (1.0 - ring);
            p.glow = g;
            p.color = mix3(p.color, rgb(0x8dffc8), g * 0.8);
            p.tint = 1.0 - g;
        }
        let (gx, gy) = (u * grid as f32, v * grid as f32);
        for (k, &(x, y, w, h)) in CHIPS.iter().enumerate() {
            let (dx, dy) = (gx - x as f32, gy - y as f32);
            let (w, h) = (w as f32, h as f32);
            if dx < -0.6 || dy < -0.6 || dx > w + 0.6 || dy > h + 0.6 {
                continue;
            }
            // Legs along the long sides, then the body.
            let (along, out) = if w >= h { (dx, (0.75 - dy).max(dy - h + 0.75)) } else { (dy, (0.75 - dx).max(dx - w + 0.75)) };
            let leg = smooth(0.42, 0.55, tri(along)) * smooth(-0.1, 0.0, out) * smooth(1.3, 1.2, out);
            p = p.under(Px { height: 0.5, ..tin }, leg);
            let e = (dx - 0.75).min(w - 0.75 - dx).min((dy - 0.75).min(h - 0.75 - dy));
            let body = smooth(0.0, 0.08, e);
            let (mx, my) = (dx - 1.7, dy - 1.7);
            let mark = smooth(0.42, 0.34, (mx * mx + my * my).sqrt());
            let text = (k != 1 && (dy - h * 0.5).abs() < 0.32 && dx > w * 0.3 && dx < w * 0.8 && rnd(hash((dx * 3.0) as i32, (dy * 3.0).floor() as i32, 1342 + k as u32), 1) < 0.6) as u32 as f32;
            let chip = Px {
                color: gray(0.16 + (mesh.v[i] - 0.5) * 0.03 + text * 0.3),
                tint: 0.2,
                rough: 0.62,
                height: 0.5 + smooth(0.0, 0.3, e) * 0.42 - mark * 0.08,
                ..Px::default()
            };
            p = p.under(chip, body);
        }
        p
    })
}

// ------------------------------------------------------------------- tiles

fn hexagon_tiles(c: &Canvas) -> Look {
    let grit = c.grain(1350);
    let dirt = c.clouds(9, 4, 1351);
    let blot = c.clouds(6, 4, 1352);
    let (cols, rows) = (7, 8);
    c.paint(0.045, 0.8, |i, u, v| {
        let p = hexagons(u, v, cols, rows, 1353);
        let e = p.edge * c.studs - 0.025;
        let top = smooth(0.0, 0.025, e);
        let dark = (rnd(p.id, 1) < 0.16) as u32 as f32;
        let t = mix(0.92, 0.34, dark) + srnd(p.id, 2) * 0.035 + (blot.v[i] - 0.5) * 0.04;
        let tile = Px {
            color: warm(gray(t), mix(0.01, -0.03, dark)),
            rough: 0.2 + rnd(p.id, 3) * 0.1 + (blot.v[i] - 0.5) * 0.14,
            height: 0.56 + smooth(0.0, 0.08, e) * 0.3 + ((p.x - 0.5) * srnd(p.id, 4) + (p.y - 0.5) * srnd(p.id, 5)) * 0.08,
            ..Px::default()
        };
        let grout = Px { color: mul(rgb(0xa8a59e), 0.9 + (grit.v[i] - 0.5) * 0.12 - smooth(0.5, 0.8, dirt.v[i]) * 0.22), tint: 0.4, rough: 0.94, height: 0.3 + (grit.v[i] - 0.5) * 0.06, ..Px::default() };
        grout.under(tile, top)
    })
}

fn bathroom_tiles(c: &Canvas) -> Look {
    let run = c.clouds(9, 4, 1360);
    let g = Glaze { cols: 8, rows: 8, seed: 1361, joint: 0.06, radius: 0.006, depth: 0.045, grout: rgb(0xe4e4e0) };
    base::glazed(c, &g, |p, i| {
        // The glaze is thinner and paler at the rim.
        let rim = smooth(0.05, 0.0, p.x.min(1.0 - p.x).min(p.y.min(1.0 - p.y)) - 0.02);
        let color = ramp(&[(0.0, rgb(0x86bcc6)), (0.5, rgb(0xa6d2d7)), (0.85, rgb(0xc3e2e2)), (1.0, rgb(0xf0f5f2))], rnd(p.id, 1));
        Px { color: mul(mix3(color, [1.0; 3], rim * 0.3), 0.97 + (run.v[i] - 0.5) * 0.12), rough: 0.07 + (run.v[i] - 0.5) * 0.05, ..Px::default() }
    })
}

fn crackled_ceramic(c: &Canvas) -> Look {
    let bx = c.clouds(9, 3, 1370);
    let by = c.clouds(9, 3, 1371);
    let big = Cells::new(9, 0.95, 1372);
    let small = Cells::new(21, 0.95, 1373);
    let pool = c.clouds(4, 4, 1374);
    let wave = c.clouds(7, 2, 1375);
    c.paint(0.05, 0.1, |i, u, v| {
        let (x, y) = (u + (bx.v[i] - 0.5) * 0.03, v + (by.v[i] - 0.5) * 0.03);
        let (a, e) = big.border(x, y);
        let (_, f) = small.border(x, y);
        let line = sat(smooth(0.022, 0.004, e) + smooth(0.03, 0.0, f) * 0.4 * rnd(a.id, 1));
        let glaze = mix3(rgb(0x8fb8a4), rgb(0xd2e2cf), pool.v[i]);
        Px { color: mix3(glaze, rgb(0x5d5a48), line * 0.7), rough: 0.07 + line * 0.25, height: 0.5 + (wave.v[i] - 0.5) * 0.7 - line * 0.05, ..Px::default() }
    })
}

fn checkered_marble(c: &Canvas) -> Look {
    let (main, thin) = base::veins(c, 1380);
    let cloud = c.clouds(3, 5, 1390);
    let n = 4;
    c.paint(0.014, 0.4, |_, u, v| {
        let p = bricks(u, v, n, n, 0.0, 1391);
        let dark = ((u * n as f32).floor() + (v * n as f32).floor()) as i32 % 2 == 1;
        // Every slab is cut from another place of the block, turned about.
        let (mut x, mut y) = (p.x / n as f32, p.y / n as f32);
        if rnd(p.id, 1) < 0.5 {
            (x, y) = (y, -x);
        }
        let (x, y) = (x + rnd(p.id, 2), y + rnd(p.id, 3));
        let k = sat(main.at(x, y) + thin.at(x, y) * 0.45);
        let fog = cloud.at(x, y);
        let color = if dark {
            mix3(mix3(rgb(0x232326), rgb(0x3a3a3f), fog), rgb(0xd8d4cc), k * 0.62)
        } else {
            mix3(mix3(rgb(0xdedcd8), rgb(0xf6f4f0), fog), rgb(0x8c8a88), k * 0.7)
        };
        let e = p.edge * c.studs;
        let top = smooth(0.008, 0.03, e);
        Px { color: mul(color, mix(0.55, 1.0, top)), rough: mix(0.6, 0.09 + (fog - 0.5) * 0.05, top), height: mix(0.2, 0.8, top), ..Px::default() }
    })
}

fn terrazzo(c: &Canvas) -> Look {
    let warp = c.clouds(30, 3, 1400);
    let layers = [(Cells::new(58, 1.0, 1401), 0.4), (Cells::new(27, 1.0, 1402), 0.4), (Cells::new(13, 1.0, 1403), 0.34)];
    let blot = c.clouds(5, 4, 1404);
    let grit = c.grain(1405);
    c.paint(0.004, 0.0, |i, u, v| {
        let mut p = Px { color: mul(rgb(0xece7df), 0.98 + (blot.v[i] - 0.5) * 0.05 + (grit.v[i] - 0.5) * 0.04), rough: 0.26, ..Px::default() };
        for (cells, share) in &layers {
            let k = (warp.v[i] - 0.5) * 0.35 / cells.x as f32;
            let (q, e) = cells.border(u + k, v - k);
            if rnd(q.id, 1) < *share {
                let color = ramp(
                    &[(0.0, rgb(0x4b4a4c)), (0.2, rgb(0x9b9894)), (0.4, rgb(0xc7a98a)), (0.6, rgb(0xb5715a)), (0.8, rgb(0x7e9488)), (1.0, rgb(0xf6f2ea))],
                    (rnd(q.id, 2) * 6.0).floor() / 5.0,
                );
                let chip = Px { color: mul(color, 0.96 + srnd(q.id, 3) * 0.1 + (blot.v[i] - 0.5) * 0.1), rough: 0.16, ..Px::default() };
                p = p.under(chip, smooth(0.1, 0.16, e));
            }
        }
        p
    })
}

// ------------------------------------------------------------------- cloth

fn stucco(c: &Canvas) -> Look {
    let lump = c.rough(22, 5, 1410);
    let fine = c.rough(60, 3, 1411);
    let blot = c.clouds(4, 5, 1412);
    let run = c.streaks(12, 2, 4, 1413);
    c.paint(0.17, 0.6, |i, _, _| {
        // Thrown on, then pressed flat on top.
        let raised = smooth(0.36, 0.7, lump.v[i]);
        let h = 0.14 + raised * 0.5 + (fine.v[i] - 0.5) * 0.2 * (1.0 - raised * 0.6);
        let t = 0.88 + (raised - 0.5) * 0.03 + (blot.v[i] - 0.5) * 0.08 + (fine.v[i] - 0.5) * 0.06 - smooth(0.6, 0.95, run.v[i]) * 0.05;
        Px { color: mul(rgb(0xf6ead4), t), rough: 0.92 - raised * 0.08, height: h, ..Px::default() }
    })
}

fn quilted_leather(c: &Canvas) -> Look {
    let skin = base::hide(c, 1420, 60);
    let blot = c.clouds(4, 5, 1425);
    let k = 2.0;
    c.paint(0.2, 0.55, |i, u, v| {
        let (a, b) = ((u + v) * k, (u - v) * k);
        // Distance to the two seams, in diamonds.
        let (da, db) = (fract(a + 0.5) - 0.5, fract(b + 0.5) - 0.5);
        let seam = da.abs().min(db.abs());
        let puff = (4.0 * da.abs() * (1.0 - da.abs()) * 4.0 * db.abs() * (1.0 - db.abs())).max(0.0);
        let puff = 1.0 - (1.0 - puff.min(1.0)) * (1.0 - puff.min(1.0));
        // Stitches along the seams.
        let run = if da.abs() < db.abs() { b } else { a };
        let stitch = smooth(0.3, 0.45, tri(run * 14.0)) * smooth(0.012, 0.007, seam);
        let button = {
            let d = (da * da + db * db).sqrt();
            smooth(0.075, 0.06, d)
        };
        let h = 0.1 + puff * 0.76 + skin.v[i] * 0.06 + stitch * 0.05;
        let h = mix(h, 0.3, button);
        let tone = 0.62 + puff * 0.3 + (skin.v[i] - 0.6) * 0.18 + (blot.v[i] - 0.5) * 0.18;
        let leather = mul(rgb(0x9a5e40), tone * mix(0.6, 1.0, smooth(0.0, 0.05, seam)));
        Px {
            color: mix3(mix3(leather, rgb(0xd8b98f), stitch * 0.85), mul(rgb(0x7d4a32), 1.0), button),
            rough: 0.42 - skin.v[i] * 0.1 + stitch * 0.3 + (blot.v[i] - 0.5) * 0.12,
            height: h,
            ..Px::default()
        }
    })
}

fn denim(c: &Canvas) -> Look {
    let fade = c.streaks(26, 5, 4, 1430);
    base::cloth(c, 84, 3, 1431, |w, i| {
        // Blue threads over white ones.
        if w.across { rgb(0xb9c3cf) } else { mul(mix3(rgb(0x3d5c8c), rgb(0x7f98bb), smooth(0.35, 0.9, fade.v[i]) * 0.8), 1.0 + srnd(w.id, 5) * 0.1) }
    }, 0.018)
}

fn knitted_wool(c: &Canvas) -> Look {
    let fuzz = c.streaks(50, 90, 3, 1440);
    let blot = c.clouds(5, 3, 1441);
    let grit = c.grain(1442);
    let (cols, rows) = (12, 16);
    c.paint(0.12, 0.9, |i, u, v| {
        // Columns of V stitches, each leg a fat twisted strand.
        let x = u * cols as f32;
        let k = x.floor();
        let s = (x - k) * 2.0 - 1.0;
        let side = s.abs();
        let y = v * rows as f32 + side * 0.85;
        let row = y.floor();
        let t = (y - row) * 2.0 - 1.0;
        let id = hash((k as i32).rem_euclid(cols), (row as i32).rem_euclid(rows), 1443);
        let across = (side - 0.5) * 2.0;
        let body = (1.0 - across * across * 0.95).max(0.0).sqrt();
        let round = (1.0 - t * t * 0.85).max(0.0).sqrt();
        let twist = tri((v * rows as f32 - side * 1.2) * 1.5);
        let h = sat(body * 0.5 + round * 0.36 - 0.06 + (twist - 0.5) * 0.1 + (fuzz.v[i] - 0.5) * 0.12);
        let tone = 0.5 + h * 0.52 + srnd(id, 1) * 0.04 + (blot.v[i] - 0.5) * 0.08 + (grit.v[i] - 0.5) * 0.07 + (fuzz.v[i] - 0.5) * 0.12;
        Px { color: mul(rgb(0xe2d5c2), tone), rough: 0.97, height: h, ..Px::default() }
    })
}
