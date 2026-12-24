# Recipe: porting an app, a release build, splitting the work

Before the first build, set `app.id` and `app.name` in `app.json`.
To keep existing store listings, set `host.ios.bundleId` and
`host.android.applicationId` to the registered identifiers. A new identifier
leaves the old app installed on simulators or devices.
Check target admission for each platform you ship with `exact check web`,
`exact check ios`, `exact check macos`, and `exact check android`.

**Driving and comparing on iOS.** Use `exact dev ios` for live reload on an iOS
Simulator, or drive a deterministic iOS session with `exact open ios /`,
`exact press ios <test-id>`, `exact type ios <test-id> --text <value>`, and
`exact show ios` ([driving iOS](ios-driving.md)).

On Windows, `EXACT_REMOTE_IOS_HOST` affects planning only. Run iOS builds on a Mac with Xcode.

**What ships.** `exact build ios --release --plan --json` inspects release build
requirements and native blockers without downloading hosts; release iOS builds
use per-app dead-stripped catalogue linking on macOS with Xcode and emit a sidecar symbol
archive (`exact symbolicate <fault.json> --symbols <archive.json>`). For
development-flavor simulator or device bundles, `exact build ios --sdk simulator`
or `exact build ios --sdk device --unsigned` stamps a prebuilt host.
[Sign the device build externally](../../../../modules/AUTHORING.md#sign-a-development-build-for-your-iphone). On macOS,
`exact build macos --release [--dmg] [--sign-identity <id>]` produces a native
AppKit `.app` bundle (and optional `.dmg`). On the web, `exact build web --release`
or `exact --static-web build . --out dist` publishes the static bundle.

For the App Store, write `PrivacyInfo.xcprivacy` and [supply it when you package the app](../../../../docs/site/pages/platforms/ios.md#privacy-manifest-and-permission-text).
If a simulator launch is unexpectedly slow because UIKit's
accessibility runtime was left enabled, clear those defaults:

```sh
for k in AutomationEnabled AccessibilityEnabled ApplicationAccessibilityEnabled; do xcrun simctl spawn <udid> defaults delete com.apple.Accessibility $k; done
```

Time the installed bundle directly with `xcrun simctl launch --console-pty <udid> <bundle id>`
after building with `exact build ios --sdk simulator`.

**Porting music apps.** Keep the [sequencer](sequencer.md), sampler,
transport, MIDI and timed playback on Exact 2. No beta target runs them.
A `device.midi` grant only clears a warning. Contract cannot import
`@exact/media-capture` or the live `pcmTap` stream from `@exact/media`.

**Splitting a port among helpers:** commit the seam between the halves first (the shared types,
the package or source interface), then run helpers in parallel from that commit,
owning their half and stubbing none of another's. Keep test screens off branches you merge.
