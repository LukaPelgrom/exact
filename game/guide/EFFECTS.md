<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Game effects reference

`exact-game-fx` describes 2D particle effects as constants, and `Sprites` in
`exact-game-2d` draws them. To add your first effect to a game, start with
[Particles](../GUIDE.md#particles). This page lists every setting, the refusals
and the bytes that reach the shader.

3D particles are separate. For those, use `Particles3D` and `Emitter3D` from
`exact-game-3d`.

## Declare effects

`effects!` gives each effect a handle and collects all of them in `EFFECTS`:

```rust
use exact_game_fx::{effects, Effect};

const HZ: u32 = 60;

effects! { hz: HZ;
    pub SPARKS = Effect::burst(24).life(36).speed(2.0, 5.0).spread(3.0)
        .gravity([0.0, -4.0, 0.0]).size(0.18, 0.0)
        .colour([255, 205, 75, 255], [255, 100, 25, 0]).additive();
    pub EMBERS = Effect::rate(72.0).life(90).sphere(1.0).size(0.1, 0.0);
}
```

With `hz`, the compiler checks every effect and packs its bytes, so an invalid
one is a build error that says how to fix it. The rate must match the one you
install with. Without `hz`, the same checks run when you install the effects.

Register `exact_game_fx::list()` in the game and install the effects on its
sprites with `Sprites::new(atlas).particles_with(EFFECTS, options)`.
`ParticleOptions` holds three limits:

| Field | Default | Meaning |
| --- | --- | --- |
| `hz` | 60 | The game's tick rate |
| `slots` | 16,384 | Particles that all live effects may use together |
| `ring_entries` | 65,536 | History for streams whose density changes. Use 0 if none do |

## Effect settings

Start with `Effect::burst(count)` for particles that appear together, or
`Effect::rate(per_second)` for a stream. Then chain any of these:

| Setting | Meaning | Default |
| --- | --- | --- |
| `life(ticks)`, `life_ticks(ticks)` | How long a particle lives. `life_ticks` takes a fraction | 60 |
| `jitter(ticks)` | Extra life, chosen for each particle | 0 |
| `speed(low, high)` | Starting speed in units per second | 0 |
| `spread(radians)` | The angle particles leave within, 0 to π | 0 |
| `gravity([x, y, z])` | Acceleration in units per second squared | 0 |
| `drag(amount)` | Slows particles over time | 0 |
| `size(from, to)`, `size_curve(curve)` | Size over life | 1, linear |
| `colour(from, to)`, `colour_curve(curve)` | RGBA colour over life | White, linear |
| `spin(radians)` | Turn per second | 0 |
| `stretch(amount)` | Lengthens a particle along its motion | 0 |
| `sphere(r)`, `cone(r, height)`, `box_shape(half)` | Where particles start | A point |
| `picture(cell, frames)` | Plays atlas cells over life | A soft dot |
| `additive()` | Adds light instead of covering | Off |
| `frames(&'static [Frame])` | Plays named regions or pictures over life (returns `FramedEffect`, so call it last) | |

In 2D, a sphere is a disc, a cone is a wedge and a box is flat. Curves are
`Linear`, `EaseIn`, `EaseOut`, `EaseInOut` and `Step`.

The crate also defines `Effect::world()`, which leaves particles behind when
their owner moves, and `TrailEffect` with the `Trail` look. `Sprites` refuses an
effect in world space and does not draw trails.

## Emit from a look

An owner emits through a look in `present`. Read the cause from the saved
world, so a replay or a restored save draws the same particles:

```rust
use exact_game_core::Tick;
use exact_game_fx::{Emit, Id};

fn bell_sparks(sparks: Id, rang_at: Tick) -> Emit {
    Emit::burst(sparks).at(rang_at).layer(5)
}

fn embers(embers: Id, fuel: f32) -> Emit {
    Emit::stream(embers).density(fuel)
}
```

| Setting | Meaning | Default |
| --- | --- | --- |
| `at(tick)` | When a burst happens | Tick 0 |
| `since(tick)`, `until(tick)` | When a stream starts, and the tick it stops before | Tick 0, no end |
| `phase(byte)` | An offset within the tick, in 256ths | 0 |
| `density(amount)` | The share of particles to draw, 0 to 1 | 1 |
| `extent(scale)` | Scales the starting shape | 1 |
| `scale(scale)` | Scales particle size | 1 |
| `tint(rgba)` | Multiplies the colour | White |
| `seed(number)` | Fixes the random choices | From the owner and the start |
| `layer(n)`, `key(n)`, `order_y()` | Drawing order, as for a sprite | 0, 0, off |

A particle keeps the density of the tick it was born on. When live effects need
more slots than the budget, whole owners are left out and named, never part of
an effect.

## Refusals

| Code | Cause |
| --- | --- |
| `FX00` | The tick rate is zero, or `effects! { hz: ... }` does not match `ParticleOptions.hz` |
| `FX01` | A burst count is zero, or a stream's rate is not positive or is above 512 births per tick |
| `FX02` | Life is shorter than one tick |
| `FX03` | Jitter is negative |
| `FX04` | Life plus jitter is longer than 3,600 ticks |
| `FX05` | One effect needs more than 16,384 slots |
| `FX06` | Births are too far apart, or the period reaches 2^24 steps. Use a repeated burst |
| `FX07` | A value is not finite, or motion reaches too far |
| `FX08` | A picture cell is outside the atlas, `picture` has 0 frames, or the frame list is empty |
| `FX09` | A size, shape, drag or stretch is negative, the speeds are out of order, or spread is outside 0 to π |
| `FX10` | A trail has fewer than 2 or more than 256 points, or its spacing is not finite and positive |
| `FX11` | A handle is missing from the table, or names the other kind of effect |
| `FX12` | A look's density, extent, scale or layer (`i16`) is out of range, burst/stream kinds disagree, or the producer cannot draw the effect |

## Payload format

You need this section only to read effects from your own producer or shader.
Every word is little endian. Floats are IEEE 754 32-bit, colours keep red in the
low byte, and booleans are 0 or 1.

`Compiled::payload` packs one effect in 192 bytes, four 48-byte records:

| Byte offset | Field |
| --- | --- |
| 0, 4, 8, 12 | Interval steps, births per interval, slots, period steps |
| 16, 20, 24, 28 | Tick rate, longest life rounded up, burst count (0 for a stream), shape |
| 32, 36, 40 | Shape x, y and z |
| 44, 48 | Life and jitter in ticks |
| 52, 56, 60 | Low speed, high speed, spread |
| 64, 68, 72 | Gravity x, y and z |
| 76, 80, 84, 88 | Drag, size from, size to, size curve |
| 92, 96, 100 | Colour from, colour to, colour curve |
| 104, 108 | Spin, stretch |
| 112, 116 | First cell (`0xffffffff` for a soft dot), frame count |
| 120, 124, 128 | Additive, world space, births drawn per second |
| 132, 136 | Atlas columns and rows, which `Sprites` fills in |
| 140 | Offset to explicit frames in 48-byte records, or 0 |
| 144..192 | Reserved, 0 |

A step is 1/256 of a tick. Shapes are point 0, sphere 1, cone 2 and box 3.
Curves are `Linear` 0, `EaseIn` 1, `EaseOut` 2, `EaseInOut` 3 and `Step` 4.

`Generation::payload(owner, ring)` packs one emission in 96 bytes:

| Byte offset | Field |
| --- | --- |
| 0, 4 | Effect index, burst flag |
| 8, 12, 16 | Start tick low, start tick high, phase |
| 20, 24, 28 | End tick low, end tick high, has an end |
| 32, 36 | Seed, density from 0 to 65,536 |
| 40, 44, 48 | Extent, size scale, tint |
| 52, 56, 60 | Layer, key, order by the owner's y |
| 64, 68 | Ring start, ring length (0 for no ring) |
| 72..96 | Reserved, 0 |

A stream whose density changes also has a ring of 64-byte entries, one for each
tick it remembers. Entries are packed without gaps, so three of them fill four
48-byte records:

| Byte offset | Field |
| --- | --- |
| 0, 4 | Tick low, tick high |
| 8, 12 | Later sample's tick low and high, or its own tick for a sample |
| 16, 20, 24 | Position x, y and z |
| 28, 32, 36, 40 | Rotation x, y, z and w |
| 44, 48, 52 | Scale x, y and z |
| 56, 60 | Density, flags |

Flag bit 0 marks a sample, bit 1 a break in the owner's motion and bit 2 a valid
entry. Before you use an entry, check that bit 2 is set and that both tick words
match. The first entry of a ring describes everything born before the ring
starts.
