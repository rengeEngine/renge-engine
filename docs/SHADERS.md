# Your own shaders

A **Shader** draws a part, a material or the whole picture with code of your
own. The code is [WGSL](https://www.w3.org/TR/WGSL/). You write small
functions; lighting, shadows, fog and the rest stay the engine's.

## A first shader

Select a part, then **Model > Shader > New part shader** (or right-click the
part in the Scene panel: **Insert > Shader**). Double-click the Shader to open its
code and put this in:

```wgsl
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    s.emission = params.Color * (0.5 + 0.5 * sin(TIME * 3.0));
    return s;
}
```

The part glows in the shader's `Color` attribute, on and off. Edits show in the
viewport as you type. A mistake is underlined and told in the Output with its
line; meanwhile the last version that worked is drawn, or the plain part.

## Where it goes

| Parent | What it draws | Function |
| --- | --- | --- |
| A part, MeshPart or union | that part | `surface`, `vertex` |
| A MaterialVariant | every part with that variant | `surface`, `vertex` |
| Lighting or the Camera | the whole picture | `screen` |

A part's own Shader goes before its variant's. A part uses one Shader, the
first that is Enabled. Over the picture up to 8 run one after another, in the
order they are in Lighting, after the built-in effects.

## Functions

**`fn surface(in: SurfaceInput) -> Surface`** says what each pixel is made of.
Start from `part_surface(in)`, the part as it is, and change what you like:

- `color`, `emission` (light of its own), `normal` (in the world)
- `roughness` and `metalness`, 0 to 1
- `alpha`: set it below 1 and the part is see-through. `discard;` leaves the
  pixel out and keeps the part solid; its shadow gets the hole too.

**`fn vertex(in: VertexInput) -> vec3f`** moves the part's points. Give back
where `in.position` should be. Normals and shadows follow. A point can move
8 studs plus half the part's diagonal, and collisions stay where they were.
Moving along `in.normal` pulls hard edges apart, since each face has its own;
`normalize(in.position)` keeps them together.

**`fn screen(in: ScreenInput) -> vec4f`** gives a pixel of the picture. Its fourth
number says how much of it covers what was there: 1 for all.

| Input | In | What it is |
| --- | --- | --- |
| `uv` | all | position on the face or picture, 0 to 1 |
| `studs` | surface | position on the face in studs |
| `position` | surface, vertex | position in the part, in studs from its middle |
| `world_position` | surface, vertex | position in the world |
| `size` | all | the part's size; for `screen`, the picture's in pixels |
| `normal` | surface, vertex | which way the face points |
| `view` | surface | towards the camera |
| `distance` | surface, screen | studs from the camera |
| `screen_uv` | surface | position on the screen, 0 to 1 |
| `color`, `alpha`, `roughness`, `metalness` | surface | the part's own, with its material |
| `color` | screen | the picture so far |
| `pixel` | screen | position in pixels |

Everywhere there are `TIME` (seconds), `SCREEN_SIZE`, `CAMERA_POSITION`,
`SUN_DIRECTION`, `PI`, `TAU` and these:

- `noise(p)`, `noise3(p)`, `fbm(p)`, `fbm3(p)`, `random(p)`, `random3(p)`: 0 to 1
- `hsv_to_rgb(c)`, `rgb_to_hsv(c)`, `luminance(c)`
- `fresnel(normal, view, power)`, `remap(x, a, b, c, d)`, `rotate(p, angle)`
- `sunlight(world_position)` in `surface`: 0 in shadow, 1 in the sun
- `scene_color(uv)`, `scene_distance(uv)`, `scene_position(uv)` in `screen`

Colors are 0 to 1, as in Color3.

With Upscaling on, the scene is drawn smaller than it is shown: in `surface`
and `vertex` `SCREEN_SIZE` is the size it is drawn at, in `screen` the size
shown. `texture1(uv)` and the others stay as sharp by themselves;
`texture1_level` reads the level you ask for.

## Parameters

An attribute on the Shader is `params.Name` in the code. Numbers are `f32`,
booleans `bool`, Vector2 `vec2f`, Vector3 and Color3 `vec3f`. Change them in
the Inspector or from a script, as often as you like:

```lua
local shader = world.Portal.Hologram
shader:SetAttribute("Speed", 3)
shader.Enabled = false
```

Only a new attribute, or one of another type, compiles the code again. Scripts can
also make Shaders with `Instance.new("Shader")` and set `Source`. Everyone in the
game sees what the server changes.

## Pictures

Put the address of an imported picture in `Texture1` to `Texture4` and read it
with `texture1(uv)` to `texture4(uv)`, a `vec4f`. The picture repeats. In
`vertex` and in loops, use `texture1_level(uv, 0.0)`. An empty one is white.

## Limits

- 64 KB of code, 32 attributes, 4 pictures of up to 2048 pixels.
- 64 different shaders at once. Shaders with the same code count as one, and
  parts whose Shaders have the same values too are drawn together. Up to 255
  sets of values.
- All loops together take 2048 turns for one pixel or point, then stop; fewer
  when each turn does a lot. Code that would take too long is refused, and so is
  a loop that never ends.
- No bindings, entry points, `override`s, pointers into the engine or
  compute shaders. Names starting with `rg_` are the engine's.
- Some old graphics cards have room for fewer pictures in a part's shader; the
  Output says so.
- ViewportFrames, reflections and decals on the part are drawn without the shader.
- A Glass part with a shader is plain see-through: it doesn't bend what's behind it.
- If the graphics driver stops while a new shader is drawn, or the program is
  cut off three times in a shader's first seconds, that shader stays off the next
  time. Change its code, or turn `Enabled` off and on, to try again.

A sample with every template is in `examples/shaders.renge`.
