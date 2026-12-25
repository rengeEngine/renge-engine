//! The layouts: which stone, brick, board or thread a place of the tile is on,
//! and how far it is from the edge. All of them wrap.

use crate::math::*;

/// One piece of a layout.
#[derive(Clone, Copy, Default)]
pub struct Piece {
    /// A number of its own.
    pub id: u32,
    /// Where on the piece, 0 to 1 along and across.
    pub x: f32,
    pub y: f32,
    /// Distance to its edge, in tiles.
    pub edge: f32,
}

/// Courses of bricks (or boards, tiles, shingles): `cols` to a row, each row
/// moved on by `shift` of a brick. `shift * rows` must be a whole number.
pub fn bricks(u: f32, v: f32, cols: i32, rows: i32, shift: f32, seed: u32) -> Piece {
    let ry = fract(v) * rows as f32;
    let row = (ry.floor() as i32).clamp(0, rows - 1);
    let rx = fract(u + shift * row as f32 / cols as f32) * cols as f32;
    let col = (rx.floor() as i32).clamp(0, cols - 1);
    let (x, y) = (rx - col as f32, ry - row as f32);
    let edge = (x.min(1.0 - x) / cols as f32).min(y.min(1.0 - y) / rows as f32);
    Piece { id: hash(col, row, seed), x, y, edge }
}

/// Rows of boards of uneven length: every row has `cols` joints, moved about.
pub fn boards(u: f32, v: f32, cols: i32, rows: i32, uneven: f32, seed: u32) -> Piece {
    let ry = fract(v) * rows as f32;
    let row = (ry.floor() as i32).clamp(0, rows - 1);
    let y = ry - row as f32;
    let start = rnd(hash(row, 0, seed), 1);
    let rx = fract(u + start) * cols as f32;
    let col = rx.floor() as i32;
    let joint = |c: i32| c as f32 + srnd(hash(c.rem_euclid(cols), row, seed), 2) * 0.5 * uneven;
    let mut c = col;
    if rx < joint(c) {
        c -= 1;
    } else if rx >= joint(c + 1) {
        c += 1;
    }
    let (a, b) = (joint(c), joint(c + 1));
    let x = (rx - a) / (b - a);
    let edge = ((rx - a).min(b - rx) / cols as f32).min(y.min(1.0 - y) / rows as f32);
    Piece { id: hash(c.rem_euclid(cols), row, seed ^ 0x77), x, y, edge }
}

/// Distance to the edge of a piece `w` by `h` tiles with rounded corners.
pub fn rounded(p: &Piece, w: f32, h: f32, radius: f32) -> f32 {
    let dx = (p.x - 0.5).abs() * w - w * 0.5 + radius;
    let dy = (p.y - 0.5).abs() * h - h * 0.5 + radius;
    let (ox, oy) = (dx.max(0.0), dy.max(0.0));
    radius - (ox * ox + oy * oy).sqrt() - dx.max(dy).min(0.0)
}

/// Stones or flakes scattered over `cells` by `cells` squares.
pub struct Cells {
    pub x: i32,
    pub y: i32,
    /// How far each square's point is from its middle, and its number.
    points: Vec<(f32, f32, u32)>,
}

#[derive(Clone, Copy)]
pub struct Cell {
    pub id: u32,
    /// Distance to its middle and to the next one's, in cells.
    pub near: f32,
    pub next: f32,
    /// From its middle to here, in cells.
    pub dx: f32,
    pub dy: f32,
}

impl Cells {
    /// `jitter`: 0 a plain grid, 1 anywhere.
    pub fn new(cells: i32, jitter: f32, seed: u32) -> Self {
        Self::wide(cells, cells, jitter, seed)
    }

