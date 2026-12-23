<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Host a game on the web

A game's page is a directory of static files: `index.html`, the host and
worker scripts, and the game as WebAssembly. The game runs in a worker and
draws through WebGPU to a canvas that you can put on any page. Before you
start, describe the page in `page.mjs` as in [A page](../GUIDE.md#14-a-page).

## Build and publish the page

From the game's directory, build and check both releases:

```sh
./game ship
```

`./game ship` runs the game's tests, compares its native and WebAssembly runs,
builds the page and prints the directory to publish, `web/dist` unless
`page.mjs` sets `dist`. Upload that directory to a static host. Two things
depend on the host:

- **HTTPS.** Browsers offer WebGPU only to secure pages. `http://localhost`
  also counts as secure.
- **The WebAssembly type.** Serve `.wasm` files as `application/wasm`. The
  browser refuses to compile them from another type, and the page reports
  `the game's module did not compile`.

The scripts find each other by relative URL, so the directory also works under
a path such as `/play/`. A build needs at least 15 GiB free on each volume it
writes to.

## Open the game from a page

`open` takes a canvas and starts the game in it. In a page with its own HTML,
import it from the built `host.mjs`:

```js
import { open } from './host.mjs';

const canvas = document.querySelector('canvas');
try {
  const game = await open(canvas, {
    maxPixelRatio: 2,
    onError: reason => showMessage(reason),
  });
} catch (error) {
  showMessage(error.message);
}
```

`open` rejects when the game cannot start, for example with `WebGPU
unavailable`. `onError` receives a failure after that. Without it, the reason
goes to the console. These options belong to the page:

| Option | Use |
| --- | --- |
| `maxPixelRatio` | Limits the device pixel ratio the game draws at |
| `renderScale` | Multiplies that ratio. More than 0, up to 4 |
| `onError(reason)` | Receives a failure after the game has started |
| `onPublish(name, value)`, `onMessage(name, value)` | Receive the game's publications and messages on a [bridge page](#describe-the-hud-to-the-page) |
| `keyTarget` | The element whose keys the game hears, on a bridge or device page |
| `touch(contact)` | Maps [touch contacts](#add-touch-controls) to controls |
| `onPointerLockLost(reason)` | Runs when a page with captured look loses the pointer |

Aside from internal host options (such as `held` and `allowFallback`), other
options reach the `start` function in `page.mjs`, which turns them into the
game's arguments.

The returned handle controls the running game asynchronously. `await
game.suspend(true)` stops its clock and sound, and `await game.suspend(false)`
resumes them. `await game.renderScale({ renderScale: 0.5 })` changes the
resolution without a restart. `await game.save()` and `await game.load(bytes)`
read and replace the world (on a page with `away` in `page.mjs`, `save()`
returns `{ bytes, wall }` and `load()` requires that pair), and `await
game.close()` ends the session. The game also stops while the page is hidden.

## Share the keyboard with the page

Pass the element around the canvas and its controls as `keyTarget` on a bridge
or device page. A movement key stays down across a click on a HUD button.
Focusing a text field, an editable region or a select releases the game's
keys. A button held through `game.press` keeps its action down.

Put a modal dialog outside that element. When `showModal()` moves focus into
the dialog, the game releases its inputs, and keys in the dialog stay there.
With `document.body` as the target, those keys would still reach the game.

To reserve a browser shortcut, stop its `keydown` on the way to the game. This
example leaves Alt+Left for the browser's history even when the game binds
`ArrowLeft`. Let `keyup` through, so a key pressed before Alt can still end its
action.

```js
const keyTarget = document.querySelector('#game-keys');
keyTarget.addEventListener('keydown', event => {
  if (event.altKey && event.code === 'ArrowLeft') event.stopPropagation();
}, { capture: true });
const game = await open(canvas, { keyTarget });
```

## Add touch controls

A page can turn several fingers into held actions and look motion at once. On
a page with `devices: true`, add the export beside the device rules:

```rust
exact_game_web::export_devices!(bindings(), motion);
exact_game_web::export_virtual_controls!();
```

`export_devices!(bindings(), pointer)`, which adds the wheel, works too. The
build refuses the export without one of the two. Bind `PointerMotion` to your
look axis, and set `touch-action: none` on the canvas so the browser leaves
drags to the game.

Then pass a synchronous `touch` function to `open`. This one leaves the left
side to the game's own stick, turns in the middle and puts two buttons on the
right:

```js
const game = await open(canvas, {
  touch({ startX, startY, width, height, dx, dy }) {
    if (startX < width * 0.4) return null;
    if (startX < width * 0.8) return { motion: [dx, dy] };
    return { actions: [startY < height / 2 ? 'jump' : 'act'] };
  },
});
```

The page calls `touch` when a finger goes down and each time it moves. The
argument holds the pointer `id`, the position `x` and `y`, the start point,
the canvas size and the travel since the last call, all in CSS pixels relative
to the canvas.

- **`null` on down** leaves that finger to the game's single pointer. Every
  other finger belongs to `touch` until it lifts or the browser cancels it.
- **`actions`** is the finger's complete list of held actions. Return it on
  every call. For a directional pad, choose names from the signs of
  `x - startX` and `y - startY`. A bridge page accepts only the actions its
  schema declares. An action stays down while another finger, a page button or
  a key holds it.
- **`motion`** adds travel to the same sum as captured mouse motion and needs
  no pointer capture. The binding applies its scale.

Losing focus, suspending the game or loading another world forgets every
finger. A new touch starts a new contact.

For two contacts on iOS, see [two-finger input](TWO-FINGER.md).

## Include extra files

The build writes the game's HTML as `index.html` and does not follow links or
imports. List each extra file in `page.mjs`, including the files that a script
or stylesheet loads:

```js
html: 'web/index.html',
files: ['web/theme.css', 'web/app.mjs', 'web/extra.js'],
```

Paths start beside `page.mjs`. The build copies each file to the same relative
path in the output directory and counts its bytes toward the page's size
limit. Here `index.html` links to `./web/theme.css` and loads `./web/app.mjs`,
which imports `./extra.js`. To check the list, serve only the output directory
and open the page.

## Check the release in Chromium

A native window can accept a shader that a browser rejects. For example, WGSL
in a browser requires parentheses when `&&` and `||` mix, as in
`(a && b) || c`. Ask `ship` to draw the first frame in Chromium:

```sh
./game ship --webgpu hardware   # Require a hardware adapter
./game ship --webgpu software   # Use SwiftShader, for example on CPU-only CI
```

Both need full Chromium. The check uses the browser that the engine's
Playwright version pins, or the executable that `CHROME` names. A missing
browser or adapter fails the check. Plain `./game ship` starts no browser and
reports that WebGPU was unchecked.

The check opens each release on a bare canvas with the defaults in `page.mjs`,
holds the clock and draws once. A shader error stops the shipment and prints
the line, the column and an excerpt of the WGSL. On success, the build report
has two values:

- `webgpu.adapter` records the requested mode (`hardware` or `software`).
- `webgpu.digest` is a SHA-256 hash of the GPU commands and data of that draw.
  Two games can share a digest and still look different if they uploaded
  different textures at startup.

The check covers one frame. Look at your own HTML, later scenes and pipelines
that the game creates on demand yourself. Software rendering does not show
that a device supports the game or runs it fast enough.

A launcher that adds `--disable-gpu` can lose the device, so leave Chromium's
GPU process on in software mode.

## Prepare lazy pipelines before they are drawn

The first draw of a new effect can wait for the browser to compile a lazy
pipeline. A game can ask the worker to compile one producer's lazy pipelines
early. Put this beside `exact_game_web::export!`:

```rust
exact_game_web::export_pipeline_warmup!("weather", "cloud_vs");
```

The first argument is the producer's name, as it gives it to
`Registrar::name`. The second is the vertex entry to compile first. The
producer's remaining lazy default pipelines (those registered with `.lazy()`)
follow in registration order. Alternate pass variants still compile when drawn,
and a name that matches no producer does nothing.

The worker starts after the first playing frame and compiles at most two
pipelines at a time. A real draw goes first. If an early compile fails, the
draw tries again and reports its own error. Holding the clock or suspending
the game pauses new work, and a lost device drops it.

Choose a producer that is likely to draw soon, because an unused pipeline still
costs GPU memory and compile time. A page without the export carries none of
this code.

## Set the volume

A game that plays sound calls `exact_game_web_sound::export!(sounds())` beside
`export!`. The page then loads the mixer, `mixer.wasm`, and its audio scripts.
Browsers start audio only after the player presses a key or the pointer, so
sounds before that are dropped.

`game.volume` sets the `'master'` output level to an integer from 0 (mute) to
1000 (the default):

```js
await game.volume('master', 350);
```

You can call it before the first press, while the clock is held or while the
game is suspended. A live change during playback ramps over five milliseconds
and includes sounds that are already playing; a suspended or unstarted output
applies the new level from its first sample. Muting keeps the game's voices
running, while suspending stops them. Other bus names remain settings for the
game. On a page with a `store` in `page.mjs`, the level survives a reload.

The volume belongs to the player, not the world. It never changes a tick, a
save or a recorded hash. In a native window, call `World::volume` with
`exact_game_audio::BusId::MASTER.0`, or use `AudioRenderNode::set_master_volume`
on a mobile output.

## Describe the HUD to the page

`examples/schema.rs` in the game's crate prints the schema that the page is
built from. For a page without a bridge, it calls
`exact_game_web::schema::print::<TheGame>(SEED)`. If the game calls
`exact_game_web::export_bridge!()`, list the same declarations it publishes its
HUD with:

```rust
use my_game::{TheGame, ACTIONS, HUD, SEED};

fn main() {
    exact_game_web::schema::Bridge::new(&ACTIONS)
        .publication(HUD)
        .print::<TheGame>(SEED);
}
```

`HUD` is a publication such as
`pub const HUD: Publication<[u32; 8]> = Publication::named("route");`. `ACTIONS`
lists the names the page can press and release. Pass `&[]` for none. Keyboard
bindings stay in `page.mjs`.

For each message the page sends, add `.message_in(TOPIC)` before `.print`. For
each event it receives, add `.message_out(TOPIC)` and call
`exact_game_web::export_messages!()` in the game. Declare a topic with
`Publication::<Payload>::named("topic")`. The
[counter example](../fixtures/bridge/examples/schema.rs) uses both.

The packet layout comes from the Rust types:

- `Vec` holds up to 256 items and `String` up to 4,096 UTF-8 bytes. `Seq` and
  `Str` keep the capacity you declare.
- Use an enum instead of `Option<Option<T>>`.
- A variant's `name` key identifies it, so give its fields other names.
- Names are unique within each table.

## Animate with a still camera

The live clock can rest once nothing needs a new frame. If the waves on a lake
freeze when the player lets go of a key, the producer that draws them has to
ask for frames. Changing a saved counter or publishing a value does not.

In the producer's `register`, call `r.deadline()` beside its looks and
pipelines. Keep a `moving` flag that `sync` updates, and say how long each view
needs frames:

```rust
fn until(&self, _: ViewId) -> Option<Tick> {
    self.moving.then_some(Tick(u64::MAX))
}
```

`Tick(u64::MAX)` keeps the unpaused game drawing. For an effect that ends,
return its last tick. For a view without motion, return `None`. `Tick` and
`ViewId` come from `exact_game_core`.

To check it, leave the camera still under the live clock and compare two
frames without sending input.

## Measure the frame rate

Set `frameRate: true` in `page.mjs` to count how often the worker submits a
picture. Development pages always offer the listener.

```js
const counter = document.querySelector('#rate');
await game.onFrame(({ frames, fps }) => {
  counter.textContent = `${fps.toFixed(1)} fps over ${frames} intervals`;
});
```

The listener runs after at least 500 ms of pictures. `frames` counts the
intervals between them and `fps` divides that count by the elapsed seconds. A
resting game submits nothing, so the listener stays quiet. Holding or
suspending the game starts a new sample. Call `await game.onFrame(null)` to
stop measuring.

On a development page, the sample also has `progress`. Its `ticks` counts the
simulation ticks completed over `spanMs` milliseconds, including turns that
drew nothing. `progress.ticks * 1000 / progress.spanMs` gives the tick rate,
which is measured separately from `fps`. If the game rests during a sample,
`progress` covers only the turns after the rest, while `fps` still includes the
resting time. `progress` is null without two different clock readings to
compare.
