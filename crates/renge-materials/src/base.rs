//! The standard materials: what each `Enum.Material` looks like. They are
//! nearly gray, so that a part's Color decides; joints, rust and dirt keep
//! their own.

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
        set: Set::Standard,
        studs,
        relief,
        average: [(average >> 16) as u8, (average >> 8) as u8, average as u8],
        loose,
        glow: [0.0; 3],
        paint,
    }
}

pub static LIST: &[Material] = &[
    m("wood", "Wood", 512, 8.0, 0.03, 0xd9d3d1, false, wood),
    m("wood-planks", "WoodPlanks", 528, 8.0, 0.06, 0xd3d1cf, false, wood_planks),
    m("marble", "Marble", 784, 10.0, 0.0, 0xdcdad8, true, marble),
    m("basalt", "Basalt", 788, 8.0, 0.15, 0xa2a2a0, true, basalt),
    m("slate", "Slate", 800, 8.0, 0.18, 0xd6d6d6, false, slate),
    Material { glow: [3.4, 1.05, 0.2], ..m("cracked-lava", "CrackedLava", 804, 10.0, 0.2, 0x6b6162, false, cracked_lava) },
    m("concrete", "Concrete", 816, 8.0, 0.02, 0xdededd, true, concrete),
    m("limestone", "Limestone", 820, 8.0, 0.15, 0xeeeae4, true, limestone),
    m("granite", "Granite", 832, 6.0, 0.0, 0xccc9c6, true, granite),
    m("pavement", "Pavement", 836, 8.0, 0.06, 0xd4d4d2, false, pavement),
    m("brick", "Brick", 848, 8.0, 0.08, 0xdcd2cc, false, brick),
    m("pebble", "Pebble", 864, 6.0, 0.15, 0xcdcdcb, false, pebble),
    m("cobblestone", "Cobblestone", 880, 10.0, 0.12, 0xd6d6d6, false, cobblestone),
    m("rock", "Rock", 896, 10.0, 0.22, 0xd0cfcd, true, rock),
    m("sandstone", "Sandstone", 912, 8.0, 0.2, 0xeee7e2, true, sandstone),
    m("corroded-metal", "CorrodedMetal", 1040, 8.0, 0.02, 0xc8aa9c, true, corroded_metal),
    m("diamond-plate", "DiamondPlate", 1056, 4.0, 0.04, 0xd2d2d2, false, diamond_plate),
    m("foil", "Foil", 1072, 6.0, 0.05, 0xeaeaea, true, foil),
    m("metal", "Metal", 1088, 8.0, 0.0, 0xe0e0e0, false, metal),
    m("grass", "Grass", 1280, 6.0, 0.06, 0xc6c8bc, true, grass),
    m("leafy-grass", "LeafyGrass", 1284, 6.0, 0.08, 0xb8b8ae, true, leafy_grass),
    m("sand", "Sand", 1296, 8.0, 0.15, 0xd6d3cc, true, sand),
    m("fabric", "Fabric", 1312, 3.0, 0.01, 0xdcdcdc, false, fabric),
    m("snow", "Snow", 1328, 8.0, 0.15, 0xf0f0f1, true, snow),
    m("mud", "Mud", 1344, 8.0, 0.1, 0xbdbbb8, true, mud),
    m("ground", "Ground", 1360, 8.0, 0.15, 0xaaa7a2, true, ground),
    m("asphalt", "Asphalt", 1376, 6.0, 0.02, 0xdcdcdd, true, asphalt),
    m("salt", "Salt", 1392, 8.0, 0.05, 0xf2f2f2, false, salt),
    m("ice", "Ice", 1536, 10.0, 0.0, 0xe6ecf0, true, ice),
    m("glacier", "Glacier", 1552, 10.0, 0.2, 0xdfe3e6, true, glacier),
    m("cardboard", "Cardboard", 2304, 6.0, 0.01, 0xc4c1bc, false, cardboard),
    m("carpet", "Carpet", 2305, 4.0, 0.03, 0xcdcdcd, true, carpet),
    m("ceramic-tiles", "CeramicTiles", 2306, 8.0, 0.03, 0xe8e8e8, false, ceramic_tiles),
    m("clay-roof-tiles", "ClayRoofTiles", 2307, 8.0, 0.2, 0xbcb8b5, false, clay_roof_tiles),
    m("roof-shingles", "RoofShingles", 2308, 8.0, 0.08, 0xc2c4c3, false, roof_shingles),
    m("leather", "Leather", 2309, 4.0, 0.01, 0xdedede, true, leather),
    m("plaster", "Plaster", 2310, 8.0, 0.03, 0xe2e2e1, true, plaster),
    m("rubber", "Rubber", 2311, 2.0, 0.01, 0xd1d1d1, false, rubber),
    Material { set: Set::Terrain, ..m("grass-side", "Grass side", 1280, 8.0, 0.15, 0x786043, true, grass_side) },
];

// -------------------------------------------------------------------- wood

fn wood(c: &Canvas) -> Look {
    let grain = Grain::new(c, 100);
    let wave = c.streaks(1, 3, 2, 101);
    let ripple = c.streaks(4, 9, 3, 107);
    let fine = c.streaks(3, 40, 3, 105);
    let crack = c.streaks(4, 60, 2, 106);
    c.paint(0.05, 0.8, |i, u, v| {
        // One wide cut whose rings close up over the edge of the tile.
        let phase = v * 11.0 + (wave.v[i] - 0.5) * 9.0 + (ripple.v[i] - 0.5) * 0.7;
        let f = fract(phase);
        let ring = f * f * smooth(1.0, 0.88, f);
        let mut cut = grain.cut(u, v, 5, 1.0, 1.0, 1.0);
        cut.ring = ring * mix(0.75, 1.25, fine.v[i]);
        cut.knot = 0.0;
        cut.blotch = wave.v[i];
        let mut p = wood::board(&cut, 5, rgb(0xeee8e4), rgb(0x97857a), 0.0);
        let open = smooth(0.9, 0.98, crack.v[i]);
        p.color = mul(p.color, 1.0 - open * 0.3);
        p.height -= open * 0.3;
        p
    })
}

