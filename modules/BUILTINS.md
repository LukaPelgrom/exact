<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Built-in features

Contract reads some device and app facts and runs some platform commands
without a package. Read a fact with a resource. Run a command as a
statement in an action. For other device features, use a [standard
package](PACKAGES.md) or [build an app-owned module](AUTHORING.md).

## Where built-ins run

`exact check` with a target reports each built-in that the target does not
support. "Accepted" means that `exact check` passes, but the target does
nothing.

| Built-in | Web | iOS | Android | macOS | Linux |
|---|---|---|---|---|---|
| `exactTime`, `exactViewport`, `exactPage` | Yes | Yes | Yes | Yes | Yes |
| `exactDelivery` | Build fields | Yes | Build fields | Build fields | Yes |
| `openURL` | Yes | Yes | Standalone only | Yes | No |
| `share` | Yes | Yes | No | Yes | No |
| `copyText` | Yes | Yes | Yes | Yes | Yes |
| `haptic` | Yes | Yes | Accepted | Accepted | Accepted |
| `wakelock` attribute | No | Yes | Yes | Yes | No |
| `orientationlock` attribute | No | Yes | No | No | No |
| `video` element | Yes | Yes | Yes | Yes | No |
| `audio` element | Yes | Standalone only | No | No | No |
| Live activities | No | Accepted | Accepted | Accepted | Yes |
| Account sign-in | Yes | Yes | No | One window (unverified) | Yes |

## Read the time, the screen and the page

Declare a resource with a shape that names the fields you read.

```contract
type Clock = {
  epochAtZero: number,
  timeZone: string,
}

type Viewport = {
  width: number,
  prefersColorScheme: string,
}

component App:
  resource clock = exactTime() as shape Clock
  resource viewport = exactViewport() as shape Viewport
  view:
    column:
      text clock.timeZone
      text viewport.prefersColorScheme
```

- `exactTime()` gives the clock, the UTC offset, the language and the
  time zone.
- `exactViewport()` gives the size of the screen, the color scheme and
  display preferences.
- `exactPage()` gives the platform, whether the page is visible or has
  focus, and whether the device is online.

