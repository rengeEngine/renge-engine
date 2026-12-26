// Light that bounces (bounce.rs). A cell's place in the buffers is its world
// place modulo the grid's size; "rel" is counted from the grid's first cell.
struct Params {
    grid: array<vec4<f32>, 2>,
    was: array<vec4<f32>, 2>,
    sky: array<vec4<f32>, 6>,
    sun_dir: vec4<f32>,
    sun_light: vec4<f32>,
    range: vec4<u32>,
    count: vec4<u32>,
    out: vec4<f32>,
};
struct Source {
    pos: vec4<f32>,
    color: vec4<f32>,
    dir: vec4<f32>,
    seen: array<vec4<f32>, 2>,
    u: vec4<f32>,
    v: vec4<f32>,
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> bricks: array<vec2<u32>>;
@group(0) @binding(2) var<storage, read> colors: array<u32>;
@group(0) @binding(3) var<storage, read_write> faces: array<u32>;
@group(0) @binding(4) var<storage, read> list: array<u32>;
@group(0) @binding(5) var<storage, read_write> results: array<vec2<u32>>;
@group(0) @binding(6) var<storage, read> sources: array<Source>;
@group(0) @binding(7) var light_was: texture_3d<f32>;
@group(0) @binding(9) var<storage, read_write> rounds: array<u32>;
@group(0) @binding(8) var light_out: texture_storage_3d<rgba16float, write>;

const N: vec3<i32> = vec3<i32>(NX, NY, NZ);
const CELLS: i32 = NX * NY * NZ;
const BRICKS: i32 = CELLS / 64;
const PI: f32 = 3.14159265;

fn axis_of(side: u32) -> vec3<i32> {
    let s = 1 - 2 * i32(side & 1u);
    return select(select(vec3<i32>(0, 0, s), vec3<i32>(0, s, 0), side < 4u), vec3<i32>(s, 0, 0), side < 2u);
}
/// Where the grid's first cell sits in the buffers.
fn start_of(grid: i32) -> vec3<i32> {
    let first = vec3<i32>(p.grid[grid].xyz);
    return ((first % N) + N) % N;
}
fn wrap(grid: i32, rel: vec3<i32>) -> vec3<i32> {
    let w = rel + start_of(grid);
    return select(w, w - N, w >= N);
}
fn rel_of(grid: i32, w: vec3<i32>) -> vec3<i32> {
    let r = w - start_of(grid);
    return select(r, r + N, r < vec3<i32>(0));
}
fn index(grid: i32, w: vec3<i32>) -> i32 {
    return grid * CELLS + (w.y * NZ + w.z) * NX + w.x;
}
fn brick(grid: i32, w: vec3<i32>) -> vec2<u32> {
    let b = w >> vec3<u32>(2u);
    return bricks[grid * BRICKS + (b.y * (NZ / 4) + b.z) * (NX / 4) + b.x];
}
fn has(b: vec2<u32>, w: vec3<i32>) -> bool {
    let i = u32(((w.y & 3) * 4 + (w.z & 3)) * 4 + (w.x & 3));
    return ((select(b.x, b.y, i > 31u) >> (i & 31u)) & 1u) != 0u;
}
fn solid(grid: i32, rel: vec3<i32>) -> bool {
    if (any(rel < vec3<i32>(0)) || any(rel >= N)) { return false; }
    let w = wrap(grid, rel);
    return has(brick(grid, w), w);
}
fn slice(grid: i32, side: u32, y: i32) -> i32 {
    return (grid * 6 + i32(side)) * (NY + 2) + 1 + y;
}

// Colours from 0 up in one word: 9 bits each and a shared exponent.
fn pack_light(c: vec3<f32>) -> u32 {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(65000.0));
    let m = max(max(v.x, v.y), v.z);
    if (m < 1e-5) { return 0u; }
    let e = clamp(i32(floor(log2(m))) + 16, 0, 31);
    let k = vec3<u32>(min(round(v * exp2(f32(24 - e))), vec3<f32>(511.0)));
    return k.x | (k.y << 9u) | (k.z << 18u) | (u32(e) << 27u);
}
fn unpack_light(v: u32) -> vec3<f32> {
    return vec3<f32>(vec3<u32>(v & 511u, (v >> 9u) & 511u, (v >> 18u) & 511u)) * exp2(f32(v >> 27u) - 24.0);
}