/// Boards side by side; `h` is how far one's joints are pressed in.
pub(crate) fn planks(c: &Canvas, seed: u32, cols: i32, rows: i32, light: Rgb, dark: Rgb, tones: f32, gap: f32) -> (Vec<Piece>, Look) {
    let grain = Grain::new(c, seed);
    let (w, h) = (1.0 / cols as f32, 1.0 / rows as f32);
    let n = c.n;
    let pieces: Vec<Piece> = (0..n * n)
        .map(|i| boards(((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32, cols, rows, 0.6, seed))
        .collect();
    let wear = c.clouds(9, 4, seed + 9);
    let look = c.paint(0.13, 1.0, |i, _, _| {
        let p = &pieces[i];
        let cut = grain.cut(p.x * w, p.y * h, p.id, 34.0, h, w);
        let mut px = wood::board(&cut, p.id, light, dark, tones);
        let e = p.edge * c.studs;
        let inside = smooth(gap * 0.6, gap * 2.0 + wear.v[i] * 0.05, e);
        // The edge catches light where it is worn.
        let worn = smooth(0.16, 0.03, e) * smooth(0.45, 0.8, wear.v[i]);
        px.color = mul(px.color, 1.0 + worn * 0.12);
        px.height = (px.height + srnd(p.id, 3) * 0.06) * mix(0.0, 1.0, inside);
        px.color = mul(px.color, mix(0.55, 1.0, smooth(0.1, 0.75, inside)));
        px.rough = mix(0.95, px.rough, inside);
        // Two nails at each end.
        let nx = (p.x.min(1.0 - p.x)) * w * c.studs - 0.2;
        let ny = (0.5 - (p.y - 0.5).abs()) * h * c.studs - 0.24;
        let nail = (nx * nx + ny * ny).sqrt();
        let head = smooth(0.055, 0.04, nail);
        px.color = mul(px.color, 1.0 - 0.55 * head - 0.2 * smooth(0.12, 0.05, nail));
        px.height -= head * 0.18;
        px
    });
    (pieces, look)
}

fn wood_planks(c: &Canvas) -> Look {
    planks(c, 200, 2, 8, rgb(0xeae3dc), rgb(0xa5978a), 0.11, 0.02).1
}

// ------------------------------------------------------------------- stone

/// Marble veins: 1 in a vein.
pub(crate) fn veins(c: &Canvas, seed: u32) -> (Field, Field) {
    let bend = c.clouds(2, 7, seed);
    let bend2 = c.clouds(3, 6, seed + 1);
    let thick = c.clouds(5, 4, seed + 2);
    let fade = c.clouds(3, 3, seed + 3);
    // Long lines slanting across the tile, `x` and `y` of them each way.
    let line = |u: f32, v: f32, x: f32, y: f32, off: f32, wave: f32| {
        let f = fract(u * x + v * y + off + wave);
        ((f - 0.5).abs() / (x * x + y * y).sqrt(), f > 0.5)
    };
    let main = c.field(|u, v| {
        let t = thick.at(u, v);
        let (d, above) = line(u, v, 1.0, 2.0, 0.1, (bend.at(u, v) - 0.5) * 1.5);
        let (d2, _) = line(u, v, 2.0, -1.0, 0.6, (bend2.at(u, v) - 0.5) * 1.6);
        let core = smooth(mix(0.001, 0.0075, t * t), 0.0, d);
        // Bleeding out on one side.
        let fog = if above { smooth(0.075, 0.0, d) * 0.5 } else { smooth(0.012, 0.0, d) * 0.5 };
        let cross = smooth(mix(0.0005, 0.0045, t), 0.0, d2) * smooth(0.35, 0.7, fade.at(u, v));
        ((core + fog) * mix(0.35, 1.0, t)).max(cross * 0.8).min(1.0)
    });
    let thin = c.field(|u, v| {
        let (d, _) = line(u, v, 3.0, 2.0, 0.3, (bend2.at(u, v) - 0.5) * 2.4 + (bend.at(u, v) - 0.5) * 0.8);
        smooth(0.0028, 0.0, d) * smooth(0.45, 0.75, thick.at(v, u))
    });
    (main, thin)
}

fn marble(c: &Canvas) -> Look {
    let (main, thin) = veins(c, 300);
    let cloud = c.clouds(3, 5, 310);
    let halo = main.blur(0.02);
    c.paint(0.01, 0.0, |i, _, _| {
        let k = sat(main.v[i] * 0.7 + thin.v[i] * 0.35 + halo.v[i] * 0.4);
        let base = mix3(rgb(0xd4d6da), rgb(0xf7f6f3), smooth(0.2, 0.75, cloud.v[i]));
        Px {
            color: mix3(base, rgb(0x77777c), k * 0.8),
            rough: 0.16 + k * 0.12 + (cloud.v[i] - 0.5) * 0.06,
            height: 0.6 - main.v[i] * 0.2,
            ..Px::default()
        }
    })
}

fn basalt(c: &Canvas) -> Look {
    let big = c.rough(5, 5, 320);
    let fine = c.rough(40, 4, 321);
    let holes = Cells::new(26, 1.0, 322);
    let small = Cells::new(61, 1.0, 323);
    let where_ = c.clouds(5, 3, 324);
    c.paint(0.22, 1.1, |i, u, v| {
        let pit = |cells: &Cells, chance: f32| {
            let q = cells.at(u, v);
            let r = if rnd(q.id, 1) < chance { mix(0.12, 0.42, rnd(q.id, 2)) } else { 0.0 };
            smooth(r, r * 0.55 - 0.02, q.near) * (r > 0.0) as u32 as f32
        };
        let p = sat(pit(&holes, 0.25 + where_.v[i] * 0.5) + pit(&small, 0.3 + where_.v[i] * 0.4) * 0.8);
        let h = big.v[i] * 0.55 + fine.v[i] * 0.25 + 0.15;
        Px {
            color: warm(gray(mix(0.42, 0.72, big.v[i] * 0.6 + fine.v[i] * 0.4) * (1.0 - p * 0.5)), 0.015),
            rough: 0.78 + p * 0.15 + (fine.v[i] - 0.5) * 0.15,
            height: h - p * 0.3,
            ..Px::default()
        }
    })
}

/// Layers split along the bed: flat steps with ragged edges.
fn slate(c: &Canvas) -> Look {
    let n = c.n;
    let bend = c.clouds(4, 5, 331);
    let mut h = Field::new(n);
    let mut id = vec![0u32; n * n];
    // Sheets of several sizes lying on each other, longer than high.
    for (k, (fx, fy)) in [(1, 3), (2, 4), (2, 7), (4, 11)].into_iter().enumerate() {
        let f = c.streaks(fx, fy, 6, 340 + k as u32).even();
        for i in 0..n * n {
            h.v[i] += smooth(0.494, 0.506, f.v[i]) * (0.25 - k as f32 * 0.045);
            if f.v[i] > 0.5 {
                id[i] = hash(id[i] as i32, k as i32, 5);
            }
        }
    }
    let line = c.streaks(3, 44, 4, 350);
    let fine = c.rough(30, 4, 351);
    c.paint(0.2, 0.9, |i, _, _| {
        let t = 0.72 + srnd(id[i], 1) * 0.025 + (line.v[i] - 0.5) * 0.1 + (fine.v[i] - 0.5) * 0.08 + (bend.v[i] - 0.5) * 0.12;
        Px {
            color: warm(gray(t), srnd(id[i], 2) * 0.03 + (bend.v[i] - 0.5) * 0.05),
            rough: 0.5 + rnd(id[i], 3) * 0.12 + (fine.v[i] - 0.5) * 0.2,
            height: 0.08 + h.v[i] + (line.v[i] - 0.5) * 0.12 + (fine.v[i] - 0.5) * 0.06 + (bend.v[i] - 0.5) * 0.15,
            ..Px::default()
        }
    })
}

/// Hardened crust in plates, and what glows between them.
pub(crate) fn crust(c: &Canvas, seed: u32, cells: i32, wide: f32) -> (Field, Field, Field) {
    let bx = c.clouds(6, 4, seed);
    let by = c.clouds(6, 4, seed + 1);
    let wide_ = c.clouds(4, 3, seed + 2);
    let plates = Cells::new(cells, 0.95, seed + 3);
    let small = Cells::new(cells * 3, 0.95, seed + 4);
    let at = |i: usize, u: f32, v: f32| (u + (bx.v[i] - 0.5) * 0.09, v + (by.v[i] - 0.5) * 0.09);
    let n = c.n;
    let crack = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        let (x, y) = at(i, u, v);
        let (_, e) = plates.border(x, y);
        let w = mix(0.4, 1.6, wide_.v[i]) * wide;
        smooth(w, w * 0.25, e / cells as f32)
    });
    let fine = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        let (x, y) = at(i, u, v);
        let (cell, e) = small.border(x, y);
        let w = wide * 0.35 * rnd(cell.id, 1);
        smooth(w, 0.0, e / (cells * 3) as f32)
    });
    let edge = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        let (x, y) = at(i, u, v);
        plates.border(x, y).1
    });
    (crack, fine, edge)
}

fn cracked_lava(c: &Canvas) -> Look {
    let (crack, fine, edge) = crust(c, 360, 6, 0.012);
    let rough = c.rough(12, 6, 370);
    let warmth = crack.blur(0.02);
    let hot = c.clouds(5, 3, 371);
    c.paint(0.4, 0.8, |i, _, _| {
        let glow = sat(crack.v[i] * mix(0.55, 1.0, hot.v[i]) + fine.v[i] * warmth.v[i] * 1.4 + warmth.v[i] * warmth.v[i] * 0.25);
        let rock = mix(0.3, 0.62, rough.v[i]);
        let mut p = Px {
            color: warm(gray(rock), 0.03),
            rough: 0.86,
            height: smooth(0.0, 0.22, edge.v[i]) * 0.55 + rough.v[i] * 0.3 - fine.v[i] * 0.12,
            glow,
            ..Px::default()
        };
        p.color = mix3(p.color, rgb(0xff7a28), smooth(0.25, 0.8, glow));
        p.tint = 1.0 - smooth(0.15, 0.5, glow);
        p.height *= 1.0 - crack.v[i];
        p
    })
}

fn concrete(c: &Canvas) -> Look {
    let blot = c.clouds(3, 5, 380);
    let mid = c.rough(14, 5, 381);
    let fine = c.grain(382);
    let holes = Cells::new(34, 1.0, 383);
    let stain = c.streaks(9, 2, 4, 384);
    let bend = c.clouds(5, 6, 385);
    let line = c.clouds(2, 2, 386);
    c.paint(0.05, 0.9, |i, u, v| {
        let q = holes.at(u, v);
        let r = if rnd(q.id, 1) < 0.34 { mix(0.06, 0.24, rnd(q.id, 2) * rnd(q.id, 3)) } else { 0.0 };
        let hole = if r > 0.0 { smooth(r, r * 0.6, q.near) } else { 0.0 };
        // One hairline crack that comes and goes, faint: it is what shows the repeats.
        let k = (line.at(u + (bend.v[i] - 0.5) * 0.12, v) - 0.5).abs();
        let crack = smooth(0.0045, 0.0, k) * smooth(0.56, 0.7, blot.v[i]);
        let t = 0.80 + (blot.v[i] - 0.5) * 0.11 + (mid.v[i] - 0.5) * 0.09 + (fine.v[i] - 0.5) * 0.045 + (stain.v[i] - 0.5) * 0.05;
        Px {
            color: warm(gray(t * (1.0 - hole * 0.3) * (1.0 - crack * 0.06)), (blot.v[i] - 0.5) * 0.03),
            rough: 0.74 + (0.5 - blot.v[i]) * 0.22 + (mid.v[i] - 0.5) * 0.16,
            height: 0.62 + (mid.v[i] - 0.5) * 0.28 + (fine.v[i] - 0.5) * 0.06 - hole * 0.4 - crack * 0.05,
            ..Px::default()
        }
    })
}

