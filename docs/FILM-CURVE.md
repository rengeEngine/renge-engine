# The film-like curve

A screen can only get so bright. Without help, a strongly lit orange ball turns
yellow, a face near a lamp turns white, and every coloured light ends in the
same white spot. With `FilmCurve` bright things keep their colour, and only the
very brightest fade a little toward white, as on film.

It is off in every place until you turn it on.

## Turning it on

In the editor, choose **Lighting** in the **Scene** list. In the Inspector, under
**Exposure**, tick **FilmCurve**. The view shows it at once, and it is saved with the
place. From a script:

```lua
local Lighting = game:GetService("Lighting")

Lighting.FilmCurve = true
```

## Good to know

- Dark and ordinary brightnesses stay as they are. A place in daylight looks almost the same with it and without.
- The biggest change is in lamps, Neon and what stands close to a light. A warm lamp that looked white shows its warm
  colour. If you want it white, give it a whiter colour.
- It goes well with [exposure that adapts](EXPOSURE.md): when a dark room is brightened, its lamps don't burn out.
- It is the same on every graphics preset and costs next to nothing.
- A `ColorGradingEffect` set to Retro has its own look and wins over it.
- Buttons, menus and ViewportFrames don't change, nor do signs that are always on top.

## How it works

The usual curve takes red, green and blue one by one, so in bright light all
three end up at their limit. This one takes the strongest through the curve and gives
the other two their share of it. The code is `film` in
`crates/renge-render/src/postfx.wgsl`, the numbers are the `FILM_` ones in
`crates/renge-core/src/mech.rs`, and `checks/renderer/film.luau` is a place to
try it in.
