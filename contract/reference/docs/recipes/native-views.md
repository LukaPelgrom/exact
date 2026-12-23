# Recipe: native views

Contract refuses imports of standard package views, including
`@exact/webview`'s `WebView`, on all targets. LLP 1209.003 D1 describes
the planned checkout view. For an [app-owned view](../../../../modules/AUTHORING.md#build-a-widget),
check the implementation required on each target. For a legacy tag such
as `video-view` below, list the tag under `modules` in `app.json`.
The [typed text field](#keeping-a-uikit-text-field-in-sync) uses a local package.

```text
component Clip:
  state last = ""
  action seeked(at: string):
    last = at
  view:
    column:
      video-view source="intro.mp4" message=seeked aria-label="Intro" height=180
      text last testId="last"
```

For an app-owned UIKit or AppKit view, call `events.intrinsicSize(view.intrinsicContentSize)`
from your `ExactNativeInstance` when the control has a natural size. Send both
dimensions in points. Report changes after updating props and send `.zero` to
clear the size. For example, a switch can report its natural size when created
and leave both Contract dimensions automatic. A fixed width or height still
applies. With one automatic dimension, layout uses the natural aspect ratio.

## Choosing a value on iOS

Use a native segmented control when the app only needs a change of value.
Pass the selection down as a prop and bind the change handler by name.

```text
settings-scope mode=scope change=selectScope width="100%" height=44
```

In the [UIKit module](../../../../apple/tool/tests/settings_rows/modules/apple/SettingsRows.swift),
each segment has a `UIAction` with a stable accessibility identifier. Its action
sends the key with `events.change(key)`. Read `mode` on creation and in `setProps`
so the control reflects a reset or a return from another screen. Applying the
prop must leave the change handler silent.

Tapping the selected segment again leaves the value unchanged. Keep individual
buttons when a second press should run an action, such as scrolling back to the top.

## Keeping a UIKit text field in sync

A typed view's `update(_ props: Props)` receives only the props you declare.
Have Swift increment `serial` for every edit, even when the text stays the
same. Contract returns the last accepted serial as `ack`. For an intentional
replacement, Contract increments `epoch` and starts the count over. This
works even when Clear resets an already empty field.

Add `"local/search"` to `packages` in `app.json`. Declare the view in
`modules/search/module.contract`.

```contract modules/search/module.contract
type Edit = { epoch: number, serial: number, text: string }

module:
  view query-field:
    prop epoch: number
    prop ack: number
    prop query: string
    event edited(edit: Edit)
```

In `app.contract`, accept only newer edits from the current epoch. Update
`query` and `ack` in the same action. For an asynchronous search, save
`(epoch, ack)` with the request. Show the result only if both numbers
still match when it returns.

**Targets** iOS

```contract app.contract
use Edit, query-field from "local/search"

component App:
  state epoch = 0
  state ack = 0
  state query = ""
  action accept(edit: Edit):
    if edit.epoch == epoch && edit.serial > ack:
      query = edit.text
      ack = edit.serial
  action clear:
    epoch = epoch + 1
    ack = 0
    query = ""
  view:
    column:
      query-field epoch=epoch ack=ack query=query edited=accept width="100%" height=44
      button "Clear" press=clear
```

In `modules/search/ios/Search.swift`, compare the epoch first. After Swift
sends `(0, 2)`, ignore both the late `(0, 1)` and the echo `(0, 2)`. Writing
the echo back can move the caret. Accept the reset `(1, 0)` even while the
field has focus.

If UIKit has marked text, keep only the latest reset and suppress edits
from the old conversion until the mark clears. Check again in `unmarkText()`
because conversion can finish without a text change.

```swift modules/search/ios/Search.swift
import ExactAppModules
import UIKit

final class SearchModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [Search.tag: Search.factory { _, events in Search(events: events) }]
  }
}

private final class Search: LocalSearch_QueryField {
  private let field = QueryField()
  private var epoch = -1.0
  private var serial = 0.0
  override var view: UIView { field }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    field.placeholder = "Search"
    field.addTarget(self, action: #selector(edited), for: .editingChanged)
    field.addTarget(field, action: #selector(QueryField.applyReset), for: .editingDidEnd)
  }

  override func update(_ props: Props) {
    guard (props.epoch, props.ack) > (epoch, serial) else { return }
    epoch = props.epoch
    serial = props.ack
    field.pendingReset = props.query
    field.applyReset()
  }

  @objc private func edited() {
    if field.pendingReset != nil {
      field.applyReset()
      return
    }
    serial += 1
    do {
      try emitEdited(Edit(epoch: epoch, serial: serial, text: field.text ?? ""))
    } catch {
      NSLog("Could not send the search edit: %@", error.localizedDescription)
    }
  }

  override func destroy() {
    field.removeTarget(self, action: #selector(edited), for: .editingChanged)
    field.resignFirstResponder()
  }
}

private final class QueryField: UITextField {
  var pendingReset: String?

  @objc func applyReset() {
    guard let pendingReset, markedTextRange == nil else { return }
    text = pendingReset
    self.pendingReset = nil
  }

  override func unmarkText() {
    super.unmarkText()
    applyReset()
  }
}
```

The first update restores the text and both numbers on a new mount.
If your editor tracks phonetic readings, add a `reading` field to `Edit`
and call `edited()` when only the reading changes. Return the reading
alongside `query` so a new mount can restore both.

## Matching delayed events to a page load

The [hosted page](../../../../modules/AUTHORING.md#show-a-hosted-page-on-ios)
can start loading B while WebKit still has a callback for A. Exact drops
events from retired mounts, but a change of URL can reuse the same widget.
In `navigationFailed=showError(selectedID)`, Contract reads
`selectedID` when it dispatches the event. By then it can be B, even if
Swift emitted the event while A was current.

Give each load its own number. Add `"local/hosted-page"` to `packages` in
`app.json`. In `modules/hosted-page/module.contract`, send the number to
Swift as a prop and return it with the failure.

```contract modules/hosted-page/module.contract
type PageFailure = { reason: string, requestID: number }

module:
  view hosted-page:
    prop url: string
    prop requestID: number
    event navigationFailed(failure: PageFailure)
```

This excerpt requires an existing Swift implementation of `hosted-page`.
The fragments below do not form a standalone app.

In `app.contract`, increment the number on every selection or retry,
including a return to the same URL. Leave it alone for a tint change.
Check the number before applying the event.

```fragment app.contract
use hosted-page, PageFailure from "local/hosted-page"

component App:
  state pageURL = "https://example.com/a"
  state requestID = 1
  state message = ""
  action openPage(url: string):
    pageURL = url
    requestID = requestID + 1
    message = ""
  action reportFailure(failure: PageFailure):
    if failure.requestID == requestID:
      message = failure.reason
  view:
    column:
      hosted-page url=pageURL
        requestID=requestID
        navigationFailed=reportFailure
        width="100%"
        height=300
      text message
      button "A" press=openPage("https://example.com/a")
      button "B" press=openPage("https://example.com/b")
```

In the Swift widget, keep the number with the `WKNavigation` returned by
`load`. Apply appearance changes before the guard in `update`. Here
`page` is the widget's `WKWebView`. Supply a `checkedRequest(for:)`
helper that returns a `URLRequest` only for origins your app allows.

```swift
private var requestID: Double?
private var navigation: WKNavigation?

override func update(_ props: Props) throws {
  guard props.requestID != requestID else { return }
  navigation = nil
  page.stopLoading()
  requestID = props.requestID
  navigation = page.load(try checkedRequest(for: props.url))
}

func reportFailure(_ callback: WKNavigation?, reason: String) throws {
  guard let callback, callback === navigation, let requestID else { return }
  navigation = nil
  try emitNavigationFailed(PageFailure(reason: reason, requestID: requestID))
}
```

Pass the navigation from both `didFailProvisionalNavigation` and
`didFail` to `reportFailure`. Clear `navigation` before stopping the load
in `destroy()`. The identity check rejects a callback from the first A
after a switch to B and back to A. The Contract check catches a failure
that already left Swift. Use the same two checks for delayed success events.

## Activating an iOS settings row

An app can register an inset-grouped `UITableView` as a native view. Give the table
its own scrolling area. In `tableView(_:didSelectRowAt:)`, clear the selection
and send the stable row key with `events.message(key)`. Send a message on each
activation, including the same row after Back. Contract's message handler maps
known keys to routes. It leaves the stack alone for an unknown key.

The [settings-row fixture](../../../../apple/tool/tests/settings_rows/app.contract)
shows the route handler. Its [UIKit module](../../../../apple/tool/tests/settings_rows/modules/apple/SettingsRows.swift)
owns the cells and removes the delegate when the instance retires. Run its
touch check on a Mac with the iOS simulator:

```sh
cargo test -p exact-apple-tool --test native_views settings_rows_route_each_selection_once -- --ignored
```

## App-owned views on macOS

List the custom tag in `app.json` and put its Swift implementation in `modules/apple/`.
For example, the following settings also select a startup module and one data file.
Each setting is optional.

```json
{
  "app": { "id": "org.example.gallery", "name": "Gallery" },
  "modules": ["sample-panel"],
  "launch": ["catalog"],
  "host": {
    "macos": {
      "resources": [{ "from": "data/colors.json", "to": "Resources/Gallery/colors.json" }]
    }
  }
}
```

Set `let exactModule: ExactModule.Type = GalleryModule.self`. In that subclass of
`ExactModule`, register an `ExactNativeFactory` for `"sample-panel"` in `views`.
The factory returns an `ExactNativeInstance` whose `view` is an `NSView`. Use
`setProps` to update it, `events.message(text)` to call the Contract `message`
action, and `destroy()` to cancel any ongoing work. A scrolled-out row can retire
while the window stays open. On macOS the factory normally runs after the first
scene is acknowledged. Pass `firstFrame: true` to `ExactNativeFactory` for a
lightweight control that must appear in that scene. If `setProps` throws, the
host can destroy the instance and recreate it with the latest props.

The example links `modules/catalog/apple/launch/*.swift`. Name the entry type
by capitalizing the first letter of the module name and appending `Launch`.
Give each Swift file a distinct name across the app and its modules. For a module
named `apple`, the files under `modules/apple/apple/launch/` belong to startup only.

```swift
import Foundation

enum CatalogLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    let url = Bundle.main.url(forResource: "colors", withExtension: "json",
                              subdirectory: "Gallery")
    guard url != nil else { throw CocoaError(.fileNoSuchFile) }
    return {}
  }
}
```

Launch parts run in list order on the main actor before any session opens. Start
expensive work asynchronously. Return a closure to release resources at termination
or if a later part fails. Module names must be distinct and match `[a-z][a-z0-9]*`.

Resource sources are regular files or directories relative to the app. Destinations
are relative to `Contents` and must start with `Resources/`. Choose distinct paths
outside generated files, `assets`, `webviews` and localization directories. Keep
links, configuration secrets and signing keys out of resource trees. Run
`exact check macos` to check declarations and `exact build macos` to compile the
Swift entry points.

## Package views

In the separate package runtime, native view implementations conform to `ExactNativeView` from the ABI-stable
Swift 6 runtime boundary in `modules/apple-runtime/`, separating snapshot-only synchronous
measurement from `@MainActor` command application (`P2`, `P12`):

```swift
public final class VideoViewHost: ExactNativeView, @unchecked Sendable {
    public func measure(maxWidth: Double, maxHeight: Double) -> MeasuredSize {
        MeasuredSize(width: min(maxWidth, 320), height: min(maxHeight, 180))
    }

    @MainActor
    public func apply(command: ViewCommandEnvelope) throws {
        // Apply sequenced, incarnation-checked view commands on the main actor.
    }
}
```

- **Props and events:** package views accept only their declared props and events (`exact check`
  refuses unknown attributes); app-declared module tags pass string props and standard box
  attributes and events (`press`, `change`, `hover`, `focus`, `blur`, `keydown`, `submit`,
  `load`, `message`).
- **Measurement:** `measure(maxWidth:maxHeight:)` reads only published snapshot state and never
  blocks on main or acquires a door reservation (`P2`).
- **Commands:** mutations enter `@MainActor apply(command:)` through `ViewCommandEnvelope` with
  `commandSeq`, `viewId`, `incarnation`, `requiredMountRevision`, and `ViewReplayPolicy`.
- **Sessions and driving:** drive screens containing native views via `exact dev ios` (toggle
  logs with `l`) or `exact open ios /` and `exact press ios <test-id>`.
- **Zero cost when unused (`P9`):** native view link units enter only through the generated
  registry when declared by the app.