fn limestone(c: &Canvas) -> Look {
    let beds = c.streaks(3, 12, 5, 390);
    let blot = c.clouds(4, 5, 391);
    let pits = c.rough(26, 4, 392);
    let shells = Cells::new(23, 1.0, 393);
    c.paint(0.1, 1.0, |i, u, v| {
        let q = shells.at(u, v);
        let shell = if rnd(q.id, 1) < 0.16 { smooth(0.3, 0.2, q.near) * smooth(0.06, 0.14, q.near) } else { 0.0 };
        let pit = smooth(0.72, 0.9, pits.v[i]) * smooth(0.3, 0.7, blot.v[i]) * 0.7;
        let t = 0.86 + (beds.v[i] - 0.5) * 0.14 + (blot.v[i] - 0.5) * 0.1 + shell * 0.06;
        Px {
            color: warm(gray(t * (1.0 - pit * 0.35)), 0.025 + (blot.v[i] - 0.5) * 0.06),
            rough: 0.8 + pit * 0.12 + (beds.v[i] - 0.5) * 0.08,
            height: 0.62 + (beds.v[i] - 0.5) * 0.45 + (pits.v[i] - 0.5) * 0.12 - pit * 0.45 + shell * 0.1,
            ..Px::default()
        }
    })
}

fn granite(c: &Canvas) -> Look {
    let warp = c.clouds(20, 3, 400);
    let big = Cells::new(46, 1.0, 401);
    let small = Cells::new(107, 1.0, 402);
    let cloud = c.clouds(4, 4, 403);
    c.paint(0.008, 0.0, |i, u, v| {
        let k = (warp.v[i] - 0.5) * 0.035;
        let a = big.at(u + k, v - k);
        let b = small.at(u - k, v + k);
        // Milky feldspar, clear gray quartz, black mica.
        let r = rnd(a.id, 1) + (cloud.v[i] - 0.5) * 0.3;
        let mut t = if r < 0.42 { 0.88 } else if r < 0.8 { 0.70 } else { 0.56 };
        let mut hue = if r < 0.42 { 0.035 } else { -0.01 };
        t += srnd(a.id, 2) * 0.07;
        let s = rnd(b.id, 1);
        let mut rough = 0.24;
        if s < 0.13 {
            t = 0.2 + rnd(b.id, 2) * 0.12;
            rough = 0.4;
            hue = 0.0;
        } else if s < 0.3 {
            t = mix(t, 0.94, 0.55);
        }
        t *= 1.0 - smooth(0.12, 0.0, a.next - a.near) * 0.1;
        Px { color: warm(gray(t), hue), rough, height: 0.5 + t * 0.15, ..Px::default() }
    })
}

/// Paving slabs of three sizes.
fn pavement(c: &Canvas) -> Look {
    let blot = c.clouds(5, 5, 410);
    let fine = c.rough(40, 4, 411);
    let dirt = c.clouds(9, 5, 412);
    let grit = c.grain(413);
    // A 4 by 4 pattern: (column, row, width, height) in quarters of the tile.
    const SLABS: [(i32, i32, i32, i32); 7] =
        [(0, 0, 2, 2), (2, 0, 2, 1), (2, 1, 1, 1), (3, 1, 1, 2), (0, 2, 1, 2), (1, 2, 2, 2), (3, 3, 1, 1)];
    c.paint(0.14, 1.0, |i, u, v| {
        let (gx, gy) = (u * 4.0, v * 4.0);
        let mut hit = (0u32, 0.0f32, 0.0f32, 1.0f32, 1.0f32);
        for (k, &(x, y, w, h)) in SLABS.iter().enumerate() {
            let (dx, dy) = (gx - x as f32, gy - y as f32);
            if dx >= 0.0 && dy >= 0.0 && dx < w as f32 && dy < h as f32 {
                hit = (hash(k as i32, 1, 414), dx / w as f32, dy / h as f32, w as f32 * 0.25, h as f32 * 0.25);
            }
        }
        let (id, x, y, w, h) = hit;
        let e = rounded(&Piece { id, x, y, edge: 0.0 }, w, h, 0.012) * c.studs + (fine.v[i] - 0.5) * 0.04;
        let top = smooth(0.03, 0.11, e);
        let t = 0.78 + srnd(id, 1) * 0.06 + (blot.v[i] - 0.5) * 0.15 + (fine.v[i] - 0.5) * 0.1 + (grit.v[i] - 0.5) * 0.05;
        let grime = smooth(0.35, 0.03, e) * smooth(0.35, 0.75, dirt.v[i]);
        let slab = Px {
            color: warm(gray(t * (1.0 - grime * 0.22)), srnd(id, 2) * 0.03),
            rough: 0.76 + (blot.v[i] - 0.5) * 0.2,
            height: 0.82 + srnd(id, 3) * 0.05 + (fine.v[i] - 0.5) * 0.09 + (blot.v[i] - 0.5) * 0.06,
            ..Px::default()
        };
        let joint = Px { color: warm(gray(0.4 + grit.v[i] * 0.16), 0.06), tint: 0.35, rough: 0.96, height: 0.12 + grit.v[i] * 0.12, ..Px::default() };
        joint.under(slab, top)
    })
}

/// How a wall of bricks is laid and worn.
pub(crate) struct Wall {
    pub cols: i32,
    pub rows: i32,
    pub seed: u32,
    /// Joint width in studs.
    pub joint: f32,
    /// Ragged edges, 0 to 1.
    pub worn: f32,
    pub depth: f32,
}

/// Bricks painted by `brick(piece, index, mask)` in `mortar`.
pub(crate) fn wall(c: &Canvas, w: &Wall, mortar: Rgb, tint: f32, brick: impl Fn(&Piece, usize, f32) -> Px + Sync) -> Look {
    let bx = c.clouds(14, 3, w.seed + 1);
    let by = c.clouds(14, 3, w.seed + 2);
    let chip = c.rough(22, 4, w.seed + 3);
    let grit = c.grain(w.seed + 4);
    let sand = c.rough(60, 3, w.seed + 5);
    let (cw, ch) = (1.0 / w.cols as f32, 1.0 / w.rows as f32);
    c.paint(w.depth, 0.9, |i, u, v| {
        let k = 0.0035 * w.worn;
        let p = bricks(u + (bx.v[i] - 0.5) * k * 2.0, v + (by.v[i] - 0.5) * k * 2.0, w.cols, w.rows, 0.5, w.seed);
        let mut e = rounded(&p, cw, ch, 0.007) * c.studs - w.joint * 0.5;
        // Bitten corners, on some bricks more than on others.
        e -= smooth(0.55, 0.95, chip.v[i]) * 0.13 * w.worn * rnd(p.id, 41);
        e += (sand.v[i] - 0.5) * 0.02 * w.worn;
        let top = smooth(-0.005, 0.045, e);
        let face = brick(&p, i, top);
        let bed = Px {
            color: mul(mortar, 0.84 + sand.v[i] * 0.22 + (grit.v[i] - 0.5) * 0.12),
            tint,
            rough: 0.95,
            height: 0.24 + sand.v[i] * 0.16 + (grit.v[i] - 0.5) * 0.05,
            ..Px::default()
        };
        bed.under(face, top)
    })
}

/// The face of a fired brick.
pub(crate) struct Fired {
    blot: Field,
    fine: Field,
    pits: Field,
    grit: Field,
}

impl Fired {
    pub fn new(c: &Canvas, seed: u32) -> Self {
        Fired { blot: c.clouds(10, 4, seed), fine: c.rough(45, 4, seed + 1), pits: c.rough(34, 3, seed + 2), grit: c.grain(seed + 3) }
    }

    pub fn face(&self, p: &Piece, i: usize, color: Rgb, tones: f32) -> Px {
        let pit = smooth(0.72, 0.9, self.pits.v[i]);
        let mut tone = 1.0 + srnd(p.id, 1) * tones;
        if rnd(p.id, 2) < 0.13 {
            tone *= 1.0 - tones * 1.6; // one burnt darker
        }
        let t = tone * (1.0 + (self.blot.v[i] - 0.5) * 0.3 + (self.fine.v[i] - 0.5) * 0.2 + (self.grit.v[i] - 0.5) * 0.08) * (1.0 - pit * 0.22);
        Px {
            color: warm(mul(color, t), srnd(p.id, 3) * tones * 0.35),
            rough: 0.8 + (self.fine.v[i] - 0.5) * 0.2 + pit * 0.1,
            height: 0.84 + srnd(p.id, 4) * 0.07 + (p.x - 0.5) * srnd(p.id, 5) * 0.08 + (self.fine.v[i] - 0.5) * 0.12 + (self.blot.v[i] - 0.5) * 0.08 - pit * 0.14,
            ..Px::default()
        }
    }
}

fn brick(c: &Canvas) -> Look {
    let fired = Fired::new(c, 430);
    let w = Wall { cols: 4, rows: 12, seed: 420, joint: 0.09, worn: 0.8, depth: 0.16 };
    wall(c, &w, rgb(0xcdc8c0), 0.12, |p, i, _| fired.face(p, i, rgb(0xd0c4bd), 0.13))
}

/// Rounded stones, big ones first, in `bed`.
pub(crate) struct Stones {
    pub cells: i32,
    pub seed: u32,
    pub jitter: f32,
    /// How far a stone reaches from its middle, in cells: small for round ones.
    pub reach: f32,
    /// How round: the part of a cell its shoulder takes.
    pub round: f32,
    pub gap: f32,
}