[Read the browser clock and color
scheme](../web/AUTHORING.md#read-the-browser-clock-and-color-scheme)
lists the fields of each resource.

## Read the app's release

On the web, iOS, Android and macOS, read `version` and `buildNumber` as strings.

```contract
type Build = { version: string, buildNumber: string }
component About:
  resource release = exactDelivery() as shape Build
  view:
    text `${release.version} (${release.buildNumber})`
```

Android reads the installed package’s `versionName` and decimal version code.
Web publications take `app.version` and `app.buildNumber` from `app.json`,
defaulting to `"1.0.0"` and `"1"`. The optional `production: bool` field is
false for a development publication and true for a release. Use a fixed
resource without refresh. The web host refuses installed update fields
such as `seq` and `staged`.

Standalone iOS and macOS sessions read the version and build number
from the installed app bundle. Updating its Contract code leaves both
values unchanged.

On Linux, `exactDelivery()` gives the installed `version` and
`buildNumber`. If you read `buildNumber`, set `host.linux.buildNumber`
or `app.buildNumber` in `app.json` to a numeric string, or pass
`--build-number` on a release build.

With [live updates](../docs/site/pages/platforms/linux.md#signed-updates)
enabled, `deliveryCheck()` checks for an update. When a compatible
update is ready, `staged` turns `true` and `deliveryActivate()` switches
to it. Standalone Linux apps and `"nextLaunch"` builds refuse both
commands.

On iOS, include `production: bool` in the shape you read from
`exactDelivery()`. A release build returns `true`. A development build,
including a preview installed on a phone, returns `false`. The flag works
without `delivery.json` and stays the same across updates. Android, macOS
and Linux refuse a shape that names `production`.

On iOS, add a signed [`delivery.json`](../toolchain/guides/app.md) beside
`app.contract` to use `deliveryCheck()` or read `checkStatus`. The app
checks automatically after its first frame. Check Now uses the same
origin and joins any check in progress. A verified update runs on the
next launch.

```contract
type Update = { checkStatus: string, staged: bool, seq: number }

component App:
  resource release = exactDelivery() as shape Update
  action check:
    deliveryCheck()
  view:
    column:
      button "Check Now" press=check
      text release.checkStatus
      if release.staged:
        text "Update ready on next launch"
```

`checkStatus` starts at `"idle"`, becomes `"checking"`, then reports
`"current"` for no change, `"selected"` for a verified update selected
for next launch, or `"failed"` for a network or verification failure.
A missing metadata file (HTTP 404) counts as no change. A failed check
leaves any earlier selection in place. `staged` tells you whether a
different release is selected. `seq` identifies the running release,
with zero for the embedded app.

Android and macOS refuse `deliveryCheck()`. On Android, macOS and iOS, `deliveryActivate()` has no effect. The following example uses Linux live updates.

```contract
type Delivery = {
  version: string,
  buildNumber: string,
  staged: bool,
}

component App:
  resource delivery = exactDelivery() as shape Delivery
  action update:
    deliveryActivate()
  view:
    column:
      text delivery.version + " (" + delivery.buildNumber + ")"
      if delivery.staged:
        button "Update" press=update
```

See [stage a signed mobile update](../toolchain/guides/app.md) for how a
release reaches the app.

## Open a link and share

`openURL(url)` asks the system to open a link. On the web, it opens
only `http` and `https` links, from an action that a person starts.

On Android, use the one-argument form in a standalone hybrid app.
`exact check android` refuses `openURL` if the app declares an origin
collection, uses a `canvas` element or has a nonempty `worlds` object in
`app.json`. Use `openURL("app-settings:")` to open the app's settings.

`share(title=, text=, url=, files=)` opens the system share sheet. Each
value that you pass is a separate item in the sheet. On iOS and macOS,
`files` accepts `#id` references to elements in the view. On the web,
`share` does not accept `files`. The example uses both commands and runs
on the web, iOS and macOS.

```contract
component App:
  action open:
    openURL("https://exact.expo.dev")
  action send:
    share(title="Exact", url="https://exact.expo.dev")
  view:
    column:
      button "Open" press=open
      button "Share" press=send
```

## Copy text

`copyText(text)` writes plain text to the clipboard after the action
completes. Add the `clipboard.write` grant to `app.json`. The app does not
need to list `@exact/clipboard`.

```json
{
  "app": { "id": "com.example.notes", "name": "Notes" },
  "grants": ["clipboard.write"]
}
```

```contract
component App:
  state code = "EXACT-42"
  action copy:
    copyText(code)
  view:
    button "Copy code" press=copy
```

## Play a haptic

`haptic(kind)` requests haptic feedback after the action commits. `kind` is
`"selection"`, `"impact"` (same as `"impact-medium"`), `"impact-light"`,
`"impact-medium"`, `"impact-heavy"`, `"impact-soft"`, `"impact-rigid"`,
`"success"`, `"warning"` or `"error"`.

On the web, the command calls `navigator.vibrate` if the browser has it.
Selection and impacts request one pulse, success and warning request two,
and error requests three. The browser and device decide whether to
vibrate.

```contract
component App:
  action done:
    haptic("success")
  view:
    button "Done" press=done
```

## Keep the screen on

Set `wakelock="screen"` on an element to keep the screen awake while the
element is displayed on a visible route. Scrolling it out of view leaves
the request in place if the element stays mounted. Set `wakelock="none"`
to withdraw that element's request.

```contract
component App:
  view:
    column wakelock="screen":
      text "Recipe step 3"
```

On macOS, a visible window can keep the display awake even when another
app has focus. Hiding, fully covering or minimizing the window withdraws
its request.

On iOS and macOS, `exact check` refuses `wakelock` if the app declares an
origin collection or has a nonempty `worlds` object in `app.json`. On iOS,
it also refuses `wakelock` if the app has both a `canvas` element and a
`data/Cargo.toml` file.

## Lock the screen orientation

In a standalone iOS app, set `orientationlock` on an element to request
an orientation while the element is displayed on a visible route. iOS
can decline to rotate.

```contract
component App:
  view:
    column orientationlock="portrait":
      text "Scan the code"
```

`"portrait"` and `"landscape"` each allow both rotations. Add `-primary`
or `-secondary` to pick one. `"natural"` requests upright portrait.
`"current"` keeps the orientation the screen has when the request begins.
If iOS hasn't reported one yet, Exact waits for the first reading.
`"any"` adds no restriction. Hiding the element, removing it or setting
`"none"` withdraws the request.

Requests can only narrow the orientations the app and device allow.
On iPhone, `orientation` in `app.json` limits that set. On iPad, the app
allows all four orientations by default. If no allowed orientation
satisfies every visible request, the app ignores the requests until
the conflict clears.

If `app.json` sets `orientation` to `"landscape"`, `exact check` rejects
the portrait example above with `orientationlock-outside-manifest`.

Put the request on the screen content. If you write `orientationlock`
inside a `dialog` or popover in the same component, `exact check` reports
`orientationlock-in-top-layer`. If a child component makes the request
there, Exact ignores it.

`exact check ios` also refuses `orientationlock` in the same apps where
it refuses [`wakelock`](#keep-the-screen-on).

## Play video and audio

Add `controls=true` to a `video` element to show playback controls on the
web, iOS, Android and macOS. If the app declares an origin collection,
`exact check macos` requires you to omit `controls` or set it to the
literal `false`. On iOS, macOS and Android, remote videos use `http` or
`https` URLs, and bundled video files must be `.mp4` or `.m4v`.

```contract
component App:
  view:
    video src="https://example.com/movie.mp4" controls=true
```

The `audio` element plays sound on the web and in standalone iOS apps.
On iOS, playback pauses when the app enters the background. The only
playback attributes are `src`, `paused`, `autoplay`, `loop`, `muted`,
`volume` and `playbackRate`. Omit event handlers and either omit
`controls` or set it to the literal `false`. `exact check ios` refuses
`audio` if `host.ios.backgroundModes` lists `audio` or if the app cannot
use [`wakelock`](#keep-the-screen-on).

## Show a live activity

A live activity shows the state of a task, such as the next train, outside
the app. Declare each kind under `live_activities` in `app.json`, with the
component that draws it and the shape of its state. Start, update and end
an activity with `startActivity`, `updateActivity` and `endActivity`, and
read the running activities with `exactActivities()`. Linux shows each
local (non-push) activity in a desktop window. The [Caltrain
example](../apps/caltrain/app.contract) uses all four.

## Read a game world

On a website that mounts a game, `exactSurface("world")` reads the HUD
that the game publishes, and `exactCanvasPerformance("world")` reads the
pixel size of its canvas. The argument is the world's name under `worlds`
in `app.json`. See [mount a built
game](../web/AUTHORING.md#mount-a-built-game).

## Sign in to an account

`exactAccount()` reads the signed-in account, and `exactSignIn()` and
`exactSignOut()` sign the person in and out.

- On the web, the app needs a backend on its own origin that holds the
  tokens, and an `auth` block in `app.json` whose `web` entry names a
  cookie session. See [account sign-in](../web/README.md#account-sign-in).
- On iOS, macOS and Linux, the app needs an `auth` block with
  `"kind": "oauth2-pkce"` and an account-partitioned origin collection.
  A macOS account app has one window, and its sign-in is [unverified for
  distribution](../docs/site/pages/sign-in.md#try-sign-in-on-macos). See
  the [Notes example](../apps/notes/README.md).

## Not available

`exact check` refuses `exactMIDI()` and `exactTransport()` on every
target.
