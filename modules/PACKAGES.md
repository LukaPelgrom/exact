<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Standard packages

Exact includes 15 standard packages, named `@exact/<name>`. Their
declarations ship with the toolchain. Check which operations your hosts can run
before adding a package to
[`packages` in `app.json`](../contract/reference/APP-JSON.md#packages-and-modules).

## Where packages run

On **iOS, Android, macOS and Linux**, Contract can call
`writeText(text=value)` from `@exact/clipboard` as a statement.

- Standalone iOS, Android and macOS apps without collections can call
  [`openBrowser`](#exactin-app-browser) from a button press. On iOS,
  the app must also omit Canvas drawers and `worlds`.
- Standalone iOS, macOS and Android apps without collections can record
  audio and read the level with [`@exact/media`](#exactmedia).
  On iOS this requires an app without Canvas drawers or `worlds`.
- Standalone iOS apps without collections, Canvas drawers or `worlds`
  can also call `scheduleLocal`, `subscribePush` and `unsubscribePush`
  from [`@exact/notifications`](#exactnotifications).
- Standalone macOS apps without collections can also call `scheduleLocal`.

Standalone macOS apps and standalone iOS apps without collections, Canvas drawers or `worlds` can display a [map](#exactmaps) with MapKit.

For other device features, check the [built-ins](BUILTINS.md) or supply
an [app-owned module](AUTHORING.md) for each target.

When `exact check ios` reports `modules.send`, it names each operation
the host cannot run, even if you imported it under an alias. Adding a
grant cannot supply a missing implementation. The JSON finding groups
the related command, send and completion errors under `consequences`.

On the **web**, use the operations in the last column. “Refused” means
that no Contract call from that package passes the web target check.
An explicit platform exclusion gives `contract-module-target-unsupported`.
Check each package's entry for browser requirements.

| Package | Declared purpose | On the web |
|---|---|---|
| [`@exact/auth-session`](#exactauth-session) | Sign in through the system browser | `openAuthSession` |
| [`@exact/background`](#exactbackground) | Recurring and one-shot background sync | Refused |
| [`@exact/clipboard`](#exactclipboard) | Read and write the clipboard | `readText`, `writeText`, `writeHtml` |
| [`@exact/device`](#exactdevice) | Device and network details | `getInfo`, `getNetwork` |
| [`@exact/in-app-browser`](#exactin-app-browser) | Read a link in the system browser | `openBrowser` |
| [`@exact/keyboard`](#exactkeyboard) | Hide the software keyboard | `dismiss` |
| [`@exact/local-auth`](#exactlocal-auth) | Biometric or passcode check | Refused |
| [`@exact/local-server`](#exactlocal-server) | Listen on a local port | Refused |
| [`@exact/maps`](#exactmaps) | Pan and zoom a map and read its bounds | Refused |
| [`@exact/media`](#exactmedia) | Record audio and take photos | `startAudioRecording`, `stopAudioRecording`, `audioLevel`, `takePhoto` |
| [`@exact/notifications`](#exactnotifications) | Local reminders and iOS push registration | `scheduleLocal` |
| [`@exact/oauth`](#exactoauth) | OAuth 2.0 and OpenID Connect | Refused |
| [`@exact/photos`](#exactphotos) | Pick photos and videos | `pickMedia` |
| [`@exact/sign-in`](#exactsign-in) | Sign in with Apple or Google | `signInWithApple` and `signInWithGoogle` with the provider's SDK, plus `getAppleCredentialState` |
| [`@exact/webview`](#exactwebview) | Web view storage partitions | Refused |

Contract imports operations, result shapes, the `Map` view from
`@exact/maps` and the `audioLevel` stream from `@exact/media`.
For other standard streams and views, such as `networkChanges` or
`Viewfinder`, `exact check` reports
`contract-module-stream-unsupported` or
`contract-module-view-unsupported`. `app.ts` cannot call a standard
package: the web build refuses the import with `web.static-required`.

## Add a package

Name the package under `packages` in `app.json`. Add the grants that the
operations you call require under `grants`.

```json
{
  "app": { "id": "com.example.notes", "name": "Notes" },
  "packages": ["@exact/clipboard"],
  "grants": ["clipboard.read", "clipboard.write"]
}
```

Put a package's settings under `config`, keyed by the package name.
For example, a web app that signs in with Google needs its client ID.

```json
{
  "app": { "id": "com.example.notes", "name": "Notes" },
  "packages": ["@exact/sign-in"],
  "grants": ["signin.google"],
  "config": {
    "@exact/sign-in": { "google.serverClientId": "1234-abcd.apps.googleusercontent.com" }
  }
}
```

`packages` lists the standard packages and the [app-owned
modules](AUTHORING.md) that Contract imports. The separate `modules` key
names code that the app ships in its own `modules/` folder, such as a
custom view tag or the browser code for its app sources. See the [web
data guide](../web/DATA.md).

For `app.contract`, `exact check` compares the operations the app calls
with the grants, settings and permissions in `app.json`. It checks each
of `web`, `ios`, `macos`, `android` and `linux` listed under `host`, even
if the host's settings are empty. Run `exact check web`, for example,
to check only the web.

If the entry file has another name or none of those hosts is configured,
plain `exact check` can miss a required grant. Name the target you plan
to build. With no target, `exact check --strict` also checks the preview
used by `exact open` and `exact test`.

| Diagnostic | Cause |
|---|---|
| `manifest-package-unlisted` | Contract imports a package that `packages` does not list. |
| `manifest-package-unused` | `packages` lists a package that no Contract file imports. |
| `manifest-grant-missing` | A called operation needs a grant that `grants` does not list. |
| `manifest-config-missing` | A called operation needs a `config` value that is missing or empty. |
| `manifest-usage-description-missing` | An Apple target needs a usage description under `apple.permissions`. |
| `manifest-android-permission-missing` | Android needs a permission under `permissions`. |
| `contract-module-target-unsupported` | The package does not run on the selected target. |

## Call an operation

This example reads device information on the web. Import the operations
and result shapes you need with `use`. Send an operation that returns a
value to a mutation. The mutation's `then`
action runs after a successful reply. Call an operation that returns
nothing as a statement. Pass options by name.

```contract
use getInfo, DeviceInfo from "@exact/device"

component App:
  state summary = "Not read"
  mutation info as shape DeviceInfo then show
  action read:
    send info = getInfo()
  action show:
    match info:
      some(value):
        summary = value.os + " on " + value.arch
      none:
        summary = "No reply"
  view:
    column:
      button "Read device" press=read
      text (failed(info) ? "Read failed" : summary)
```

A refused or failed call leaves the mutation failed. Read its code with
`match failure(info) { case some(x) => x.code, case none => "" }`.

## Packages

The tables list all declared operations, including those a host refuses.
Each row includes the grants of the part of the package it belongs to.

### `@exact/auth-session`

Web only. Opens a sign-in page in a popup and returns the callback URL
after checking the `state` value.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `openAuthSession` | `url: string`, `callback: string`, `state: string`, `ephemeral?: bool` | `AuthResult` | `auth.callback` |

`AuthResult` is `{ callbackUrl: string, ephemeral: bool }`. The `url` must
use `https`, or `http` on a loopback address. On the web, also list the
callback in `grants` as `"auth.callback <callback URL>"`, or the call
fails with `GrantDenied`.

### `@exact/background`

All five targets refuse these Contract calls. Separately, a standalone
iOS build can register [background tasks](../contract/reference/APP-JSON.md#system-integration)
from `background_tasks` in `app.json`. Registration does not make
`registerSync` or `requestSync` callable.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `queryAvailability` | none | `BackgroundAvailability` | `background.sync` |
| `registerSync` | `taskId: string`, `minIntervalMs: number` | `bool` | `background.sync` |
| `requestSync` | `taskId: string`, `minDelayMs?: number` | `bool` | `background.sync` |
| `unregisterSync` | `taskId: string` | `bool` | `background.sync` |
| `enqueueTransfer` | `transferId: string`, `url: string` | `TransferReceipt` | `background.transfer`, `net.fetch` for the origin of `url` |

`BackgroundAvailability` is
`{ supported: bool, lifetime: "system-relaunch" | "while-running" | "none", minRecurringIntervalMs?: number, reason?: string }`.
`TransferReceipt` is `{ transferId: string, bytesTransferred: number }`.
Android and the web exclude `enqueueTransfer` with
`contract-module-target-unsupported`. On iOS, macOS and Linux the check
reports `manifest-grant-scope-owed` because the manifest cannot scope a
standard package grant to an origin.

### `@exact/clipboard`

All five targets accept `writeText` as a statement. Only the web also
supports `readText` and `writeHtml`. The latter sanitizes the HTML,
writes it and returns the sanitized HTML.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `readText` | none | `ClipboardText` | `clipboard.read` |
| `writeText` | `text: string` | none | `clipboard.write` |
| `writeHtml` | `html: string` | `string` | `clipboard.write` |
| `writePng` | `png: bytes` | none | `clipboard.write` |

`ClipboardText` is `{ text: string? }`, with no text when the clipboard
is empty. Call `readText` from an action that a person starts, such as a
button press. All five targets refuse the `writePng` import with
`contract-module-bytes` because Contract cannot pass its `bytes` argument.

### `@exact/device`

Web only. Reads details about the device and its network connection.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `getInfo` | none | `DeviceInfo` | none |
| `getNetwork` | none | `NetworkState` | none |

`DeviceInfo` is `{ os: string, arch: string, logicalCpus: number }`. On
the web, `os` is `"web"`. `NetworkState` is `{ connection: string,
isInternetReachable: bool?, saveData: bool }`, where `connection` is
`"unknown"`, `"none"`, `"wifi"`, `"cellular"` or `"ethernet"`.

### `@exact/in-app-browser`

Add `"@exact/in-app-browser"` to `packages` in `app.json`. Call
`openBrowser` directly from a press with an absolute `http` or `https`
URL of up to 4096 UTF-8 bytes.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `openBrowser` | `url: string` | `BrowserResult` | none |

`BrowserResult` is `{ dismissed: bool }`. On iOS, a Safari sheet opens
over the calling screen. Android uses the default browser if it supports
Custom Tabs, or another installed Custom Tabs provider. Closing the sheet
or tab returns `dismissed: true`.
Cancelling the call closes the presentation without a reply.

On the web, the call opens a new tab and returns `dismissed: true` when
the tab closes. A site's opener policy can cut the connection earlier.
The app then sees the tab as closed. Cancelling stops the wait and asks
the browser to close the tab. The browser may keep a cross-origin tab open.
On macOS the default browser takes over. The call returns
`dismissed: false` as soon as the browser accepts the URL.

An invalid URL, missing browser or blocked popup fails the mutation.

```contract
use openBrowser, BrowserResult from "@exact/in-app-browser"
component App:
  mutation reader as shape BrowserResult
  derive done = match reader { case some(r) => r.dismissed, case none => false }
  action read:
    send reader = openBrowser(url="https://example.org/")
  view:
    column:
      button "Source" press=read testId="source"
      text (failed(reader) ? "Failed" : done ? "Dismissed" : "Ready") testId="status"
```

In `app.test.contract`, supply the reply before the press.

```contract
test "Dismiss":
  answer call "openBrowser" with {"dismissed":true}
  tap "source"
  expect text "status" == "Dismissed"
```

### `@exact/keyboard`

Web only. Removes focus from a text field in the app.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `dismiss` | none | none | none |

### `@exact/local-auth`

All five targets refuse the biometric and device passcode operations.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `canAuthenticate` | none | `LocalAuthCapabilities` | `local-auth` |
| `authenticate` | `reason: string` | `bool` | `local-auth` |

`LocalAuthCapabilities` is `{ biometry: string, canProtectSecrets: bool }`,
where `biometry` is `"none"`, `"weak-class2"` or `"strong-class3"`.

### `@exact/local-server`

All five targets refuse the listener operations.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `bindLoopback` | `host: string`, `port: number` | `ListenerInfo` | `net.listen.loopback` |
| `bindUnixSocket` | `path: string` | `ListenerInfo` | `ipc.listen` |
| `closeListener` | `listenerId: number` | `bool` | `net.listen.loopback` |

`ListenerInfo` is `{ listenerId: number, address: string }`. `host` is
`127.0.0.1`, `::1` or `localhost`, and port `0` picks a free port.

### `@exact/maps`

Add `"packages": ["@exact/maps"]` to `app.json`. On iOS and macOS,
`map` displays a MapKit view. It needs no API key or location permission.
For the iOS simulator, build a standalone app with `exact build ios --sdk simulator`.
The prebuilt host used by `exact dev ios` cannot load the map provider.
Other targets refuse any import from `@exact/maps`, including a type alone.
To draw routes and areas under tappable markers on the web,
[install the app-owned maps view](AUTHORING.md#draw-routes-and-areas-on-the-web).

```contract
use Map, MapCenter, MapRegion from "@exact/maps"

component App:
  state north = 0
  action moved(region: MapRegion):
    north = region.bounds.north
  view:
    column:
      map center=MapCenter(latitude=37.78, longitude=-122.42) zoom=12 width="100%" height=320 onregionchange=moved
      text `North: ${north}`
```

Give the map a width and height. The center uses degrees. Each increase
of one in `zoom` doubles the scale. Both the requested and reported zoom
are clamped to the range 0 to 22. MapKit may limit the scale further.

After a pan, pinch or camera update settles, `onregionchange` receives
the visible `center` and `bounds` along with `zoom`. The bounds have `north`,
`south`, `east` and `west` in degrees. When the map crosses the
antimeridian, `east` is less than `west`.

The camera moves only when you change `center` or `zoom`, so filtering
places preserves a pan. To recenter, bind both values to state, update
them from each settled region, then set them to the starting values.

### `@exact/media`

Records audio from the microphone and takes photos with the camera. The
web runs all three operations. Standalone iOS, Android and macOS apps
can use the two audio operations [where packages run](#where-packages-run).
All four hosts support the [`audioLevel` stream](#show-a-live-recording-level).

| Operation | Options | Result | Grants |
|---|---|---|---|
| `startAudioRecording` | none | none | `media.microphone` |
| `stopAudioRecording` | none | `RecordingOutput` | `media.microphone` |
| `takePhoto` | none | `string` | `media.camera` |

`RecordingOutput` is `{ durationMs: number, fragmentedMp4: bool, path: string? }`.
On iOS and the web, match `result.path` and pass the string in `some(path)` to a
`local/` provider. Each finished clip has its own `app:/tmp/` file.
Cancelling before the microphone opens yields no file.

Declare `requires fs.read` in the provider's `module.contract` and add
`"fs.read app:/tmp"` to the app's `grants`. To discard a clip, declare `requires fs.write` and
grant `"fs.write app:/tmp"`. Each read returns a fresh copy. The session
deletes any remaining clips when it ends.

- On iOS, add `apple.permissions.NSMicrophoneUsageDescription` to
  `app.json` and start recording from a foreground user action. Capture
  stops after ten minutes or when iOS interrupts it. Call
  `stopAudioRecording()` to finish early or collect the finished clip
  before starting another. Its duration comes from the audio frames.
  An interruption can leave a shorter clip. If the encoder fails or
  the file has no frames, the call fails.
  In the Swift provider, use `try await self.context.readFile(path, for: call)`
  for the bytes and `try await self.context.removeFile(path, for: call)`
  to discard them. Pass the operation's `CallContext` as `call`.
- On the web, use `await storage.fs.readFile(path)` and
  `await storage.fs.rm(path)` in `implementation({storage})`.

`takePhoto` returns a `blob:` URL for the photo. It fails with
`CameraUnavailable` when the browser refuses camera access or finds no
camera.

#### Show a live recording level

Add `@exact/media` to `packages` and `media.microphone` to `grants`.
Explain the microphone use in `apple.permissions.NSMicrophoneUsageDescription`
on iOS and macOS and in `permissions["android.permission.RECORD_AUDIO"]`
on Android. Start recording from a foreground button press.

`audioLevel()` reads the recorder's linear peak amplitude every 60 ms.
Silence is 0 and full scale is 1. A slow view gets the latest peak.
Subscribing never opens the microphone. Stopping returns the level to 0.
Cancelling the resource stops observation and leaves the recording alone.
If the browser blocks Web Audio, the level resource fails and the recorder
can still finish the clip.

The voice meter keeps the last 28 readings. Each tick keeps at most 27 old
bars and adds the latest peak. Starting a new recording clears the old bars.

```contract
use audioLevel, startAudioRecording, stopAudioRecording, RecordingOutput from "@exact/media"

component App:
  resource level = audioLevel() as shape number
  mutation clip as shape RecordingOutput
  state active = false
  state bars: number[28] = []
  action record:
    bars = []
    active = true
    startAudioRecording()
  action stop:
    active = false
    send clip = stopAudioRecording()
  action sample:
    bars = bars.slice(-27).concat([level])
  task history when active:
    every(60, sample)
  view:
    column:
      button "Record" disabled=active press=record
      button "Stop" disabled=(!active) press=stop
      text `Level ${level}`
      row testId="bars" align-items="center" gap=2 height=60:
        for peak, i in bars key=i:
          row width=6 height=max(2, peak * 60) background-color="AccentColor"
```

### `@exact/notifications`

The web supports `scheduleLocal`, as do standalone macOS apps without
collections. Standalone iOS apps without collections, Canvas drawers or
`worlds` support both `scheduleLocal` and registration with Apple Push
Notification service (APNs).

| Operation | Options | Result | Grants |
|---|---|---|---|
| `scheduleLocal` | `id: string`, `title: string`, optional `body: string` and `requestPermission: bool` | none | `notifications.deliver` |
| `subscribePush` | none | `PushSubscription` | `notifications.push` |
| `unsubscribePush` | none | none | `notifications.push` |

`PushSubscription` is `{ token: string, apnsEnvironment: string? }`.

Add `@exact/notifications` to `packages` and `notifications.deliver` to
`grants` in `app.json`. To ask for permission and show a notification,
call the operation directly from a button press.

```contract
use scheduleLocal from "@exact/notifications"
component App:
  action remind:
    scheduleLocal(id="review", title="Read", body="Chapter 3", requestPermission=true)
  view:
    button "Notify" press=remind
```

The body can use up to 4096 UTF-8 bytes. Omit `requestPermission` to post
without asking. The person can change a prior denial in system or site
settings. On the web, use a [secure context](https://developer.mozilla.org/en-US/docs/Web/API/Notification/requestPermission_static)
with support for page notifications. Apple uses the app's
[notification authorization](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/requestauthorization%28options%3Acompletionhandler%3A%29).
The notification belongs to the current session. Closing it removes
the notifications it posted.

In `exact test`, put `prefer permission.notifications granted` or
`prefer permission.notifications denied` before the step that calls
`scheduleLocal`. Put the preference above the first test to set a default
for the file. A denial fails the call with `PermissionDenied`. You can
also supply a reply with `answer call "scheduleLocal" with null` or
`fail call "scheduleLocal" as unavailable times 1`. Without a preference
or a reply, the test fails when the app calls `scheduleLocal`.

For remote notifications on iOS, enable push on the app identifier,
use a matching provisioning profile and add `notifications.push` to
`grants`. Request registration from a button press.

```contract
use PushSubscription, subscribePush, unsubscribePush from "@exact/notifications"
component Alerts:
  mutation registered as shape PushSubscription
  action enable:
    send registered = subscribePush()
  action disable:
    unsubscribePush()
  view:
    column:
      button "Enable alerts" press=enable
      button "Stop alerts" press=disable
```

Send the returned hex token and `apnsEnvironment` to your service
over HTTPS. The development build uses `sandbox` and a distribution
build uses `production`. Refresh registration on subsequent launches.
Unregistering applies to the app on this device. Remove the token
from your server when the user opts out. The OS delivers visible alerts.
Silent background wakes and notification actions are outside this API.
See [Registering your app with APNs](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns).

### `@exact/oauth`

All five targets refuse the OAuth sign-in and refresh operations.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `signIn` | `issuer: string` | `TokenBundle` | `net.fetch` for the origin of `issuer` |
| `refresh` | none | `TokenBundle` | `net.fetch` for the issuer's origin |

`TokenBundle` is `{ accessToken: string, expiresAtSecs: number }`.
`exact check` refuses both operations on every target with
`manifest-grant-scope-owed`, because `app.json` cannot yet scope a grant
to an origin. For an app that signs in to its own backend, see the
[account sign-in](BUILTINS.md#sign-in-to-an-account) built-ins.

### `@exact/photos`

On the web, use `pickMedia` to let the user choose photos and videos.
The browser picker returns only the selected files. `exact check web`
refuses `queryLibrary` even with the `photos.library` grant. The four
native targets refuse both calls.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `pickMedia` | none | `PhotoAsset[]` | none |
| `queryLibrary` | none | `PhotoAsset[]` | `photos.library` |

`PhotoAsset` is `{ id: string, kind: string }`, where `kind` is `"image"`
or `"video"`. `pickMedia` opens the system picker and needs no grant. Call
it from an action that a person starts. Closing the picker without choosing
a file fails the call with `Cancelled`.

On iOS, if the images are in Files, use
`input type="file" accept="image/*" multiple change=picked aria-label="Choose images"`.
The document picker passes the selected files to
`action picked(files: Picked[])`. To respond when a person cancels the
picker, add `cancel=stop` to the input and declare `action stop` without
parameters. The Photos library needs a separate picker.

### `@exact/sign-in`

Web only. The sign-in operations return an identity token for the app's
server.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `signInWithApple` | `nonce: string` | `SignInCredential` | `signin.apple` |
| `getAppleCredentialState` | `userId: string` | `enum<"authorized", "revoked", "not-found", "transferred">` | `signin.apple` |
| `signInWithGoogle` | `nonce: string` | `SignInCredential` | `signin.google` |

`SignInCredential` is `{ provider: string, identityToken: string,
userId: string }`, where `provider` is `"apple"` or `"google"`. Pass a new
nonce of 16 to 256 bytes to each sign-in. The Apple operations need
`apple.clientId` under `config["@exact/sign-in"]`, and the Google operation
needs `google.serverClientId` in the same object.

On the web, load Sign in with Apple JS (`AppleID.auth`) or Google Identity
Services (`google.accounts.id`) before calling the corresponding operation.
The page includes the client ID for each provider the app uses. A sign-in
call fails with `Unavailable` if its SDK is missing, and with `Cancelled`
when the person closes the provider's prompt.
`getAppleCredentialState` reports `"authorized"` for a user who signed in
with Apple in this session and `"not-found"` for an unknown user.

### `@exact/webview`

All five targets refuse the storage partition operations.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `listPartitions` | none | `PartitionSummary[]` | `webview.partition.admin`, `webview.partition.attach` |
| `deletePartition` | `partitionId: string` | none | `webview.partition.admin`, `webview.partition.attach` |

`PartitionSummary` is `{ partitionId: string }`. The package's `WebView`
view cannot be imported from Contract.

## Features without a standard package

The Exact 2 docs name packages that are not in this list, such as
`@exact/geolocation`, `@exact/contacts`, `@exact/calendar`,
`@exact/health`, `@exact/nfc`, `@exact/passkeys`, `@exact/payments`,
`@exact/purchases`, `@exact/push`, `@exact/speech-recognition` and
`@exact/widgets`. `exact check` refuses an import from one of them with
`contract-use-standard-unavailable`. Build an [app-owned
module](AUTHORING.md) for one of these features.