    /// `x` by `y` of them.
    pub fn wide(x: i32, y: i32, jitter: f32, seed: u32) -> Self {
        let point = |i: i32| {
            let id = hash(i % x, i / x, seed);
            (srnd(id, 11) * 0.5 * jitter, srnd(id, 12) * 0.5 * jitter, id)
        };
        Cells { x, y, points: (0..x * y).map(point).collect() }
    }

    fn point(&self, x: i32, y: i32) -> (f32, f32, u32) {
        let (dx, dy, id) = self.points[(y.rem_euclid(self.y) * self.x + x.rem_euclid(self.x)) as usize];
        (x as f32 + 0.5 + dx, y as f32 + 0.5 + dy, id)
    }

    pub fn at(&self, u: f32, v: f32) -> Cell {
        let (px, py) = (u * self.x as f32, v * self.y as f32);
        let (cx, cy) = (px.floor() as i32, py.floor() as i32);
        let mut c = Cell { id: 0, near: 9.0, next: 9.0, dx: 0.0, dy: 0.0 };
        for y in cy - 1..=cy + 1 {
            for x in cx - 1..=cx + 1 {
                let (qx, qy, id) = self.point(x, y);
                let (dx, dy) = (px - qx, py - qy);
                let d = dx * dx + dy * dy;
                if d < c.near {
                    c.next = c.near;
                    c = Cell { id, near: d, next: c.next, dx, dy };
                } else if d < c.next {
                    c.next = d;
                }
            }
        }
        c.near = c.near.sqrt();
        c.next = c.next.sqrt();
        c
    }

    /// The cell here and the distance to its border, in cells.
    pub fn border(&self, u: f32, v: f32) -> (Cell, f32) {
        let c = self.at(u, v);
        let (px, py) = (u * self.x as f32, v * self.y as f32);
        let (mx, my) = (px - c.dx, py - c.dy);
        let (cx, cy) = (mx.floor() as i32, my.floor() as i32);
        let mut edge = 9.0f32;
        for y in cy - 2..=cy + 2 {
            for x in cx - 2..=cx + 2 {
                let (qx, qy, _) = self.point(x, y);
                let (ax, ay) = (qx - mx, qy - my);
                let len = ax * ax + ay * ay;
                if len > 1e-6 {
                    // To the line halfway between the two middles.
                    let to = (len * 0.5 - (c.dx * ax + c.dy * ay)) / len.sqrt();
                    edge = edge.min(to);
                }
            }
        }
        (c, edge.max(0.0))
    }
}

/// Six-sided tiles, `cols` across. They only wrap when `rows` rows fit the
/// height, which stretches them by a hair.
pub fn hexagons(u: f32, v: f32, cols: i32, rows: i32, seed: u32) -> Piece {
    // Two grids of rectangles; the nearer middle is the tile.
    let (w, h) = (1.0 / cols as f32, 1.0 / rows as f32);
    let (u, v) = (fract(u), fract(v));
    let mut best = (9.0f32, 0i32, 0i32, 0.0, 0.0);
    let row = (v / h).floor() as i32;
    for r in row - 1..=row + 1 {
        let off = if r.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
        let c = (u / w - off).floor() as i32;
        for c in c - 1..=c + 1 {
            let dx = u - (c as f32 + 0.5 + off) * w;
            let dy = (v - (r as f32 + 0.5) * h) * (w * 0.866_025) / h;
            let d = dx * dx + dy * dy;
            if d < best.0 {
                best = (d, c.rem_euclid(cols), r.rem_euclid(rows), dx, dy);
            }
        }
    }
    let (_, c, r, dx, dy) = best;
    let side = dx.abs().max(dx.abs() * 0.5 + dy.abs() * 0.866_025);
    Piece { id: hash(c, r, seed), x: dx / w + 0.5, y: dy / w + 0.5, edge: w * 0.5 - side }
}

