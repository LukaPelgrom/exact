# Game pitfalls

Each entry starts with what you see in the game, then gives the cause and the fix. For the ideas behind them, read [Write a game](../../@main/game/GUIDE.md). For menus and text around the game, see [Pitfalls](pitfalls.md).

## Input

### A quick tap doesn't fire

A tap can go down and up before the next tick. In that tick `held` is false, so a weapon that reads only `held` never fires. `pressed` is true for the tick in which the action went down, however short the tap was. Read both for a control that repeats while it is held.

```rust
use exact_game_core::*;

pub fn wants_to_fire(input: &Input) -> bool {
    let player = input.player(Player(0));
    player.pressed("fire") || player.held("fire")
}
```

### An action never fires at all

`pressed` and `held` return false for a name that nothing binds, and `axis` returns zero. A spelling that differs between `bindings()` and the tick gives no error. Keep each name in one constant and use it in both places.

### Two quick taps count once

Two presses of one action before the same tick give one `pressed`. That suits a jump. For a purchase or a menu choice, where each press counts, send a message from the host with `Sim::send`. The tick reads every message in the order it was sent. [Input](../../@main/game/GUIDE.md#4-input) shows `input.messages()`.

### A choice made while paused happens later

No tick runs while the pause argument is true. A message sent during that time waits, and the first tick after the pause reads it. Disable the control while the game is paused, or accept the delay on purpose.

### The game hears keys typed into a dialog

With `keyTarget: document.body`, keys pressed in a dialog on the page also reach the game. Pass the element around the canvas instead, and put the dialog outside it. See [Share the keyboard with the page](../../@main/game/guide/WEB.md#share-the-keyboard-with-the-page).

## Fixed ticks and replay

### Two rolls always match

`world.roll(key, purpose)` returns the same number each time it is called with the same key and purpose in one tick. Two dice rolled that way are always equal. Give each roll its own number with `roll_n`.

```rust
use exact_game_core::*;

pub fn two_dice(world: &World, player: Entity) -> [u64; 2] {
    [0, 1].map(|die| world.roll_n(player, "attack.dice", die) % 6 + 1)
}
```

### A replay differs on another computer

A tick must give the same result everywhere. `f32::sin` can differ in its last digit between machines, and one digit is enough to change where a ball lands a minute later. Use the functions in `exact_game_core::math` inside a tick.

```rust
use exact_game_core::math::{Vec2, cos, sin};

pub fn heading(angle: f32) -> Vec2 {
    Vec2::new(cos(angle), sin(angle))
}
```

Clocks, threads and the order of a `HashMap` also change between runs. Run `./game prove` after a rule changes. It plays the same drive on your machine and as WebAssembly, and compares the hashes.

### The game runs too fast on a fast screen

Rules belong in `tick`, which runs at the rate set by `Registration::hz`. `present` can run more or less often than that. Multiply a speed by `world.dt()` in the tick and never count frames in `present`.

## Saves

### An old save loads with the wrong values

A save identifies fields and enum cases by numeric tags. Unless you set a tag with `#[data(tag = n)]`, the declaration order determines it. Adding `Green` before `Red` can make a saved `Red` load as `Green` without an error. Append new cases and fields, and mark a new field `#[data(default)]` so older saves still load.

```rust
use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub enum Team {
    Red,
    Blue,
    Green,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Purse {
    pub gold: u32,
    #[data(default)]
    pub gems: u32,
}
```

Keep one save from each release and load it in a test. [Saves, checkpoints and replays](../../@main/game/GUIDE.md#12-saves-checkpoints-and-replays) covers fields that change type.

### Something the player had is gone after loading

A save holds components and resources that are listed under `saved` or `resources`. Looks, cameras and scratch buffers are rebuilt and never saved. If a rule reads a value on a later tick, put it in a component or a resource.

## Drawing

### An entity exists but nothing appears

Adding a component draws nothing. `present` declares each look from saved state, and `view` sets the camera and the looks that belong to one view. Check that `present` covers the entity, that the look's producer is registered, and that the camera sees its position and layer.

### A colour is lighter than the hex value

2D shapes and sprites take colours as sRGB bytes, such as `[96, 219, 197, 255]`. Lit 3D materials and lights take linear values. Half brightness in sRGB (128) is about 0.216 in linear light, so `0.5` looks lighter than `#808080`. Convert a hex colour before you give it to a 3D material.

### The first explosion stutters

A lazy pipeline is compiled when its effect is first drawn, and that frame waits. Ask the worker to compile it early with `export_pipeline_warmup!`. See [Prepare lazy pipelines](../../@main/game/guide/WEB.md#prepare-lazy-pipelines-before-they-are-drawn).

## Assets

### The bake says a file is missing, and the file is there

The bake reads `.png`, `.wav`, `.glb` and `.gltf` files. It skips every other format, so a scene that names `sfx/bell.mp3` gets `there is no such file in assets` even when the file is in the folder. Convert sounds to WAV and pictures to PNG, and change the name in the game to match.

### A picture is magenta in development and missing in the release

A development build draws a magenta rectangle for a picture that hasn't arrived or for a frame past the end of its sheet. A release draws nothing there. For a frame past the end, the development log warns once with the picture and the frame. Compare the frame number with the `grid` line in the picture's `.import` file.

### A sprite in an old save disappears after a rename

A saved sprite remembers the name of its rectangle in the sheet, such as `board` in `art/sign.png#board`. The bake finds the old name in your code and refuses it, but it can't see saves. Keep the old `rect` line in the `.import` file beside the new one for as long as you load old saves.

### The bake refuses a tile sheet

A picture with `tiles` or `glyphs` in its `.import` file is a texture for one producer, and a sprite can't draw it. Declare it as `Texture` in `assets!`, and use `Picture` for the others. [Pictures from files](../../@main/game/GUIDE.md#pictures-from-files) shows both.

## On the web

### The game opens on your computer and not on your phone

Browsers offer WebGPU only on secure pages. `http://localhost` counts as secure, but `http://` with your computer's network address doesn't, so the page reports `WebGPU unavailable`. Serve the game over HTTPS to test it on a phone.

### The page reports `the game's module did not compile`

Check the worker's request for the `.wasm` file in the browser's Network panel. It needs the compiled module beside the worker, served as `application/wasm`. A missing file, an HTML fallback page or the wrong content type can all cause this error.

### The frame counter stops

A game at rest submits no frames, so `game.onFrame` stays quiet. Measure while something moves. On a development page, `progress` gives the tick rate separately from the frame rate. See [Measure the frame rate](../../@main/game/guide/WEB.md#measure-the-frame-rate).