/// The light from a clear sky along `d`.
fn sky(d: vec3<f32>) -> vec3<f32> {
    let w = d * d;
    let c = select(p.sky[1].rgb, p.sky[0].rgb, d.x > 0.0) * w.x
        + select(p.sky[3].rgb, p.sky[2].rgb, d.y > 0.0) * w.y
        + select(p.sky[5].rgb, p.sky[4].rgb, d.z > 0.0) * w.z;
    return c * mix(1.0, BELOW, clamp(-d.y * 4.0, 0.0, 1.0));
}

struct Hit {
    wall: bool,
    grid: i32,
    /// The open cell in front of the wall, and the side it faces.
    rel: vec3<i32>,
    side: u32,
};

fn side_against(d: vec3<f32>, axis: i32) -> u32 {
    return u32(axis) * 2u + select(0u, 1u, d[axis] > 0.0);
}

/// Follows a ray from `at` (cells, in `grid`) for `far` studs through empty
/// bricks and cells, into the far grid where it leaves the near one.
fn march(grid_in: i32, at: vec3<f32>, d_in: vec3<f32>, far: f32) -> Hit {
    var hit: Hit;
    hit.wall = false;
    var grid = grid_in;
    // (no direction exactly along an axis: its inverse is asked for)
    let d = select(d_in, select(vec3<f32>(-1e-5), vec3<f32>(1e-5), d_in >= vec3<f32>(0.0)), abs(d_in) < vec3<f32>(1e-5));
    let inv = 1.0 / d;
    let up = d > vec3<f32>(0.0);
    var o = at;
    var left = far;
    loop {
        let size = p.grid[grid].w;
        let start = start_of(grid);
        let most = left / size;
        var t = 0.0;
        var last = -1;
        var cell = vec3<i32>(floor(o));
        for (var i = 0; i < 160; i += 1) {
            if (any(cell < vec3<i32>(0)) || any(cell >= N)) { break; }
            var w = cell + start;
            w = select(w, w - N, w >= N);
            let b = brick(grid, w);
            var lo = cell;
            var edge = 1;
            if (all(b == vec2<u32>(0u))) {
                lo = cell & vec3<i32>(-4);
                edge = 4;
            } else if (has(b, w)) {
                hit.wall = true;
                hit.grid = grid;
                if (last < 0) {
                    let a = abs(d);
                    last = select(select(2, 1, a.y > a.z), 0, a.x > a.y && a.x > a.z);
                }
                hit.side = side_against(d, last);
                hit.rel = cell + axis_of(hit.side);
                return hit;
            }
            let next = (vec3<f32>(select(lo, lo + edge, up)) - o) * inv;
            last = select(select(2, 1, next.y < next.z), 0, next.x < next.y && next.x < next.z);
            t = next[last];
            if (t >= most) { return hit; }
            let q = vec3<i32>(floor(o + d * t));
            cell = clamp(q, lo, lo + edge - 1);
            cell[last] = select(lo[last] - 1, lo[last] + edge, up[last]);
        }
        if (grid == 1 || p.grid[1].x > 1e8) { return hit; }
        // On through the far grid.
        o = (o + d * t + p.grid[0].xyz) * (p.grid[0].w / p.grid[1].w) - p.grid[1].xyz;
        left -= t * size;
        grid = 1;
    }
    return hit;
}

