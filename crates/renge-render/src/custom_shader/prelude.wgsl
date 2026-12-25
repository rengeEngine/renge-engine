// What every shader can use (docs/SHADERS.md). Colors are 0..1 as in Color3.

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;

// Seconds since the game started drawing.
var<private> TIME: f32;
// Width and height of the picture in pixels.
var<private> SCREEN_SIZE: vec2<f32>;
var<private> CAMERA_POSITION: vec3<f32>;
// Towards the sun (or the moon at night), one stud long.
var<private> SUN_DIRECTION: vec3<f32>;

struct VertexInput {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    size: vec3<f32>,
    world_position: vec3<f32>,
};

struct SurfaceInput {
    uv: vec2<f32>,
    studs: vec2<f32>,
    position: vec3<f32>,
    world_position: vec3<f32>,
    size: vec3<f32>,
    normal: vec3<f32>,
    view: vec3<f32>,
    distance: f32,
    screen_uv: vec2<f32>,
    color: vec3<f32>,
    alpha: f32,
    roughness: f32,
    metalness: f32,
};

struct Surface {
    color: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    metalness: f32,
    emission: vec3<f32>,
    alpha: f32,
};

struct ScreenInput {
    uv: vec2<f32>,
    pixel: vec2<f32>,
    size: vec2<f32>,
    color: vec4<f32>,
    distance: f32,
};

// The part as it looks without a shader.
fn part_surface(in: SurfaceInput) -> Surface {
    return Surface(in.color, in.normal, in.roughness, in.metalness, vec3<f32>(0.0), in.alpha);
}

// 0 where a surface faces you, 1 at its edge; a higher power is a thinner edge.
fn fresnel(normal: vec3<f32>, view: vec3<f32>, power: f32) -> f32 {
    return pow(1.0 - saturate(dot(normalize(normal), normalize(view))), max(power, 0.01));
}

fn remap(x: f32, from_low: f32, from_high: f32, to_low: f32, to_high: f32) -> f32 {
    return to_low + (x - from_low) * (to_high - to_low) / (from_high - from_low);
}

// p turned by `angle` radians.
fn rotate(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let s = sin(angle);
    let c = cos(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    let k = abs(fract(hsv.xxx + vec3<f32>(1.0, 0.6666667, 0.3333333)) * 6.0 - 3.0);
    return hsv.z * mix(vec3<f32>(1.0), saturate(k - 1.0), hsv.y);
}

fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let high = max(c.r, max(c.g, c.b));
    let span = high - min(c.r, min(c.g, c.b));
    var h = 0.0;
    if (span > 0.0) {
        if (high == c.r) {
            h = (c.g - c.b) / span;
        } else if (high == c.g) {
            h = 2.0 + (c.b - c.r) / span;
        } else {
            h = 4.0 + (c.r - c.g) / span;
        }
    }
    return vec3<f32>(fract(h / 6.0), select(0.0, span / high, high > 0.0), high);
}

// 0..1, as if by chance, always the same for the same p.
fn random(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn random3(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

// Smooth noise, 0..1, about one bump per unit.
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let low = mix(random(i), random(i + vec2<f32>(1.0, 0.0)), u.x);
    let high = mix(random(i + vec2<f32>(0.0, 1.0)), random(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(low, high, u.y);
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(random3(i), random3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(random3(i + vec3<f32>(0.0, 1.0, 0.0)), random3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(random3(i + vec3<f32>(0.0, 0.0, 1.0)), random3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(random3(i + vec3<f32>(0.0, 1.0, 1.0)), random3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// Four sizes of noise added up (clouds, fire, stone), 0..1.
fn fbm(p: vec2<f32>) -> f32 {
    let q = p + vec2<f32>(17.3, 9.1);
    return noise(p) * 0.5333 + noise(q * 2.03) * 0.2667 + noise(q * 4.11) * 0.1333 + noise(q * 8.23) * 0.0667;
}

fn fbm3(p: vec3<f32>) -> f32 {
    let q = p + vec3<f32>(17.3, 9.1, 4.7);
    return noise3(p) * 0.5333 + noise3(q * 2.03) * 0.2667 + noise3(q * 4.11) * 0.1333 + noise3(q * 8.23) * 0.0667;
}