/// Herringbone: blocks `long` times as long as wide, at 45 degrees. `turns`
/// is how many zigzags fit the tile.
pub fn herringbone(u: f32, v: f32, long: i32, turns: i32, seed: u32) -> (Piece, bool) {
    let k = (long * turns) as f32;
    let (p, q) = ((u + v) * k, (v - u) * k);
    let (cx, cy) = (p.floor() as i32, q.floor() as i32);
    let (fx, fy) = (p - cx as f32, q - cy as f32);
    let d = (cx - cy).rem_euclid(2 * long);
    let flat = d < long;
    let (x, y, ox, oy) = if flat {
        ((d as f32 + fx) / long as f32, fy, cx - d, cy)
    } else {
        let along = 2 * long - 1 - d;
        ((along as f32 + fy) / long as f32, fx, cx, cy - along)
    };
    // The same block seen a tile further along is the same block.
    let m = 2 * long * turns;
    let (a, b) = ((ox - oy).rem_euclid(m), (ox + oy).rem_euclid(m));
    let wide = 1.0 / (k * std::f32::consts::SQRT_2);
    let edge = (x.min(1.0 - x) * long as f32).min(y.min(1.0 - y)) * wide;
    (Piece { id: hash(a, b, seed ^ flat as u32), x, y, edge }, flat)
}

/// Plain cloth: threads across and along, one over the other in turn.
pub struct Weave {
    /// The thread on top runs across (along `u`).
    pub across: bool,
    pub id: u32,
    /// 0 at its edge, 1 on its back.
    pub round: f32,
    /// 0 where it dives under, 1 on top of the crossing.
    pub over: f32,
    /// Along and across the thread, in threads.
    pub along: f32,
    pub side: f32,
}

/// `step` 1 is plain cloth, 2 or more a twill with diagonal ribs `step`
/// threads long.
pub fn weave(u: f32, v: f32, threads: i32, step: i32, seed: u32) -> Weave {
    let (px, py) = (fract(u) * threads as f32, fract(v) * threads as f32);
    let (cx, cy) = (px.floor() as i32, py.floor() as i32);
    let (fx, fy) = (px - cx as f32, py - cy as f32);
    let m = 2 * step;
    let k = (cx + cy).rem_euclid(m);
    let across = k < step;
    // How far along the stretch that lies on top.
    let (along, side, id) = if across {
        ((k as f32 + fx) / step as f32, fy, hash(-1, cy.rem_euclid(threads), seed))
    } else {
        (((k - step) as f32 + fy) / step as f32, fx, hash(cx.rem_euclid(threads), -1, seed))
    };
    let s = side * 2.0 - 1.0;
    let a = along * 2.0 - 1.0;
    Weave {
        across,
        id,
        round: (1.0 - s * s).max(0.0).sqrt(),
        over: (1.0 - a * a * a * a).max(0.0),
        along: if across { px } else { py },
        side,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every layout is the same a tile further, and its edges are where the
    /// piece changes.
    #[test]
    fn layouts_wrap() {
        for i in 0..400 {
            let (u, v) = (rnd(i, 1), rnd(i, 2));
            for f in [
                (&|u, v| bricks(u, v, 5, 16, 0.5, 1)) as &dyn Fn(f32, f32) -> Piece,
                &|u, v| boards(u, v, 3, 8, 0.6, 1),
                &|u, v| hexagons(u, v, 8, 8, 1),
                &|u, v| herringbone(u, v, 4, 2, 1).0,
                &|u, v| {
                    let (c, edge) = Cells::new(7, 0.9, 1).border(u, v);
                    Piece { id: c.id, edge, x: 0.0, y: 0.0 }
                },
            ] {
                let a = f(u, v);
                assert!(a.edge >= -1e-4 && a.edge < 1.0);
                for (du, dv) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 1.0)] {
                    let b = f(u + du, v + dv);
                    assert!(a.id == b.id || a.edge < 1e-3, "{i} {} {}", a.edge, b.edge);
                    assert!((a.edge - b.edge).abs() < 1e-3);
                }
            }
        }
    }
}