fn falloff(d: f32, r: f32) -> f32 {
    let start = LIGHT_FADE_START * r;
    let x = clamp(d, start, r) - start;
    let t = x / max(r - start, 1e-4);
    let h = min(LAMP_NEAR, LAMP_NEAR_SHARE * r);
    let left = max(1.0 - d / r, 0.0);
    let near = LAMP_NEAR_GAIN * left * left * h * h / (h * h + d * d);
    return (2.0 * t * t * t - 3.0 * t * t + 1.0) * 110.0 / (110.0 + x * x) * (1.0 + near);
}

/// A lamp's light at `world` facing `n`, walls not asked (shaders/scene local_light).
fn lamp_light(l: Source, world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let kind = l.color.w;
    var source = l.pos.xyz;
    if (kind > 1.5) {
        let r = world - source;
        source += l.u.xyz * clamp(dot(r, l.u.xyz), -l.u.w, l.u.w) + l.v.xyz * clamp(dot(r, l.v.xyz), -l.v.w, l.v.w);
    }
    let to = source - world;
    let d = length(to);
    if (d >= l.pos.w) { return vec3<f32>(0.0); }
    let dir = to / max(d, 1e-4);
    var k = falloff(d, l.pos.w) * max(dot(n, dir), 0.0);
    if (kind > 0.5) {
        let c = dot(-dir, l.dir.xyz);
        let cone = clamp((c - l.dir.w) / max(1.0 - l.dir.w, 1e-3), 0.0, 1.0);
        k *= cone * cone;
    }
    return l.color.rgb * k;
}

/// Whether nothing solid is between a cell and a source.
fn open_to(grid: i32, at: vec3<f32>, l: Source) -> bool {
    let g = p.grid[grid];
    let to = l.seen[grid].xyz - (at + g.xyz) * g.w;
    let far = length(to);
    if (far < 1e-3) { return true; }
    return !march(grid, at, to / far, far).wall;
}

struct Item { grid: i32, w: vec3<i32>, turn: u32, any: bool };
fn item(i: u32) -> Item {
    var out: Item;
    out.any = i < p.range.x;
    if (!out.any) { return out; }
    let v = list[i];
    out.w = vec3<i32>(vec3<u32>(v & 255u, (v >> 8u) & 255u, (v >> 16u) & 255u));
    out.grid = i32((v >> 24u) & 1u);
    out.turn = v >> 25u;
    return out;
}

/// The light the walls around a cell give back, one of its sides at a time.
/// Where a lamp just went off (all of them: a sphere around what they reached).
/// The walls there would go on lighting each other for seconds.
fn lamp_out(world: vec3<f32>) -> bool {
    let to = world - p.out.xyz;
    return dot(to, to) < p.out.w * p.out.w;
}

@compute @workgroup_size(6, 8)
fn shade(@builtin(global_invocation_id) id: vec3<u32>) {
    let it = item(id.y);
    let side = id.x;
    if (!it.any) { return; }
    let g = p.grid[it.grid];
    let rel = rel_of(it.grid, it.w);
    let axis = axis_of(side);
    if (!solid(it.grid, rel - axis)) { return; }
    let color = colors[index(it.grid, wrap(it.grid, rel - axis))];
    let root = vec3<f32>(vec3<u32>(color & 255u, (color >> 8u) & 255u, (color >> 16u) & 255u)) / 255.0;
    let own = root * root;
    var out = own * own * NEON;
    if ((color >> 24u) != 255u) {
        let at = vec3<f32>(rel) + 0.5;
        let n = vec3<f32>(axis);
        let world = (at - n * 0.5 + g.xyz) * g.w;
        var light = textureLoad(light_was, vec3<i32>(it.w.x, it.w.z, slice(it.grid, side, it.w.y)), 0).rgb;
        let facing = dot(n, p.sun_dir.xyz);
        if (facing > 0.0 && any(p.sun_light.rgb > vec3<f32>(1e-4)) && !march(it.grid, at, p.sun_dir.xyz, 1e6).wall) {
            light += p.sun_light.rgb * facing;
        }
        for (var i = 0u; i < p.count.x; i += 1u) {
            let to = sources[i].pos.xyz - world;
            let reach = sources[i].pos.w + sources[i].u.w + sources[i].v.w;
            if (dot(to, to) > reach * reach) { continue; }
            let l = sources[i];
            let c = lamp_light(l, world, n);
            if (max(max(c.x, c.y), c.z) > 1e-4 && (l.seen[0].w < 0.5 || open_to(it.grid, at, l))) { light += c; }
        }
        out = min(own * RETURN, max(own, vec3<f32>(MOST))) * light * select(1.0, OUT, lamp_out(world));
    }
    faces[u32(index(it.grid, it.w)) * 6u + side] = pack_light(out);
}

