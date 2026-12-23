# Caltrain

Caltrain shows train departures, a station picker with search, nearby stations
and a line map. It has no JavaScript: Contract draws the app, and a Rust crate
supplies its data. Around the app are a widget, a watch screen and two Live
Activities that use the same schedule.

The schedule is invented and built in, so the app needs no server.

## What the app shows

| Route | What it shows |
| --- | --- |
| `/` | The next trains in each direction, with countdowns, and the line map |
| `/stations` | Every station, with search and the distance to each |
| `/web-deck` | An HTML page from `deck/` in an `iframe` |

## Run the example

Caltrain's Rust crates use others in the checkout, so run it there. You need
Rust's `cargo`. From `apps/caltrain`, open the app in a session:

```sh
exact open /
exact show
```

The first `exact open` compiles the data crate, which can take a minute. `exact
show` then prints the screen, from the station's name to each train's time.

Change the station as a person would, then read the screen again:

```sh
exact press change-station
exact type station-search --text Palo
exact press station-paloalto
exact show station-name
exact close
```

The last screen is for Palo Alto.

## Run the tests

`app.test.contract` holds the app's own tests, which use the same steps:

```contract
test "changing the station goes through the stations screen":
  tap "change-station"
  clock settle
  expect tree has "stations-screen"
  type "station-search" "Palo"
  expect tree has "station-paloalto"
  tap "station-paloalto"
  clock settle
  expect text "station-name" == "Palo Alto"
```

Run them from `apps/caltrain`:

```sh
exact test
```

And run the Rust tests from the root of the checkout:

```sh
cargo test -p caltrain -p caltrain-data
```

See [testing](testing.md) for more steps and expectations.

## How it fits together

| File | What it holds |
| --- | --- |
| `app.contract` | The views, the routes and the actions |
| `data/` | The Rust crate that answers each `resource`, and draws the map |
| `logic/` | A small crate that exports the data crate as the app's module |
| `widget.contract` | The Next Trains widget, for the Home Screen and the Lock Screen |
| `activities.contract` | The departure and service alert Live Activities |
| `watch.contract` | The Apple Watch screen |
| `deck/` | The HTML page that `/web-deck` opens in an `iframe` |
| `projector/` | The Linux GTK adapter that draws the map and train cards |
| `app.json` | The manifest that names all of them |

In Contract, a `resource` calls a function of the data crate by name and states
the type of the answer:

```contract
resource station = station(selectedId, location) as shape Station
resource northBoard = board(selectedId, "north", nowMs) as shape Departure[]
```

When `selectedId` or `nowMs` changes, the resource asks again. In `data/`, one
`query` function receives the name and the arguments. The widget and the watch
ask the same crate, so all of them agree on the next train.

The [app.json reference](../../@main/contract/reference/APP-JSON.md#system-integration)
describes the `widgets`, `live_activities` and `watch` entries.

## Build for Linux

The GTK app draws the map, positions the train cards, paints the background and
opens the bundled web deck. Because the service alert uses a public HTTPS
publisher and a signed update channel, building for Linux takes a few setup
steps in a copy of the app:

1. Copy `apps/caltrain` to a build workspace. Point `exact-data-seam` in
   `data/Cargo.toml` and `exact-logic-abi` in `logic/Cargo.toml` at
   `data/seam` and `logic/abi` in the Linux SDK.
2. Put the release publisher's Linux bootstrap for `com.exact.caltrain` in
   `delivery.json` beside `app.json`.
3. Keep `host.linux.drawing` in `app.json` and add `updates` and
   `activityUpdates` beside it, replacing the example URL with your service
   bulletin address:

```json
{
  "updates": { "mode": "live", "slots": {} },
  "activityUpdates": { "service-alert": "https://example.org/service" }
}
```

From the copy, with the Linux SDK's `exact` command on `PATH`, run:

```sh
exact check linux
exact build linux --release --version 0.12.0 --plan
exact build linux --release --version 0.12.0
```

Keep WebKitGTK 6 sandboxing enabled, and use a GTK renderer with perspective
support for the cards. Changing the publisher URL requires a new native
installation. See [developing for Linux](platforms/linux.md) for the Linux tools.

## Check a platform

`exact check android` accepts the app. The other platforms each refuse a part of
it. To check the Rust resources on the web, you also need `exact-web-bake`.
If you installed only the CLI, run `cargo build --locked -p exact-web-bake` at
the root of the checkout, then `export EXACT_WEB_BAKE="$PWD/target/debug/exact-web-bake"`
before returning to `apps/caltrain`.

| Command | What it refuses |
| --- | --- |
| `exact check ios` | The `iframe`, and the `region` role on three elements |
| `exact check macos` | The `iframe`, because macOS refuses `allow-same-origin` (it accepts `sandbox=""`, or `sandbox="allow-scripts"` with a `message` handler). After changing that, it also refuses `caltrain-logic` until you configure `host.macos.store` with `store.rs` or supply `app.ts` |
| `exact check linux` | The service alert, until `app.json` names its public HTTPS address in `host.linux.activityUpdates` inside a signed drawing release (`delivery.json` and `host.linux.updates`) |
| `exact check web` | The station data, because a static site needs [Rust resources](../../@main/web/REFERENCE.md#refusals) with arguments that are known when it is built |
