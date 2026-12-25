# What "correct" means

Renge Engine started out by copying another editor closely, and for a long time that
editor was the judge: a picture, a number or a menu was right when it was the same.
**It no longer is.** Renge Engine is its own engine, for making games that run on their
own. Nothing has to match anything else, and nobody should spend time on matching.

This is what to judge a change by instead, most important first.

1. **Games keep working.** A place that opened, played and saved before still does,
   with its scripts unchanged. A script gets what [SERVICES.md](SERVICES.md) and the
   other guides promise. If something has to break, the change says so and opens the old
   way too, as `file_types.rs` does for old files.
2. **It feels right to play.** Movement is judged by [MOVEMENT.md](MOVEMENT.md) and by
   playing: quick to answer, the same at any frame rate, and the same for the host and
   the guests.
3. **It looks right.** The picture is judged by "The look" in
   [RENDERER-PLAN.md](RENDERER-PLAN.md) and the scenes in
   [checks/renderer](../checks/renderer/README.md), looked at before and after: rooms lit
   by their lamps, dark but readable corners, materials you can tell apart, no
   shimmer. Every preset shows the same scene.
4. **It is fast.** Each preset reaches the frames a second in the plan, and what is off
   costs nothing.
5. **The editor is easy to use.** Someone new finds things, sees what a button does and
   can undo it. Its layouts are its own ([EDITOR-UI.md](EDITOR-UI.md)).

## Tests

A test says what the engine does and has to keep doing. It is there for one of three
reasons:

| It holds | For example | When it fails |
|---|---|---|
| **A promise** to games or players | JSON text, saved files, joints, who may see what | fix the code |
| **A rule** that is always true | nothing leaks through a wall, a frame takes the same path on every setting, undo brings back what was there | fix the code |
| **A choice** we made: a number, a color, a size | how far a torch reaches, the height of a row | if the new value is better, change the test with it, and say why |

- Name a test after what holds (`turning_stops_at_the_goal`), not after where the
  number came from.
- Test choices loosely, within what someone would notice. An exact number is for exact
  things: file formats, protocols, sums.
- Don't add a test that needs a recording of another program.

Many numbers came from measuring that other editor, and comments still say so
("Studio does …", "[verified: …]"). Read them as where a number came from, never as a reason to
keep it. Take them out when you change the code they are about.

## When you're not sure

Ask which of the five points gets better for someone making or playing a game. If the
answer is only "it's closer to the original", leave it.
