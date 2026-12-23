<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Embed game sessions in an AppKit window

A Mac app with its own window and event loop can run a game inside an
`NSView`. The app links the game as a static library, holds one `Session` for
each world, and draws what the game publishes. This suits a game that is one
part of a larger Mac app. For a game that owns its window, use
[a window](../GUIDE.md#15-a-window) instead.

The example in
[`game/session/examples/appkit`](https://github.com/expo/exact/tree/main/game/session/examples/appkit)
runs two sessions, Play and Sandbox, in one window.

## Run the example

On macOS 14 or later with Swift 6.2 or later, run these commands from the root
of an engine checkout:

```sh
cargo build --manifest-path game/Cargo.toml -p exact-game-session --example appkit_sessions --target-dir game/target
src=game/session/examples/appkit
out=game/target/debug/examples
swiftc -swift-version 6 -parse-as-library -import-objc-header "$src/Scenes.h" \
  "$src/GameWindow.swift" "$src/Run.swift" "$out/libappkit_sessions.a" -o "$out/scene-window"
"$out/scene-window"
```

Hold Right Arrow to walk and press Space to collect a coin. Tab switches
between Play and Sandbox, and each keeps its own actor, score and level time.
Close the window and press Command-N to start a new pair.

## Connect Rust to Swift

The Rust side exports a few C functions, and `Scenes.h` declares them for
Swift:

| Function | What it does |
| --- | --- |
| `scene_start(seed)` | Makes a session and returns its handle |
| `scene_focus(scene, focused)` | Reports focus change, and stops the clock when `focused` is `false` |
| `scene_key(scene, key_code, down)` | Sends a key by its AppKit key code |
| `scene_advance(scene, now_ns)` | Runs the ticks that are due at a time in nanoseconds |
| `scene_present(scene, out)` | Copies the published picture into a struct |
| `scene_close(scene)` | Drops the session |

In your own library, make each world with `Session::new` and `Session::make`,
register its input bindings with `Session::devices`, run `Session::advance(0)`
to publish the opening frame, and advance it with `Session::live`, which takes
the time in nanoseconds from a clock that never goes back. Call `Session::stop`
when the view loses focus or becomes inactive.

## Keep sessions on the main actor

The view owns both handles. Make every call, and drop both sessions, on
AppKit's main actor.

The game's picture is a copy. While Rust borrows the world, it reads the bytes
that the actor published and writes the position, score and tick into a
`ScenePicture` that the view owns. AppKit can draw that copy later, after other
calls into the game.

## Drive the clock from the display

The view creates a
[display link](https://developer.apple.com/documentation/appkit/nsview/displaylink%28target%3Aselector%3A%29)
and passes each timestamp to the active session only. The session turns the
time into ticks, 60 a second in this example, so level time follows the game
and not the display's refresh rate.

Before the view switches sessions or loses focus, it calls `scene_focus(scene,
false)`. In Rust, that calls `Session::stop()` to suspend the outgoing session's
clock and then sends `DeviceEvent::Focus(false)` to release held keys. The first
timestamp after it resumes starts a new baseline, so the pause adds no ticks.
The part of a tick that had already passed still counts.

When the window closes, the view
[invalidates the display link](https://developer.apple.com/documentation/quartzcore/cadisplaylink/invalidate%28%29),
releases focus and drops both sessions.

## Check switching and reopening

The example has a check that sends key events through a real window and
supplies its own timestamps:

```sh
swiftc -swift-version 6 -parse-as-library -import-objc-header "$src/Scenes.h" \
  "$src/GameWindow.swift" "$src/tests/Check.swift" "$out/libappkit_sessions.a" -o "$out/check-sessions"
"$out/check-sessions"
```

It switches between ticks and compares Play with a session that never paused.
It also loses focus while a key is held, and closes and reopens the window. Add
`--live-display` on an unlocked display to require a tick from the reopened
view's own display link.