pub(crate) fn stones(c: &Canvas, s: &Stones, stone: impl Fn(&Cell, usize) -> Px + Sync, bed: impl Fn(usize) -> Px + Sync, depth: f32) -> Look {
    let bx = c.clouds(s.cells as usize * 2, 3, s.seed + 1);
    let by = c.clouds(s.cells as usize * 2, 3, s.seed + 2);
    let cells = Cells::new(s.cells, s.jitter, s.seed);
    let k = 0.16 / s.cells as f32;
    c.paint(depth, 0.6, |i, u, v| {
        let (cell, e) = cells.border(u + (bx.v[i] - 0.5) * k, v + (by.v[i] - 0.5) * k);
        let reach = s.reach * mix(0.88, 1.1, rnd(cell.id, 53));
        // (the nearer of its straight sides and a circle, without a corner between)
        let e = soft_min(e, reach - cell.near, 0.12) - s.gap;
        let r = s.round * mix(0.75, 1.2, rnd(cell.id, 51));
        let t = sat(e / r);
        let dome = (1.0 - (1.0 - t) * (1.0 - t)).max(0.0).sqrt();
        let mut p = stone(&cell, i);
        p.height = p.height * mix(0.15, 1.0, dome) * mix(0.82, 1.0, rnd(cell.id, 52));
        bed(i).under(p, smooth(-0.02, 0.05, e))
    })
}

fn pebble(c: &Canvas) -> Look {
    let fine = c.rough(40, 4, 441);
    let blot = c.clouds(24, 3, 442);
    let grit = c.grain(443);
    let bands = c.streaks(12, 40, 3, 444);
    let s = Stones { cells: 12, seed: 440, jitter: 0.75, reach: 0.62, round: 0.36, gap: 0.01 };
    stones(
        c,
        &s,
        |q, i| {
            let band = if rnd(q.id, 5) < 0.25 { (bands.v[i] - 0.5) * 0.25 } else { 0.0 };
            let t = mix(0.6, 0.92, rnd(q.id, 1)) + (blot.v[i] - 0.5) * 0.12 + (fine.v[i] - 0.5) * 0.08 + band;
            Px { color: warm(gray(t), srnd(q.id, 2) * 0.09), rough: 0.42 + rnd(q.id, 3) * 0.24 + (fine.v[i] - 0.5) * 0.15, height: 0.96 + (fine.v[i] - 0.5) * 0.04, ..Px::default() }
        },
        |i| Px { color: warm(gray(0.42 + grit.v[i] * 0.2), 0.07), tint: 0.7, rough: 0.96, height: 0.06 + grit.v[i] * 0.08, ..Px::default() },
        0.32,
    )
}

fn cobblestone(c: &Canvas) -> Look {
    let fine = c.rough(30, 5, 451);
    let blot = c.clouds(12, 4, 452);
    let grit = c.rough(70, 3, 453);
    let moss = c.clouds(5, 4, 454);
    let s = Stones { cells: 8, seed: 450, jitter: 0.6, reach: 0.68, round: 0.34, gap: 0.02 };
    stones(
        c,
        &s,
        |q, i| {
            let slope = q.dx * srnd(q.id, 6) * 0.14 + q.dy * srnd(q.id, 7) * 0.14;
            let t = mix(0.64, 0.86, rnd(q.id, 1)) + (blot.v[i] - 0.5) * 0.18 + (fine.v[i] - 0.5) * 0.16;
            Px { color: warm(gray(t), srnd(q.id, 2) * 0.05), rough: 0.66 + (0.5 - blot.v[i]) * 0.2 + (fine.v[i] - 0.5) * 0.15, height: 0.86 + slope + (fine.v[i] - 0.5) * 0.14, ..Px::default() }
        },
        |i| {
            let green = smooth(0.45, 0.7, moss.v[i]);
            Px { color: mul(mix3(rgb(0x6f675c), rgb(0x5b6640), green * 0.6), 0.8 + grit.v[i] * 0.5), tint: 0.35, rough: 0.97, height: 0.08 + grit.v[i] * 0.16, ..Px::default() }
        },
        0.4,
    )
}

fn rock(c: &Canvas) -> Look {
    let n = c.n;
    // Faces broken off at angles: the highest of many tilted planes per cell.
    let bx = c.clouds(6, 4, 460);
    let by = c.clouds(6, 4, 461);
    let facets = |cells: i32, seed: u32| {
        let q = Cells::new(cells, 0.95, seed);
        c.field(|u, v| {
            let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
            let (x, y) = (u + (bx.v[i] - 0.5) * 0.14, v + (by.v[i] - 0.5) * 0.14);
            let a = q.at(x, y);
            let k = smooth(0.0, 0.16, a.next - a.near);
            mix(0.32, rnd(a.id, 1) + (a.dx * srnd(a.id, 2) + a.dy * srnd(a.id, 3)) * 1.1, k)
        })
    };
    let big = facets(4, 462);
    let mid = facets(9, 463);
    let crack = c.ridges(4, 5, 465);
    let fine = c.rough(18, 6, 466);
    let blot = c.clouds(3, 5, 467);
    let h = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        sat(0.12 + big.v[i] * 0.42 + mid.v[i] * 0.2 + (fine.v[i] - 0.5) * 0.15 - smooth(0.8, 0.97, crack.v[i]) * 0.12 + (blot.v[i] - 0.5) * 0.2)
    });
    let soft = h.blur(0.012);
    c.paint(0.95, 0.3, |i, _, _| {
        let raised = sat((h.v[i] - soft.v[i]) * 9.0);
        let t = 0.7 + (blot.v[i] - 0.5) * 0.2 + (fine.v[i] - 0.5) * 0.14 + raised * 0.08;
        Px { color: warm(gray(t), (blot.v[i] - 0.5) * 0.08), rough: 0.8 + (fine.v[i] - 0.5) * 0.16, height: h.v[i], ..Px::default() }
    })
}

fn sandstone(c: &Canvas) -> Look {
    let bend = c.clouds(3, 4, 470);
    let band = c.streaks(2, 20, 5, 471);
    let grit = c.grain(472);
    let fine = c.rough(50, 3, 473);
    let blot = c.clouds(4, 4, 474);
    c.paint(0.16, 0.9, |i, u, v| {
        let b = band.at(u, v + (bend.v[i] - 0.5) * 0.07);
        let step = smooth(0.35, 0.65, b);
        let t = 0.8 + (step - 0.5) * 0.035 + (grit.v[i] - 0.5) * 0.09 + (fine.v[i] - 0.5) * 0.07;
        Px {
            color: warm(gray(t), 0.03 + (b - 0.5) * 0.07 + (blot.v[i] - 0.5) * 0.04),
            rough: 0.88 + (grit.v[i] - 0.5) * 0.1,
            height: 0.4 + step * 0.16 + (b - 0.5) * 0.2 + (fine.v[i] - 0.5) * 0.12 + (grit.v[i] - 0.5) * 0.05,
            ..Px::default()
        }
    })
}

// ------------------------------------------------------------------- metal

/// Rust: how much, and its color.
pub(crate) struct Rust {
    big: Field,
    fine: Field,
    grit: Field,
    pub amount: Field,
}

impl Rust {
    /// `share` of the surface, 0 to 1.
    pub fn new(c: &Canvas, seed: u32, share: f32) -> Self {
        let big = c.clouds(4, 6, seed);
        let fine = c.rough(20, 5, seed + 1);
        let edge = 1.0 - share;
        let mut amount = big.clone().zip(&fine, |a, b| a * 0.75 + b * 0.25);
        amount = amount.even().map(|v| smooth(edge - 0.07, edge + 0.07, v));
        Rust { big, fine, grit: c.grain(seed + 2), amount }
    }

    pub fn px(&self, i: usize) -> Px {
        let t = self.fine.v[i] * 0.7 + self.big.v[i] * 0.2 + self.grit.v[i] * 0.1;
        Px {
            color: ramp(&[(0.15, rgb(0x4d342b)), (0.4, rgb(0x6d4634)), (0.6, rgb(0x87573c)), (0.85, rgb(0xa67852))], t),
            tint: 0.12,
            rough: 0.92,
            metal: 0.0,
            height: 0.5 + (self.fine.v[i] - 0.4) * 0.6 + (self.grit.v[i] - 0.5) * 0.1,
            glow: 0.0,
        }
    }
}

fn corroded_metal(c: &Canvas) -> Look {
    let rust = Rust::new(c, 480, 0.5);
    let blot = c.clouds(6, 5, 490);
    let scratch = c.scratches((c.n as u32) / 2, 0.02, 0.2, 0.12, 491);
    c.paint(0.07, 1.0, |i, _, _| {
        let paint = Px {
            color: gray(0.72 + (blot.v[i] - 0.5) * 0.2 + scratch.v[i] * 0.08),
            rough: 0.42 + (blot.v[i] - 0.5) * 0.25,
            metal: 0.75,
            height: 0.55 - scratch.v[i] * 0.06,
            ..Px::default()
        };
        let mut p = paint.under(rust.px(i), rust.amount.v[i]);
        // Stained around the patches.
        let near = rust.amount.v[i];
        p.color = mix3(p.color, rgb(0x8a6a56), smooth(0.0, 0.3, near) * (1.0 - near) * 0.6);
        p
    })
}

