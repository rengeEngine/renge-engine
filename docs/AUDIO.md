# Sound in space

Sounds in the 3D scene are placed around the listener with Valve's
[Steam Audio](https://valvesoftware.github.io/steam-audio/). Scripts and
properties are the same as before; what changed is how it sounds:

| | |
|---|---|
| **Direction** | On headphones a sound comes from its side, from behind, from above or below (HRTF). |
| **Walls** | What is between the listener and a sound muffles it, more with every wall, and a sound comes round a corner softly. `AcousticAbsorption` in a part's `CustomPhysicalProperties` says how much. A sound's own part doesn't muffle it, and characters don't either. |
| **Reverb** | `ReverbSoundEffect` and `Audio.AmbientReverb` ring with Steam Audio's reverb from a `DecayTime` of half a second. Shorter ones use the engine's own, which starts sooner. |
| **Rooms** | Optional: a room answers by its shape and surfaces. |

It works for `Sound`s in parts and attachments, the `AudioEmitter` and
`AudioListener` instances (direction only), and [voice chat](CHAT.md) (direction
only).

## Rooms

Turn on `AcousticSimulationEnabled` in `Audio`. Rays from the listener then find
the walls around them ten times a second: a hall echoes, a small room with soft
walls hardly does, and an open field not at all. Surfaces with a low
`AcousticAbsorption` ring the most.

It is off by default, because it changes how a finished game sounds and takes
work on another thread. With it on you may want less `AmbientReverb`.

## Headphones or loudspeakers

What makes a direction audible on headphones colors the sound on loudspeakers.
Players can turn off **3D sound for headphones** in Settings > Audio; sounds are
then panned left and right. Walls, reverb and rooms stay.

## Where it isn't

Valve makes the library for Windows, macOS and Linux on x64. On Linux for ARM, and
wherever the library isn't beside the program, sounds are panned left and right,
one ray looks for a wall, and rooms don't answer.

## Code

- `crates/renge-steam-audio`: the library, loaded when the program starts
  (`ffi.rs` is Valve's interface, `lib.rs` what the engine uses). It is not in the
  repository. The first build takes the one file it needs (15 to 19 MB) out of
  Valve's release, checks its hash and keeps it in `target/steam-audio`. With
  `RENGE_STEAM_AUDIO_LIB=/path/to/libphonon.dylib` it uses that file instead.
  Without a network the build goes on and says so.
- `crates/renge-engine/src/audio_dsp.rs`: one sound's way through effects, walls and
  direction, 256 samples at a time.
- `crates/renge-engine/src/acoustics.rs`: the surfaces near the listener, the way to
  each sound, and rooms.
- `crates/renge-engine/src/audio.rs`: files, the mixer and the device, still with
  [rodio](https://github.com/RustAudio/rodio): Steam Audio has none of these.
- The numbers are in `crates/renge-core/src/mech.rs`, under "Sound in space".

`RENGE_NO_STEAM_AUDIO=1` runs without the library, to compare.
`RENGE_AUDIO_CAPTURE=out.wav` records what a player hears.
