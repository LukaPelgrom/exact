<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Bake an Aseprite animation

Export a PNG and a JSON array with distinct frame filenames, tags, and any gameplay slices. Use unrotated atlas rectangles. Trimming and merged duplicates are supported. Two cels can occupy the same pixels and still have different frame indices and gameplay data. [Aseprite export options](https://www.aseprite.org/docs/cli/)

To export a file's body layer from the command line, run:

```sh
aseprite -b --layer "body" hero.aseprite --trim --sheet-pack --list-tags --list-slices \
  --filename-format "{frame}" --format json-array --sheet body.png --data body.json
```

`--filename-format "{frame}"` names each frame by its number, so every layer you export this way has the same frame names.

Declare each PNG as a picture in the game. Put this line in `assets/art/body.png.import`. The quoted export path starts at `assets/`.

```text
aseprite "art/body.json" timeline "hero"
```

For an outfit, put `aseprite "art/coat.json" timeline "hero"` in `assets/art/coat.png.import`. Export the same frame filenames, durations, original canvas sizes, pivots and tags for both layers. Each PNG can pack and trim its pixels differently. A frame named `idle` is also available as the rectangle `art/body.png#idle`.

A tag named `tuck` produces the simulation clip `hero/tuck` in `Baked::clips`. The directory bake writes the canonical clip list to `model-clips`. Sample the clip at a simulation tick. Read `frame` as an `i32` for the zero-based export index, or read `cell` as an `i32` for the catalogue frame to draw on any layer. Forward, reverse and both ping-pong directions use the durations of the cels they visit. At 120 Hz, cels lasting 45, 45 and 90 milliseconds start at ticks 0, 5 and 11. The clip ends at tick 22. If two boundaries round to the same tick, the bake reports the tag and cel.

This reads the picture to draw and how far the character is off the ground, `tick` ticks after the clip starts:

```rust
use exact_game_clips::{sample, Clip};

pub fn pose(clip: &Clip, tick: u32) -> (i32, f32) {
    let now = sample(clip, tick, 0.0);
    let cell = now.get::<i32>("cell").expect("every baked tag has a cell");
    let lift = now.get::<f32>("lift").unwrap_or(0.0);
    (cell, lift)
}
```

## Pivots and gameplay slices

All slice coordinates start at the top left of the original canvas, with positive Y downward. A slice key holds until its next key. [Aseprite slices](https://www.aseprite.org/docs/slices/)

- A `pivot` slice adds its pivot offset to its bounds origin. The default is the bottom center of the original canvas. The bake subtracts each layer's trim offset to obtain its catalogue pivot.
- A `hitbox` slice publishes `hitbox-x` and `hitbox-y` relative to the pivot, and `hitbox-width` and `hitbox-height` in source pixels.
- A `lift` slice publishes the distance in pixels from its top edge down to the pivot. Positive `lift` means the top edge is above the pivot.

Read the gameplay channels as `f32` values at the same tick as the frame. One layer can supply the hitbox or lift for a whole outfit. If multiple layers supply it, they must agree at every cel. Before the first key its value is zero. Omit a gameplay slice from every layer to leave its channels out of the clip.

## Fix a refused export

The bake stops at an export it cannot use, and names the frame, tag or slice.

| Message | Fix |
| --- | --- |
| `export the sheet without rotated cels` | Turn off rotation in the exporter |
| `zero duration` | Give the frame at least one millisecond |
| `empty or duplicate filename` | Name each frame differently, for example with `--filename-format` |
| `exported sheet size differs from the PNG` | Export the PNG and the JSON together |
| `invalid name or frame range` | Give each tag a non-empty unique name without a `/`, and a valid frame range |
| `boundary at tick … must follow …` | Lengthen a cel that rounds to no ticks at the game's rate, or keep the whole clip within 65,535 ticks |
| `invalid or duplicate frame`, `duplicate slice` | Keep one slice of each name, with at most one key per frame and each frame index within the exported frames |
| `duplicate Aseprite export` | Write one `aseprite` line for each picture |
| `layers have different frame counts`, `layers must share names…` | Export every outfit layer with the same frames, names, durations, canvas sizes and pivots |
| `layers have different playback ranges or directions` | Keep tag names, ranges and directions identical across every outfit layer |
| `layers disagree on hitbox`, `layers disagree on lift` | Supply a gameplay slice on one layer, or match its values across every layer that sets it |