/// The raised lozenges of tread plate, `cells` to the tile: height.
pub(crate) fn tread(u: f32, v: f32, cells: i32) -> f32 {
    let (px, py) = (u * cells as f32, v * cells as f32);
    let (cx, cy) = (px.floor(), py.floor());
    let mut h = 0.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (x, y) = (cx + dx as f32, cy + dy as f32);
            let odd = ((x as i32) + (y as i32)).rem_euclid(2) == 1;
            let (qx, qy) = (px - x - 0.5, py - y - 0.5);
            let (a, b) = if odd { (qx + qy, qx - qy) } else { (qx - qy, qx + qy) };
            let (a, b) = (a * 0.707, b * 0.707);
            // Pointed at both ends.
            let along = (a / 0.44).abs();
            let w = 0.13 * (1.0 - along * along);
            if along < 1.0 && w > 0.0 {
                h = h.max(smooth(0.0, 0.5, 1.0 - b.abs() / w) * smooth(1.0, 0.75, along));
            }
        }
    }
    h
}

fn diamond_plate(c: &Canvas) -> Look {
    let blot = c.clouds(5, 5, 500);
    let fine = c.grain(501);
    let scratch = c.scratches(c.n as u32, 0.1, 0.5, 0.08, 502);
    c.paint(0.05, 1.2, |i, u, v| {
        let h = tread(u, v, 6);
        let worn = smooth(0.7, 1.0, h);
        Px {
            color: gray(0.72 + (blot.v[i] - 0.5) * 0.12 + worn * 0.16 + (fine.v[i] - 0.5) * 0.03 - scratch.v[i] * 0.05),
            rough: 0.4 + (blot.v[i] - 0.5) * 0.26 - worn * 0.14 + scratch.v[i] * 0.12,
            metal: 0.92,
            height: 0.12 + h * 0.82 - scratch.v[i] * 0.03,
            ..Px::default()
        }
    })
}

fn foil(c: &Canvas) -> Look {
    // Crumpled: creases between flat faces, at three sizes.
    let bx = c.clouds(4, 3, 510);
    let by = c.clouds(4, 3, 511);
    let n = c.n;
    let mut h = Field::new(n);
    for (cells, k) in [(4, 0.5), (9, 0.27), (21, 0.13)] {
        let q = Cells::new(cells, 1.0, 512 + cells as u32);
        let f = c.field(|u, v| {
            let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
            let a = q.at(u + (bx.v[i] - 0.5) * 0.08, v + (by.v[i] - 0.5) * 0.08);
            sat(0.45 + (a.dx * srnd(a.id, 1) + a.dy * srnd(a.id, 2)) * 0.9 + a.near * 0.25)
        });
        h = h.zip(&f, |a, b| a + b * k);
    }
    let h = h.blur(0.0025);
    c.paint(0.18, 0.5, |i, _, _| Px { color: gray(0.9), rough: 0.17 + bx.v[i] * 0.1, metal: 1.0, height: sat(h.v[i]), ..Px::default() })
}

fn metal(c: &Canvas) -> Look {
    let brush = c.streaks(3, 260, 3, 520);
    let brush2 = c.streaks(8, 120, 3, 521);
    let blot = c.clouds(4, 5, 522);
    let scratch = c.scratches(c.n as u32 / 2, 0.0, 0.5, 0.1, 523);
    c.paint(0.006, 0.0, |i, _, _| {
        let b = brush.v[i] * 0.6 + brush2.v[i] * 0.4;
        Px {
            color: gray(0.86 + (b - 0.5) * 0.09 + (blot.v[i] - 0.5) * 0.06),
            rough: 0.33 + (b - 0.5) * 0.16 + (blot.v[i] - 0.5) * 0.2 + scratch.v[i] * 0.1,
            metal: 0.95,
            height: 0.5 + (b - 0.5) * 0.7 - scratch.v[i] * 0.4,
            ..Px::default()
        }
    })
}

// ------------------------------------------------------------------- ground

/// A lawn: blades over blades.
pub(crate) struct Lawn {
    pub seed: u32,
    pub count: f32,
    pub length: f32,
    pub width: f32,
    pub bend: f32,
}

/// Which blade shows where, and how high it stands.
pub(crate) fn lawn(c: &Canvas, l: &Lawn) -> crate::canvas::Strokes {
    let mut s = c.strokes();
    let k = 1.0 / c.studs;
    let count = (l.count * c.studs * c.studs) as u32;
    let lie = c.clouds(5, 3, l.seed + 1);
    for i in 0..count {
        let h = hash(i as i32, 3, l.seed);
        let (u, v) = (rnd(h, 1), rnd(h, 2));
        // Neighbours lean about the same way.
        let turn = lie.at(u, v) * 1.6 + srnd(h, 3) * 0.33;
        let up = i as f32 / count as f32;
        let from = up * 0.45 + rnd(h, 4) * 0.12;
        s.draw(
            &Stroke {
                u,
                v,
                turn,
                length: l.length * mix(0.55, 1.15, rnd(h, 5)) * k,
                width: l.width * mix(0.7, 1.2, rnd(h, 6)) * k,
                bend: srnd(h, 7) * l.bend,
                from,
                to: from + mix(0.18, 0.42, rnd(h, 8)),
                round: 0.05,
            },
            h | 1,
            |t| (1.0 - t * t * t) * smooth(-0.3, 0.2, t),
        );
    }
    s
}

fn grass(c: &Canvas) -> Look {
    let s = lawn(c, &Lawn { seed: 530, count: 260.0, length: 0.62, width: 0.026, bend: 0.5 });
    let blot = c.clouds(4, 4, 540);
    let soil = c.rough(30, 4, 541);
    c.paint(0.34, 0.9, |i, _, _| {
        let id = s.id[i];
        if id == 0 {
            return Px { color: warm(gray(0.26 + soil.v[i] * 0.1), 0.05), rough: 0.96, height: soil.v[i] * 0.08, ..Px::default() };
        }
        let [t, a] = s.at[i];
        let h = s.height[i];
        let rib = smooth(0.3, 0.0, a.abs()) * 0.05;
        let dry = (rnd(id, 11) < 0.07) as u32 as f32;
        let tone = 0.40 + h * 0.46 + srnd(id, 12) * 0.08 + t * 0.08 + (blot.v[i] - 0.5) * 0.14 + rib;
        let color = mix3(warm(gray(tone), srnd(id, 13) * 0.09 + 0.02), [tone * 1.18, tone * 1.06, tone * 0.76], dry * 0.8);
        Px { color, rough: 0.68 + srnd(id, 14) * 0.08, height: h, ..Px::default() }
    })
}

/// Broad leaves among the blades.
fn leafy_grass(c: &Canvas) -> Look {
    let mut s = lawn(c, &Lawn { seed: 550, count: 150.0, length: 0.7, width: 0.03, bend: 0.6 });
    let count = (26.0 * c.studs * c.studs) as u32;
    let k = 1.0 / c.studs;
    for i in 0..count {
        let h = hash(i as i32, 9, 551);
        // Leaves grow in threes from one stem.
        let (u, v) = (rnd(h / 3, 1), rnd(h / 3, 2));
        let from = 0.3 + i as f32 / count as f32 * 0.4;
        s.draw(
            &Stroke { u, v, turn: rnd(h, 3), length: mix(0.2, 0.42, rnd(h, 4)) * k, width: mix(0.05, 0.09, rnd(h, 5)) * k, bend: srnd(h, 6) * 0.3, from, to: from + 0.16, round: 0.09 },
            (h | 1) & !2,
            |t| 2.0 * (t * (1.0 - t)).max(0.0).sqrt() * (1.0 - t * 0.35),
        );
    }
    let blot = c.clouds(4, 4, 552);
    c.paint(0.4, 0.9, |i, _, _| {
        let id = s.id[i];
        let [t, a] = s.at[i];
        let h = s.height[i];
        let leaf = (id & 2 == 0 && id != 0) as u32 as f32;
        let vein = smooth(0.14, 0.0, a.abs()) + smooth(0.8, 1.0, tri(t * 6.0 - a.abs() * 1.4)) * 0.4;
        let tone = 0.36 + h * 0.48 + srnd(id, 12) * 0.09 + (blot.v[i] - 0.5) * 0.14 + leaf * vein * 0.07;
        Px { color: warm(gray(tone), srnd(id, 13) * 0.1), rough: 0.66 - leaf * 0.12 + srnd(id, 14) * 0.08, height: h, ..Px::default() }
    })
}

fn sand(c: &Canvas) -> Look {
    let bend = c.clouds(2, 4, 560);
    let wide = c.clouds(4, 3, 561);
    let grit = c.grain(562);
    let coarse = c.rough(60, 3, 563);
    let blot = c.clouds(4, 4, 564);
    c.paint(0.12, 0.3, |i, u, v| {
        // Wind ripples: steep on one side.
        let f = fract(v * 10.0 + (bend.v[i] - 0.5) * 2.2 + sin_turn(u) * 0.35);
        let ripple = if f < 0.68 { smooth(0.0, 0.68, f) } else { smooth(1.0, 0.68, f) };
        let k = mix(0.2, 1.0, smooth(0.2, 0.75, wide.v[i]));
        let speck = (rnd(hash((u * 512.0) as i32, (v * 512.0) as i32, 565), 1) < 0.012) as u32 as f32;
        let t = 0.8 + (grit.v[i] - 0.5) * 0.14 + (blot.v[i] - 0.5) * 0.08 + (ripple - 0.5) * 0.03 * k - speck * 0.22;
        Px {
            color: warm(gray(t), 0.03 + (grit.v[i] - 0.5) * 0.05),
            rough: 0.93 + (grit.v[i] - 0.5) * 0.1,
            height: 0.36 + ripple * 0.3 * k + (coarse.v[i] - 0.5) * 0.1 + (grit.v[i] - 0.5) * 0.07,
            ..Px::default()
        }
    })
}