/// Even directions over a sphere, turned a little each time round.
fn ray(i: u32, turn: u32) -> vec3<f32> {
    let y = 1.0 - 2.0 * (f32(i) + (f32(turn) + 0.5) / 8.0) / f32(RAYS);
    let r = sqrt(max(1.0 - y * y, 0.0));
    let a = f32(i) * 2.39996323 + f32(turn * 5u % 8u) * 0.78539816;
    return vec3<f32>(cos(a) * r, y, sin(a) * r);
}

fn put(i: u32, side: u32, v: vec4<f32>) {
    results[i * 6u + side] = vec2<u32>(pack2x16float(v.xy), pack2x16float(v.zw));
}

var<workgroup> rays: array<vec3<f32>, RAYS>;
var<workgroup> glows: array<vec3<f32>, RAYS>;
var<workgroup> glow_more: array<vec3<f32>, RAYS>;
var<workgroup> arrives: array<vec3<f32>, 6>;
var<workgroup> held: array<vec4<f32>, 6>;

fn toward(d: vec3<f32>, side: u32) -> f32 {
    return max(dot(d, vec3<f32>(axis_of(side))), 0.0);
}

/// The light arriving in a cell from six sides: a ray to each invocation.
@compute @workgroup_size(RAYS)
fn trace_cells(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) id: u32) {
    let it = item(group.x);
    let g = p.grid[it.grid];
    let turn = it.turn;
    // (a wall may have come here since the cell was put down to be traced)
    let open = it.any && !solid(it.grid, rel_of(it.grid, it.w));
    let at = vec3<f32>(rel_of(it.grid, it.w)) + 0.5;
    let d = ray(id, turn);
    var c = vec3<f32>(0.0);
    if (open) {
        let hit = march(it.grid, at, d, 1e6);
        if (!hit.wall) {
            c = sky(d);
        } else if (all(hit.rel >= vec3<i32>(0)) && all(hit.rel < N)) {
            c = unpack_light(faces[u32(index(hit.grid, wrap(hit.grid, hit.rel))) * 6u + hit.side]);
        }
    }
    rays[id] = c;
    // Glowing parts too small for the rays to meet reliably. (At most two each.)
    c = vec3<f32>(0.0);
    let world = (at + g.xyz) * g.w;
    for (var i = id; i < p.count.y && open; i += RAYS) {
        let l = sources[p.count.x + i];
        let to = l.pos.xyz - world;
        let d2 = dot(to, to);
        if (d2 > l.pos.w * l.pos.w) { continue; }
        let area = dot(abs(to) * inverseSqrt(max(d2, 1e-6)), l.dir.xyz);
        // (a disc's light: right far off, and no more than its own up close)
        let k = l.color.rgb * (area / (PI * d2 + area));
        if (max(max(k.x, k.y), k.z) > 1e-4 && open_to(it.grid, at, l)) {
            if (i < RAYS) { c = k; } else { glow_more[id] = k; }
        }
    }
    glows[id] = c;
    workgroupBarrier();
    if (id < 6u && open) {
        var sum = vec4<f32>(0.0);
        for (var i = 0u; i < RAYS; i += 1u) {
            let k = toward(ray(i, turn), id);
            sum += vec4<f32>(rays[i], 1.0) * k;
        }
        var now = sum.rgb / sum.w;
        for (var i = 0u; i < p.count.y; i += 1u) {
            let k = toward(normalize(sources[p.count.x + i].pos.xyz - world + 1e-4), id);
            if (i < RAYS) { now += glows[i] * k; } else { now += glow_more[i - RAYS] * k; }
        }
        arrives[id] = now;
        held[id] = textureLoad(light_was, vec3<i32>(it.w.x, it.w.z, slice(it.grid, id, it.w.y)), 0);
    }
    workgroupBarrier();
    if (id > 0u || !it.any) { return; }
    // Each round of rays goes other ways, and counts as much as those before
    // it; a lamp that went on or off starts afresh, so it shows at once. What
    // walls gave each other goes a little less with each round after that:
    // light that keeps going the same way is no noise either, and is followed
    // (most by the eighth time: all ways the rays go have agreed).
    var sums = vec3<f32>(0.0);
    for (var side = 0u; side < 6u; side += 1u) {
        let a = dot(arrives[side], vec3<f32>(1.0));
        let b = dot(held[side].rgb, vec3<f32>(1.0));
        sums += vec3<f32>(a, b, abs(a - b));
    }
    let cell = index(it.grid, it.w);
    let changed = smoothstep(0.2, 0.6, sums.z / (max(sums.x, sums.y) + 0.3));
    let known = open && held[0].a >= 0.5;
    var round = select(0u, min(rounds[cell] & 255u, ROUNDS), known);
    let up = select(0u, 1u, sums.x > sums.y);
    var same = 0u;
    if (known && abs(sums.x - sums.y) > max(sums.x, sums.y) * 0.06 + 0.002) {
        same = select(1u, min((rounds[cell] >> 8u) & 255u, 30u) + 1u, (rounds[cell] >> 16u) == up);
    }
    let follow = 0.6 * smoothstep(3.0, 8.0, f32(same));
    if (changed > 0.5 || same > 4u) { round = min(round, 1u); }
    rounds[cell] = (round + 1u) | same << 8u | up << 16u;
    var blend = max(1.0 / f32(round + 1u), max(changed * 0.5, follow));
    if (lamp_out(world)) { blend = max(blend, 0.7); rounds[cell] = 1u; }
    for (var side = 0u; side < 6u; side += 1u) {
        put(group.x, side, select(vec4<f32>(0.0), vec4<f32>(mix(held[side].rgb, arrives[side], blend), 1.0), open));
    }
}