/// Plain weave of round threads.
pub(crate) fn cloth(c: &Canvas, threads: i32, step: i32, seed: u32, color: impl Fn(&Weave, usize) -> Rgb + Sync, depth: f32) -> Look {
    let fuzz = c.grain(seed + 1);
    let slub = c.streaks(6, threads as usize, 2, seed + 2);
    let slub2 = c.streaks(threads as usize, 6, 2, seed + 3);
    c.paint(depth, 0.7, |i, u, v| {
        let w = weave(u, v, threads, step, seed);
        let thick = if w.across { slub.v[i] } else { slub2.v[i] };
        // Two strands twisted together.
        let twist = tri(w.along * 1.5 + w.side * 0.9) * 0.14;
        let h = sat(0.12 + w.round * (0.42 + w.over * 0.34) + (thick - 0.5) * 0.12 - twist * 0.6);
        let mut col = color(&w, i);
        col = mul(col, 0.62 + h * 0.42 + (fuzz.v[i] - 0.5) * 0.1 + (thick - 0.5) * 0.1 + srnd(w.id, 1) * 0.04);
        Px { color: col, rough: 0.9, height: h, ..Px::default() }
    })
}

fn fabric(c: &Canvas) -> Look {
    cloth(c, 48, 1, 570, |_, _| gray(0.9), 0.045)
}

fn snow(c: &Canvas) -> Look {
    let drift = c.clouds(3, 4, 580);
    let lumps = c.lumps(9, 4, 581);
    let fine = c.rough(60, 3, 582);
    let grit = c.grain(583);
    c.paint(0.2, 0.3, |i, _, _| {
        let sparkle = smooth(0.985, 1.0, grit.v[i]);
        let h = drift.v[i] * 0.55 + (1.0 - lumps.v[i]) * 0.22 + (fine.v[i] - 0.5) * 0.09 + (grit.v[i] - 0.5) * 0.025 + 0.12;
        Px {
            color: warm(gray(0.93 + (h - 0.5) * 0.07), (h - 0.55) * 0.05),
            rough: 0.72 - sparkle * 0.5 + (fine.v[i] - 0.5) * 0.12,
            height: h,
            ..Px::default()
        }
    })
}

fn mud(c: &Canvas) -> Look {
    let big = c.clouds(4, 4, 590);
    let lumps = c.lumps(9, 4, 591);
    let fine = c.rough(30, 4, 592);
    let blot = c.clouds(6, 4, 593);
    c.paint(0.4, 0.3, |i, _, _| {
        let h = sat(big.v[i] * 0.66 + (1.0 - lumps.v[i]) * 0.26 + (fine.v[i] - 0.5) * 0.07);
        // Water stands in the dents.
        let wet = smooth(0.38, 0.26, h);
        let damp = smooth(0.62, 0.34, h);
        let t = 0.7 - damp * 0.07 + (fine.v[i] - 0.5) * 0.08 + (blot.v[i] - 0.5) * 0.08;
        Px {
            color: warm(gray(t * (1.0 - wet * 0.07)), 0.05),
            rough: mix(mix(0.74, 0.4, damp) + (fine.v[i] - 0.5) * 0.16, 0.06, wet),
            height: mix(h, 0.3, wet),
            ..Px::default()
        }
    })
}

fn ground(c: &Canvas) -> Look {
    let big = c.clouds(5, 5, 600);
    let fine = c.rough(26, 5, 601);
    let grit = c.grain(602);
    let small = Cells::new(30, 1.0, 603);
    let tiny = Cells::new(70, 1.0, 604);
    let mut twigs = c.strokes();
    for i in 0..(1.6 * c.studs * c.studs) as u32 {
        let h = hash(i as i32, 5, 605);
        twigs.draw(
            &Stroke { u: rnd(h, 1), v: rnd(h, 2), turn: rnd(h, 3), length: mix(0.2, 0.7, rnd(h, 4)) / c.studs, width: 0.016 / c.studs, bend: srnd(h, 5) * 0.4, from: 0.7, to: 0.75, round: 0.2 },
            h | 1,
            |_| 1.0,
        );
    }
    c.paint(0.22, 0.7, |i, u, v| {
        let soil = Px {
            color: warm(gray(0.56 + (big.v[i] - 0.5) * 0.18 + (fine.v[i] - 0.5) * 0.18 + (grit.v[i] - 0.5) * 0.1), 0.05),
            rough: 0.94,
            height: 0.22 + big.v[i] * 0.28 + fine.v[i] * 0.2,
            ..Px::default()
        };
        let mut p = soil;
        for (cells, chance, k) in [(&tiny, 0.24, 0.12), (&small, 0.2, 0.3)] {
            let q = cells.at(u + (fine.v[i] - 0.5) * 0.006, v + (big.v[i] - 0.5) * 0.02);
            if rnd(q.id, 1) < chance {
                let r = mix(0.2, 0.42, rnd(q.id, 2));
                let t = 1.0 - q.near / r;
                if t > 0.0 {
                    let stone = Px {
                        color: warm(gray(mix(0.62, 0.84, rnd(q.id, 3)) + (fine.v[i] - 0.5) * 0.1), srnd(q.id, 4) * 0.06),
                        rough: 0.7,
                        height: (soil.height + k * (t * (2.0 - t)).sqrt() + 0.04).min(1.0),
                        ..Px::default()
                    };
                    p = p.under(stone, smooth(0.0, 0.16, t));
                }
            }
        }
        if twigs.id[i] != 0 {
            let twig = Px { color: warm(gray(mix(0.4, 0.75, rnd(twigs.id[i], 7))), 0.08), rough: 0.85, height: (p.height + 0.14).min(1.0), ..Px::default() };
            p = p.under(twig, 0.9);
        }
        p
    })
}

fn asphalt(c: &Canvas) -> Look {
    let warp = c.clouds(40, 2, 610);
    let stones = Cells::new(52, 1.0, 611);
    let small = Cells::new(97, 1.0, 612);
    let blot = c.clouds(3, 5, 613);
    let grit = c.grain(614);
    c.paint(0.075, 1.2, |i, u, v| {
        let k = (warp.v[i] - 0.5) * 0.012;
        let a = stones.border(u + k, v - k);
        let b = small.border(u - k, v + k);
        // Chips of stone level with the tar between them.
        let chip = |q: &(Cell, f32), r: f32| smooth(0.06, 0.2, q.1) * (rnd(q.0.id, 1) < r) as u32 as f32;
        let (ca, cb) = (chip(&a, 0.62), chip(&b, 0.7) * 0.75);
        let (id, top) = if ca > 0.05 { (a.0.id, ca) } else { (b.0.id, cb) };
        let stone = mix(0.62, 0.95, rnd(id, 2)) + (grit.v[i] - 0.5) * 0.1;
        let tar = 0.44 + (grit.v[i] - 0.5) * 0.14;
        Px {
            color: warm(gray(mix(tar, stone, top) * (1.0 + (blot.v[i] - 0.5) * 0.22)), srnd(id, 3) * 0.03 * top),
            rough: 0.86 - top * 0.1 + (blot.v[i] - 0.5) * 0.16,
            height: 0.25 + top * mix(0.35, 0.65, rnd(id, 4)) + (grit.v[i] - 0.5) * 0.08,
            ..Px::default()
        }
    })
}

fn salt(c: &Canvas) -> Look {
    let bx = c.clouds(7, 4, 620);
    let by = c.clouds(7, 4, 621);
    let plates = Cells::new(5, 0.8, 622);
    let fine = c.rough(40, 4, 623);
    let grit = c.grain(624);
    let blot = c.clouds(4, 4, 625);
    c.paint(0.13, 0.7, |i, u, v| {
        let (q, e) = plates.border(u + (bx.v[i] - 0.5) * 0.05, v + (by.v[i] - 0.5) * 0.05);
        // Crust pushed up along the borders of the plates.
        let w = mix(0.05, 0.13, blot.v[i]);
        let ridge = smooth(w, 0.0, e);
        let split = smooth(0.012, 0.0, e);
        let t = 0.9 + ridge * 0.07 + (fine.v[i] - 0.5) * 0.08 + srnd(q.id, 1) * 0.02 + (blot.v[i] - 0.5) * 0.06;
        Px {
            color: warm(gray(t - split * 0.12), 0.01 - ridge * 0.015),
            rough: 0.68 + ridge * 0.2 + (grit.v[i] - 0.5) * 0.24,
            height: 0.3 + ridge * (0.42 + fine.v[i] * 0.2) - split * 0.35 + (fine.v[i] - 0.5) * 0.18 + (grit.v[i] - 0.5) * 0.08,
            ..Px::default()
        }
    })
}

/// White fracture sheets inside clear ice.
fn fractures(c: &Canvas, seed: u32, f: usize) -> Field {
    let bx = c.clouds(5, 5, seed);
    let mut out = Field::new(c.n);
    for k in 0..3u32 {
        let a = c.clouds(f + k as usize, 2, seed + 10 + k);
        let fade = c.clouds(4, 3, seed + 20 + k);
        let n = c.n;
        let line = c.field(|u, v| {
            let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
            let d = a.at(u + (bx.v[i] - 0.5) * 0.03, v - (bx.v[i] - 0.5) * 0.03) - 0.5;
            // Sharp on one side, a soft sheet on the other.
            let sheet = if d > 0.0 { smooth(0.1, 0.0, d) * 0.45 } else { 0.0 };
            (smooth(0.006, 0.0, d.abs()) + sheet) * smooth(0.35, 0.7, fade.v[i])
        });
        out = out.zip(&line, |a, b| a.max(b));
    }
    out
}

fn ice(c: &Canvas) -> Look {
    let cracks = fractures(c, 630, 3);
    let fine = fractures(c, 645, 7);
    let deep = c.clouds(3, 5, 660);
    let wave = c.clouds(5, 2, 664);
    let frost = c.rough(30, 4, 661);
    let bubbles = Cells::new(40, 1.0, 662);
    c.paint(0.05, 0.1, |i, u, v| {
        let q = bubbles.at(u, v);
        let bubble = if rnd(q.id, 1) < 0.16 { smooth(0.16, 0.1, q.near) * 0.6 } else { 0.0 };
        let white = sat(cracks.v[i] + fine.v[i] * 0.45 + bubble * smooth(0.45, 0.7, deep.v[i]));
        let base = mix3(rgb(0xb4cddb), rgb(0xd3e4ec), smooth(0.1, 0.9, deep.v[i]));
        let hoar = smooth(0.62, 0.9, frost.v[i]) * smooth(0.5, 0.8, deep.v[i]);
        Px {
            color: mix3(base, [1.0; 3], sat(white * 0.9 + hoar * 0.35)),
            rough: 0.06 + white * 0.12 + hoar * 0.3,
            height: 0.5 + (wave.v[i] - 0.5) * 0.5 - cracks.v[i] * 0.08 + hoar * 0.05,
            ..Px::default()
        }
    })
}

fn glacier(c: &Canvas) -> Look {
    let n = c.n;
    let bend = c.clouds(3, 4, 670);
    let layers = c.streaks(2, 9, 5, 671);
    let cracks = fractures(c, 680, 4);
    let crust = c.clouds(4, 5, 672);
    let fine = c.rough(28, 4, 673);
    let cut = c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        layers.at(u, v + (bend.v[i] - 0.5) * 0.16)
    });
    c.paint(0.34, 0.4, |i, _, _| {
        let snow = smooth(0.5, 0.8, crust.v[i] + (fine.v[i] - 0.5) * 0.1) * 0.85;
        let l = cut.v[i];
        let blue = mix3(rgb(0xb9d6e4), rgb(0xe4eef3), smooth(0.2, 0.75, l));
        let ice = Px {
            color: mix3(blue, [0.96, 0.98, 1.0], cracks.v[i] * 0.6),
            rough: 0.18 + l * 0.22,
            height: 0.2 + smooth(0.2, 0.75, l) * 0.3 - cracks.v[i] * 0.08 + (fine.v[i] - 0.5) * 0.05,
            ..Px::default()
        };
        let top = Px { color: gray(0.96), rough: 0.8, height: 0.62 + (crust.v[i] - 0.5) * 0.5 + (fine.v[i] - 0.5) * 0.12, ..Px::default() };
        ice.under(top, snow)
    })
}

// -------------------------------------------------------------------- made

fn cardboard(c: &Canvas) -> Look {
    let fibre = c.streaks(30, 60, 3, 690);
    let blot = c.clouds(4, 4, 691);
    let grit = c.grain(692);
    let mut flecks = c.strokes();
    for i in 0..(30.0 * c.studs * c.studs) as u32 {
        let h = hash(i as i32, 6, 693);
        flecks.draw(
            &Stroke { u: rnd(h, 1), v: rnd(h, 2), turn: rnd(h, 3), length: mix(0.03, 0.12, rnd(h, 4)) / c.studs, width: 0.006 / c.studs, bend: srnd(h, 5), from: 0.5, to: 0.5, round: 0.0 },
            h | 1,
            |_| 1.0,
        );
    }
    c.paint(0.02, 0.6, |i, _, v| {
        // The flutes inside show as soft ribs.
        let rib = tri(v * 48.0);
        let fleck = if flecks.id[i] != 0 { srnd(flecks.id[i], 1) * 0.1 } else { 0.0 };
        let t = 0.76 + (fibre.v[i] - 0.5) * 0.1 + (blot.v[i] - 0.5) * 0.07 + (rib - 0.5) * 0.045 + (grit.v[i] - 0.5) * 0.04 + fleck;
        Px { color: warm(gray(t), 0.03), rough: 0.88 + (fibre.v[i] - 0.5) * 0.08, height: 0.4 + rib * 0.35 + (fibre.v[i] - 0.5) * 0.12, ..Px::default() }
    })
}

fn carpet(c: &Canvas) -> Look {
    // Tufts of a cut pile, combed about.
    let tufts = Cells::new(74, 0.8, 700);
    let comb = c.clouds(5, 4, 701);
    let grit = c.grain(702);
    let bx = c.clouds(74, 2, 703);
    c.paint(0.05, 0.9, |i, u, v| {
        let k = (bx.v[i] - 0.5) * 0.006;
        let q = tufts.at(u + k, v - k);
        let dome = sat(1.0 - q.near * q.near * 1.5);
        // Threads of the tuft, fanning out.
        let fan = tri(q.dx * 3.0 + rnd(q.id, 1)) * 0.5 + tri(q.dy * 3.0 + rnd(q.id, 2)) * 0.5;
        let h = sat(dome * 0.7 + fan * 0.14 + (grit.v[i] - 0.5) * 0.1 + (comb.v[i] - 0.5) * 0.3);
        let t = 0.6 + h * 0.24 + srnd(q.id, 3) * 0.05 + (grit.v[i] - 0.5) * 0.08 + (comb.v[i] - 0.5) * 0.1;
        Px { color: gray(t), rough: 0.98, height: h, ..Px::default() }
    })
}

/// Glazed square tiles in grout.
pub(crate) struct Glaze {
    pub cols: i32,
    pub rows: i32,
    pub seed: u32,
    pub joint: f32,
    pub radius: f32,
    pub depth: f32,
    pub grout: Rgb,
}

pub(crate) fn glazed(c: &Canvas, g: &Glaze, face: impl Fn(&Piece, usize) -> Px + Sync) -> Look {
    let grit = c.grain(g.seed + 1);
    let dirt = c.clouds(9, 4, g.seed + 2);
    let wave = c.clouds(10, 2, g.seed + 3);
    let (w, h) = (1.0 / g.cols as f32, 1.0 / g.rows as f32);
    c.paint(g.depth, 0.8, |i, u, v| {
        let p = bricks(u, v, g.cols, g.rows, 0.0, g.seed);
        let e = rounded(&p, w, h, g.radius) * c.studs - g.joint * 0.5;
        let top = smooth(0.0, 0.02, e);
        let mut t = face(&p, i);
        // Pillowed at the rim, a hair out of true, not quite flat.
        let rim = smooth(0.0, 0.09, e);
        t.height = 0.58 + rim * 0.3 + (wave.v[i] - 0.5) * 0.05 + ((p.x - 0.5) * srnd(p.id, 61) + (p.y - 0.5) * srnd(p.id, 62)) * 0.05 + (t.height - 0.5) * 0.3;
        let bed = Px { color: mul(g.grout, 0.9 + (grit.v[i] - 0.5) * 0.12 - smooth(0.5, 0.8, dirt.v[i]) * 0.2), tint: 0.1, rough: 0.92, height: 0.3 + (grit.v[i] - 0.5) * 0.06, ..Px::default() };
        bed.under(t, top)
    })
}

fn ceramic_tiles(c: &Canvas) -> Look {
    let blot = c.clouds(6, 4, 710);
    let g = Glaze { cols: 4, rows: 4, seed: 711, joint: 0.05, radius: 0.008, depth: 0.04, grout: rgb(0xb9b6b0) };
    glazed(c, &g, |p, i| Px { color: gray(0.93 + srnd(p.id, 1) * 0.02 + (blot.v[i] - 0.5) * 0.02), rough: 0.1 + (blot.v[i] - 0.5) * 0.06, ..Px::default() })
}