fn keep(w: vec3<i32>, grid: i32, side: u32, v: vec4<f32>) {
    textureStore(light_out, vec3<i32>(w.x, w.z, slice(grid, side, w.y)), v);
    if (w.y == 0) { textureStore(light_out, vec3<i32>(w.x, w.z, slice(grid, side, NY)), v); }
    if (w.y == NY - 1) { textureStore(light_out, vec3<i32>(w.x, w.z, slice(grid, side, -1)), v); }
}
fn kept(i: u32, side: u32) -> vec4<f32> {
    let v = results[i * 6u + side];
    return vec4<f32>(unpack2x16float(v.x), unpack2x16float(v.y));
}

@compute @workgroup_size(32)
fn store(@builtin(global_invocation_id) id: vec3<u32>) {
    let it = item(id.x);
    if (!it.any) { return; }
    for (var side = 0u; side < 6u; side += 1u) { keep(it.w, it.grid, side, kept(id.x, side)); }
}

/// The open air is filled a block of 4x4x4 cells at a time: the block between
/// eight traced cells.
fn fill_block(i: u32) -> Item {
    var out: Item;
    let n = i32((p.count.z + i) % u32(2 * BRICKS));
    out.any = i < p.count.w;
    out.grid = n / BRICKS;
    let b = n % BRICKS;
    out.w = vec3<i32>(b % (NX / 4), b / (NX * NZ / 16), (b / (NX / 4)) % (NZ / 4)) * 4;
    return out;
}
fn in_block(i: u32) -> vec3<i32> {
    return vec3<i32>(vec3<u32>(i, i >> 4u, i >> 2u) & vec3<u32>(3u));
}