fn clay_roof_tiles(c: &Canvas) -> Look {
    let blot = c.clouds(9, 5, 720);
    let fine = c.rough(40, 4, 721);
    let moss = c.clouds(6, 5, 722);
    let (cols, rows) = (8, 4);
    c.paint(0.55, 0.12, |i, u, v| {
        let p = bricks(u, v, cols, rows, 0.0, 723);
        // An S across: a round roll and a flat pan. Lower edge lies on top.
        let x = p.x;
        let roll = if x < 0.56 { let a = (x / 0.56) * 2.0 - 1.0; (1.0 - a * a).max(0.0).sqrt() } else { 0.0 };
        let pan = if x >= 0.56 { let a = ((x - 0.56) / 0.44) * 2.0 - 1.0; 0.04 + 0.26 * a * a * smooth(1.0, 0.86, a.abs()) } else { 0.0 };
        let hollow = if x < 0.56 { mix(0.78, 1.0, roll) } else { mix(0.78, 0.68, smooth(0.0, 0.5, 0.5 - (p.x - 0.78).abs())) };
        let down = p.y + srnd(p.id, 1) * 0.02;
        let lip = smooth(1.0, 0.965, down);
        let h = (roll * 0.6 + pan) * 0.72 + down * 0.26 * lip;
        let shadow = smooth(0.0, 0.1, p.y + 0.02);
        let grime = smooth(0.5, 0.8, moss.v[i]) * smooth(0.5, 0.1, roll);
        let t = (0.72 + srnd(p.id, 2) * 0.07 + (blot.v[i] - 0.5) * 0.14 + (fine.v[i] - 0.5) * 0.12) * mix(0.6, 1.0, shadow) * (1.0 - grime * 0.12) * hollow;
        Px { color: warm(gray(t), 0.03 + srnd(p.id, 3) * 0.05), rough: 0.78 + (fine.v[i] - 0.5) * 0.2, height: sat(h + (fine.v[i] - 0.5) * 0.03), ..Px::default() }
    })
}

fn roof_shingles(c: &Canvas) -> Look {
    let grit = c.grain(730);
    let coarse = c.rough(90, 2, 731);
    let blot = c.clouds(5, 4, 732);
    let wave = c.clouds(16, 3, 733);
    c.paint(0.16, 0.9, |i, u, v| {
        let p = bricks(u, v + (wave.v[i] - 0.5) * 0.004, 6, 10, 0.5, 734);
        // Slots between the tabs, open only at the lower part.
        let slot = smooth(0.03, 0.012, p.x.min(1.0 - p.x)) * smooth(0.12, 0.16, p.y);
        let lip = smooth(1.0, 0.95, p.y + srnd(p.id, 1) * 0.02);
        let shadow = smooth(0.0, 0.13, p.y);
        let two = rnd(p.id, 2);
        let t = (mix(0.56, 0.82, two) + (grit.v[i] - 0.5) * 0.24 + (coarse.v[i] - 0.5) * 0.14 + (blot.v[i] - 0.5) * 0.12) * mix(0.48, 1.0, shadow) * (1.0 - slot * 0.55);
        Px {
            color: warm(gray(t), srnd(p.id, 3) * 0.05 + (grit.v[i] - 0.5) * 0.05),
            rough: 0.94,
            height: sat(0.16 + p.y * 0.52 * lip + rnd(p.id, 4) * 0.08 + (coarse.v[i] - 0.5) * 0.1 + (grit.v[i] - 0.5) * 0.06 - slot * 0.4),
            ..Px::default()
        }
    })
}

/// The pebbled skin of leather: height, and 1 in the folds.
pub(crate) fn hide(c: &Canvas, seed: u32, cells: i32) -> Field {
    let bx = c.clouds(cells as usize, 3, seed);
    let by = c.clouds(cells as usize, 3, seed + 1);
    let a = Cells::new(cells, 0.95, seed + 2);
    let b = Cells::new(cells * 2 + 3, 0.95, seed + 3);
    let k = 0.7 / cells as f32;
    let n = c.n;
    c.field(|u, v| {
        let i = (v * n as f32) as usize * n + (u * n as f32) as usize;
        let (x, y) = (u + (bx.v[i] - 0.5) * k, v + (by.v[i] - 0.5) * k);
        let (qa, ea) = a.border(x, y);
        let eb = b.border(x, y).1;
        smooth(-0.06, 0.3, ea) * mix(0.8, 0.98, rnd(qa.id, 1)) * mix(0.88, 1.0, smooth(0.0, 0.2, eb))
    })
}

fn leather(c: &Canvas) -> Look {
    let skin = hide(c, 740, 58);
    let blot = c.clouds(4, 5, 745);
    let crease = c.ridges(3, 4, 746);
    c.paint(0.022, 0.7, |i, _, _| {
        let fold = smooth(0.8, 0.97, crease.v[i]) * 0.35;
        let h = skin.v[i] - fold;
        let worn = smooth(0.55, 0.85, blot.v[i]);
        Px {
            color: warm(gray(0.72 + h * 0.13 + (blot.v[i] - 0.5) * 0.12 + worn * 0.04), 0.01),
            rough: 0.52 - h * 0.14 + (0.5 - blot.v[i]) * 0.16,
            height: sat(h),
            ..Px::default()
        }
    })
}

fn plaster(c: &Canvas) -> Look {
    // Trowel sweeps, each with a raised edge.
    let mut s = c.strokes();
    for i in 0..(9.0 * c.studs * c.studs) as u32 {
        let h = hash(i as i32, 8, 750);
        let from = 0.35 + rnd(h, 1) * 0.25;
        s.draw(
            &Stroke { u: rnd(h, 2), v: rnd(h, 3), turn: rnd(h, 4), length: mix(0.9, 2.2, rnd(h, 5)) / c.studs, width: mix(0.16, 0.34, rnd(h, 6)) / c.studs, bend: srnd(h, 7) * 0.5, from, to: from + srnd(h, 8) * 0.1, round: -0.06 },
            h | 1,
            |t| (4.0 * t * (1.0 - t)).max(0.0).sqrt(),
        );
    }
    let sweep = Field { n: c.n, v: s.height.clone() }.blur(0.004);
    let blot = c.clouds(4, 5, 751);
    let bump = c.clouds(14, 4, 754);
    let fine = c.rough(50, 3, 752);
    let grit = c.grain(753);
    c.paint(0.07, 0.5, |i, _, _| Px {
        color: warm(gray(0.86 + (blot.v[i] - 0.5) * 0.06 + (sweep.v[i] - 0.5) * 0.05 + (fine.v[i] - 0.5) * 0.03), 0.008),
        rough: 0.86 + (fine.v[i] - 0.5) * 0.14,
        height: 0.1 + sweep.v[i] * 0.7 + (bump.v[i] - 0.5) * 0.24 + (fine.v[i] - 0.5) * 0.07 + (grit.v[i] - 0.5) * 0.03,
        ..Px::default()
    })
}

/// Studded rubber flooring.
fn rubber(c: &Canvas) -> Look {
    let blot = c.clouds(5, 5, 760);
    let fine = c.rough(60, 3, 761);
    let scuff = c.scratches(c.n as u32 / 4, 0.0, 0.5, 0.08, 762);
    c.paint(0.03, 1.0, |i, u, v| {
        let (px, py) = (u * 8.0, v * 8.0);
        let row = py.floor();
        let x = fract(px + if (row as i32).rem_euclid(2) == 1 { 0.5 } else { 0.0 }) - 0.5;
        let y = fract(py) - 0.5;
        let d = (x * x + y * y).sqrt();
        let stud = smooth(0.34, 0.27, d);
        let t = 0.74 + stud * 0.05 + (blot.v[i] - 0.5) * 0.08 + (fine.v[i] - 0.5) * 0.05 + scuff.v[i] * stud * 0.05;
        Px { color: gray(t), rough: 0.62 + (blot.v[i] - 0.5) * 0.18 - stud * 0.06 + scuff.v[i] * 0.1, height: 0.15 + stud * 0.7 + (fine.v[i] - 0.5) * 0.07, ..Px::default() }
    })
}

/// A cut through turf: earth with roots and stones.
fn grass_side(c: &Canvas) -> Look {
    let big = c.clouds(5, 5, 770);
    let fine = c.rough(22, 5, 771);
    let mut roots = c.strokes();
    for i in 0..(5.0 * c.studs * c.studs) as u32 {
        let h = hash(i as i32, 4, 772);
        roots.draw(
            &Stroke { u: rnd(h, 1), v: rnd(h, 2), turn: 0.25 + srnd(h, 3) * 0.12, length: mix(0.3, 1.1, rnd(h, 4)) / c.studs, width: mix(0.008, 0.02, rnd(h, 5)) / c.studs, bend: srnd(h, 6) * 0.5, from: 0.6, to: 0.6, round: 0.2 },
            h | 1,
            |t| 1.0 - t * 0.8,
        );
    }
    let small = Cells::new(16, 1.0, 773);
    c.paint(0.35, 1.0, |i, u, v| {
        let mut p = Px {
            color: ramp(&[(0.1, rgb(0x4e4032)), (0.5, rgb(0x7d6a54)), (0.9, rgb(0xa8947a))], big.v[i] * 0.4 + fine.v[i] * 0.6),
            tint: 0.55,
            rough: 0.95,
            height: 0.2 + big.v[i] * 0.3 + fine.v[i] * 0.3,
            ..Px::default()
        };
        let q = small.at(u + (fine.v[i] - 0.5) * 0.02, v);
        if rnd(q.id, 1) < 0.18 {
            let t = 1.0 - q.near / mix(0.25, 0.45, rnd(q.id, 2));
            let stone = Px { color: gray(0.62 + srnd(q.id, 3) * 0.1 + (fine.v[i] - 0.5) * 0.1), tint: 0.3, rough: 0.75, height: sat(p.height + 0.2 * t.max(0.0)), ..Px::default() };
            p = p.under(stone, smooth(0.0, 0.12, t));
        }
        if roots.id[i] != 0 {
            p = p.under(Px { color: rgb(0xb3a084), tint: 0.4, height: p.height + 0.1, ..p }, 0.75);
        }
        p
    })
}