var<workgroup> corners: array<vec4<f32>, 48>;
var<workgroup> walls: atomic<u32>;

/// Light in open air: what the traced cells around it hold.
@compute @workgroup_size(64)
fn fill(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) id: u32) {
    let it = fill_block(group.x);
    // (a grid starts at a multiple of 8 cells: its blocks lie in the bricks)
    let base = rel_of(it.grid, it.w) + LATTICE / 2;
    let on = it.any && p.grid[it.grid].x < 1e8;
    if (on && id < 48u) {
        let k = i32(id / 6u);
        let c = base + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u) * LATTICE;
        if (all(c < N)) {
            let w = wrap(it.grid, c);
            corners[id] = textureLoad(light_was, vec3<i32>(w.x, w.z, slice(it.grid, id % 6u, w.y)), 0);
            if (id % 6u == 0u && any(brick(it.grid, w) != vec2<u32>(0u))) { atomicOr(&walls, 1u); }
        } else {
            corners[id] = vec4<f32>(0.0);
        }
    }
    workgroupBarrier();
    let inside = in_block(id);
    let rel = base + inside;
    let out = group.x * 64u + id;
    let near_wall = atomicLoad(&walls) != 0u;
    var skip = !on || all(inside == vec3<i32>(0)) || any(rel >= N);
    if (near_wall) {
        // (cells beside something solid are traced)
        for (var i = 0; i < 27 && !skip; i += 1) {
            skip = solid(it.grid, rel + vec3<i32>(i % 3, (i / 3) % 3, i / 9) - 1);
        }
    }
    if (skip) {
        put(out, 0u, vec4<f32>(0.0, 0.0, 0.0, -1.0));
        return;
    }
    let part = vec3<f32>(inside) / f32(LATTICE);
    var sum: array<vec4<f32>, 6>;
    for (var i = 0; i < 8; i += 1) {
        let o = vec3<i32>(i & 1, (i >> 1u) & 1, i >> 2u);
        let k = select(vec3<f32>(1.0) - part, part, o == vec3<i32>(1));
        let share = k.x * k.y * k.z;
        if (share <= 0.0) { continue; }
        if (near_wall) {
            let to = vec3<f32>(o * LATTICE - inside);
            let far = length(to);
            if (march(it.grid, vec3<f32>(rel) + 0.5, to / far, far * p.grid[it.grid].w).wall) { continue; }
        }
        for (var side = 0; side < 6; side += 1) { sum[side] += share * corners[i * 6 + side]; }
    }
    for (var side = 0u; side < 6u; side += 1u) {
        let s = sum[side];
        put(out, side, select(vec4<f32>(0.0), vec4<f32>(s.rgb / max(s.a, 1e-4), 1.0), s.a > 1e-3));
    }
}

@compute @workgroup_size(64)
fn store_fill(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) id: u32) {
    let it = fill_block(group.x);
    let out = group.x * 64u + id;
    if (!it.any || kept(out, 0u).a < 0.0) { return; }
    let w = wrap(it.grid, rel_of(it.grid, it.w) + LATTICE / 2 + in_block(id));
    for (var side = 0u; side < 6u; side += 1u) { keep(w, it.grid, side, kept(out, side)); }
}

/// Takes out the light of cells that came into the grid or are solid now.
@compute @workgroup_size(4, 4, 4)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
    let grid = i32(id.y) / NY;
    let w = vec3<i32>(id) - vec3<i32>(0, grid * NY, 0);
    let was = p.was[grid];
    if (was.w == 0.0) { return; }
    let rel = rel_of(grid, w);
    let old = rel + vec3<i32>(p.grid[grid].xyz) - vec3<i32>(was.xyz);
    if (was.w > 1.5 || any(old < vec3<i32>(0)) || any(old >= N) || solid(grid, rel)) {
        for (var side = 0u; side < 6u; side += 1u) {
            keep(w, grid, side, vec4<f32>(0.0));
            faces[u32(index(grid, w)) * 6u + side] = 0u;
        }
    }
}
