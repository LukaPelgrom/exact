# Pitfalls

Each entry starts with what you see, then gives the cause and the fix. Most of these apps pass `exact check`, so look here when an app builds but does something you didn't expect. For an error or a warning with an ID, look it up in the [compiler diagnostics](../../@main/contract/reference/DIAGNOSTICS.md).

- [Layout](#layout): titles, photos, overlays and safe areas
- [Lists and scrolling](#lists-and-scrolling): row state, scrolling to a row and lists on the web
- [Native presentation and navigation (iOS)](#native-presentation-and-navigation-ios): the navigation bar, Back and sheets
- [Actions](#actions): timers, failed actions and child state
- [Input](#input): dialogs, Enter, text fields and keys
- [Drag handles](#drag-handles): photos that don't move or spring back
- [Access hatches](#access-hatches): UIKit code behind an element
- [Websites](#websites): what the static web build refuses
- [Driving and testing](#driving-and-testing): what a test can't see

For a Rust game, see [Game pitfalls](game-pitfalls.md). To bring an app from another platform, see [Port a mobile app](porting.md).

## Layout

### A long title pushes its neighbour off the row

A flex item is at least as wide as its content. With `flex=1` on a `column`, a title inside it that can't wrap keeps its full width and moves the time past the edge. Add `min-width=0` to the `column`.

```contract
component App:
  view:
    row width="100%" gap=8:
      column flex=1 min-width=0:
        text "A long title that ends in an ellipsis" white-space="nowrap" overflow="hidden" text-overflow="ellipsis"
      text "12:00"
```

### A photo squeezes out the column beside it

An `image` with no size takes the size of its file, so a photo 900 pixels wide makes its column at least that wide. Give the image a size, set `min-width=0` on its column and let `object-fit` crop it.

```contract
component App:
  view:
    row width="100%" height=160 gap=8:
      column flex=1 min-width=0:
        image "https://example.com/photo.jpg" alt="The lake at dawn" width="100%" height="100%" object-fit="cover"
      column flex=1:
        text "The lake at dawn"
```

`exact test` doesn't decode images, so `expect layout` can pass while the photo covers the row on a phone.

### A background hides the text in front of it

An element with `position="absolute"` is drawn above siblings that have no `position`, even siblings that come later in the file. Set `position="relative"` on the text.

```contract
component App:
  view:
    box position="relative" height=80:
      box position="absolute" inset=0 background-color="-exact-system-orange"
      text "Sale ends today" position="relative"
```

### An overlay covers the whole screen

`position="absolute"` with `inset=0` fills the nearest ancestor that has a `position`. When no ancestor has one, that is the whole screen. Set `position="relative"` on the card or row that the overlay belongs to.

### A fixed width shrinks to the text inside

`flex=0` sets the starting size to zero, so `width=120` has no effect and the element is only as wide as its content. Use `flex="none"` to keep the width.

### A full-width box is wider than its parent

Padding is added to a `width` of `100%`. A box with `padding=20` is 340 wide in a parent of 300. Add `box-sizing="border-box"`. The compiler warns with `lower-width-padding`.

### A scroll area doesn't scroll

A `scroll` directly inside a bounded `column` scrolls on its own. When a flex wrapper `column` sits between the bounded container and the `scroll` (such as a screen component's root `column` with `flex=1`), that wrapper is at least as tall as its content and stops the `scroll` from scrolling. Add `min-height=0` to the wrapper `column`. The compiler warns about this layout with `lower-scroll-grows`.

### A safe-area inset is zero inside a route

On iOS and Android, the default `viewport-fit="auto"` lays out routes inside the safe area and leaves `env(safe-area-inset-top)` at 0. Omit extra padding on an ordinary route. To draw behind the bars and read the [window insets](styles.md#safe-areas-and-layout-regions) with `env()`, set `viewport-fit="cover"` on the root element.

`var(--exact-safe-area-inset-top)` measures the remaining overlap at this box. It reads zero if the route has already cleared the bar, the box is below the safe edge or it sits inside a `scroll`. To supply your own top padding, set `-exact-safe-area-ignore="container top"` on the route. The web build accepts this setting but ignores it. In a test, `prefer safe-area "47 0 34 0"` sets the top inset to 47 and the bottom to 34.

## Lists and scrolling

### A row's state moves to another row

A `for` keeps each row's state by its `key`. If the key is the row's position, removing the first row gives its state to the row that takes its place. Use a value that stays with the record, such as its ID. The compiler warns with `lower-key-position`.

```contract
component App:
  state items: string[8] = ["Milk", "Eggs", "Bread"]
  action removeFirst:
    items = items.slice(1)
  view:
    column:
      button "Remove the first" press=removeFirst
      for item in items key=item:
        Item(name=item)

component Item(name: string):
  state likes = 0
  action like:
    likes = likes + 1
  view:
    button `${name}: ${likes}` press=like
```

### "Back to top" works only once

`scrollTop=y` moves the scroller when `y` changes. After the person scrolls by hand, `y` is still 0, so setting it to 0 again does nothing. Call `scrollIntoView` in the action, which moves the scroller every time.

### Scrolling to a row does nothing

A virtualized list draws only the rows near the screen, so `scrollIntoView("row-80")` finds no element when row 80 isn't drawn. Pass the list's `id` and the row's key.

```contract
component App:
  state rows: number[200] = range(200)
  action jump:
    scrollIntoView("rows", 80)
  action top:
    scrollIntoView("rows", 0)
  view:
    column:
      button "Go to row 80" press=jump
      button "Back to top" press=top
      list id="rows" virtualized=true height=300 estimated-item-height=48:
        for r in rows key=r:
          row height=48:
            text `Row ${r}`
```

### A list passes on iOS and fails on the web

The web refuses a `list` with a `for` unless it is virtualized, and both the web and Linux refuse `delete` on a row. For an app that ships to those hosts, repeat the rows in a `column` or use `list virtualized=true`, and give each row a Delete button. [Long and grouped lists](interactions.md#long-and-grouped-lists) shows what each host draws.

### Rows in a closed dialog still use memory

A closed `dialog` keeps its content, so a `for` inside it makes every row before anyone opens it. Put the rows under an `if` on a state that the opening action sets, and clear the state in the dialog's `close` action.

## Native presentation and navigation (iOS)

### The navigation bar has no title

Place the `header` first inside the element with the route's `navigationKey`. A document `head` can precede it. With a banner above the `header`, the bar shows the Back button alone and the title is drawn in the page. The app compiles without a warning. Put the banner after the `header`.

```contract
routes nav:
  home "/":
    note "/note"
  notfound render=build

component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            header:
              text "Notes" role="heading" aria-level=1
            link "Open the note" href=path("note")
        if e.name == "note":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            header:
              text "Shopping" role="heading" aria-level=2
            text "You are offline" role="status"
            text "Milk, eggs"
```

If the `header` is inside another `column`, the bar loses its title in the same way. The compiler reports that case with `lower-header-nested`.

### Two screens are drawn on top of each other

The root names the screen on top with ``navigationKey=`${top(nav).id}` ``, and each screen needs its own entry's ID to match it. A fixed key such as `navigationKey="note"` never matches. iOS then draws the new screen over the bar and the content of the one below. Use `` `${e.id}` `` for each screen in `stack(nav)`. The compiler warns with `lower-navigation-key`.

### Buttons push the title out of the bar

With four buttons in the `header`, an iPhone draws all four and leaves out the title. Keep the main action in the bar and move the others to a [menu](interactions.md#dialogs-menus-and-sheets).

### Back ignores the Cancel button

`navigationBack` takes the `id` of a control, not the name of an action or a `testId`. The control must also be enabled and in the active route or outside every route. Otherwise Back falls back to the root's `navigate` handler, or to the router's Back, and skips your action. Give the button the ID, as in `button id="close" press=cancel`, and write `navigationBack="close"` on the root. The compiler warns when no element has that ID (`lower-navigation-back-id`).

### A box with `role="dialog"` doesn't open as a sheet

`role="dialog"` or `role="alertdialog"` on a `box` or `column` is only a label: the element is drawn in place with no iOS sheet, no Escape to close it, and no focus kept inside it. For a form or editor, use a route with `navigationPresentation="modal"`. For a confirmation of text and buttons, use `dialog role="alertdialog"` opened with `showModal`. The compiler warns with `lower-dialog-role`.

### `replace` leaves the first screen open

The first screen in a stack stays its root route, so `replace` with another route changes nothing there. Use `reset(nav, "/done")` to start a new stack after sign-in or onboarding. The compiler warns with `lower-replace-root`.

## Actions

### The app shows the wrong component

Exact opens the first component in the file. If you put a helper above `App`, the app can pass `exact check` and open with just the helper on screen. Tests then fail to find controls in `App`. Move the root component above the helper.

### A counter of elapsed time stands still

`performanceNow()` in a `derive` or a view is read again only when something else changes. Passing time changes nothing by itself. Store the time in state from a timer.

```contract
component App:
  state seconds = 0
  task beat mount:
    every(1000, tick)
  action tick:
    seconds = seconds + 1
  view:
    text `${seconds} s`
```

`every(1000, tick)` first runs after one second, not when the screen opens. Set the starting value in the state's declaration. See [Timers](contract.md#timers) for tasks that stop and start.

### A press changes nothing

When an action fails partway, Exact undoes every write it made and keeps the state from before the press. Two causes compile without an error. One is a number that isn't finite, such as the result of `0 / 0`. The other is more than 65,536 list steps in one action. Check a divisor before you divide, and give a list a maximum length, as in `state items: Item[256] = []`. [Evaluation limits](contract.md#evaluation-limits) explains the count.

### A child component starts again when it comes back

A child's state belongs to its place in the view. When an `if` hides the child and shows it again, the engine starts its state from the declared values. A child that declares a [`task`](contract.md#timers) keeps its state, and the static web build can keep it for any child. If a value must survive, keep it in the parent and pass it down. If it must start again, set it in the action that shows the child.

## Input

### Save works but the dialog stays open

The Save button below stores the name and clears the draft. Clearing the draft also disables the button, and a disabled button's `command="close"` doesn't run. Close the dialog from the action.

```contract
component App:
  state draft = ""
  state saved = ""
  action edit(v: string):
    draft = v
  action save:
    if draft != "":
      saved = draft
      draft = ""
      close("rename")
  view:
    column:
      button "Rename" command="show-modal" commandfor="rename"
      if saved != "":
        text `Saved as ${saved}`
      dialog id="rename" aria-label="Rename":
        input value=draft input=edit submit=save aria-label="Name"
        button "Save" press=save disabled=(draft == "")
        button "Cancel" commandfor="rename" command="close"
```

### Enter in a dialog doesn't save

Enter in a text field runs the field's `submit` action. It doesn't press the Save button beside it. Give the field the same action as the button, as `submit=save` does above, and check the value in the action because Enter runs it even when the button is disabled.

### A value updates only after leaving the field

`change` on a text field runs when the person commits the text, such as by leaving the field. Use `input` for a value that must follow each key, such as a search. `exact test` hides this mistake because its `type` step runs `change` at once.

### A key or a hold does nothing on a phone

iOS sends no `keyup`. Android accepts `keydown` and `keyup` but doesn't send them, and both refuse `pointerdown`. Give every action a button and treat keys as shortcuts. For a hold, use `longpress`. [Interactions across hosts](interactions.md#gestures-and-pointer-events) lists the events that each host sends.

## Drag handles

### The photo doesn't move

A handle is only as large as its content. If its child has a `height` of `100%`, the handle's own height is 0 and no touch can land on it. Give the element that has `transformDragFor` a `width` and a `height`.

```contract
component Photo:
  state x = 0
  state y = 0
  state zoom = 1
  state clipWidth = 0
  action measure(cw: number, ch: number, pw: number, ph: number):
    clipWidth = cw
  action place(nx: number, ny: number, scale: number, vx: number, vy: number, vscale: number):
    x = nx
    y = ny
    zoom = scale
  view:
    column width="100%" height=240 overflow="hidden" padding=0 border-width=0:
      column id="photo" width="100%" height="100%" box-sizing="border-box" padding=0 border-width=0:
        translate=`${x}px ${y}px`
        scale=zoom
        column transformDragFor="photo" transformgeometry=measure transformrelease=place touch-action="none" width="100%" height="100%" aria-label="Move the photo":
          box width="100%" height="100%" background-color="AccentColor"
```

### The photo springs back when released

During the drag, the host moves the photo itself. On release, it returns to the values in state. Save `x`, `y` and the scale in the `transformrelease` action, as `place` does above. If you leave one out, that value goes back.

### Dragging one photo moves them all

Rows that share one `x` and `y` move together after a release. Keep each photo's position in its own state, and mount `transformDragFor` only for the active photo (for example, in a detail view or on one selected row). When several targets mount `transformDragFor` handles at once, the compiler warns with `lower-transform-drag-owners` because only the first valid target owns the drag and other targets' handles can stay inactive.

### A second finger on another handle does nothing

A photo follows one handle at a time. While a finger holds one of its handles, the others do nothing until that finger lifts.

### A drag passes the Android check and fails the iOS check

Give the target a unique literal `id` that matches `transformDragFor`. If no ancestor matches, two ancestors share the ID or the ID is built from a value such as ``id=`photo-${name}` ``, `exact check ios` and `exact check web` refuse the handle while `exact check android` and `exact check macos` pass. The web also checks for duplicate IDs outside the chain of ancestors.

Try the gesture on each host. macOS accepts the handle but doesn't deliver the drag, and Linux refuses this example. See [Drag handles](motion.md#drag-handles).

## Access hatches

A hatch gives your Swift code the UIKit view behind a Contract element. You mark the element with `hatch="glow"`, list the word under [`hatches` in `app.json`](../../@main/contract/reference/APP-JSON.md) and handle it in `modules/apple/`.

```contract
component App:
  view:
    main padding=24:
      box hatch="glow" data-tint="orange" padding=16:
        text "Glow"
```

```json app.json
{
  "app": { "id": "org.example.glow", "name": "Glow" },
  "hatches": { "glow": ["ios"] },
  "data": ["tint"]
}
```

```swift
import UIKit

let exactModule: ExactModule.Type = Glow.self

final class Glow: ExactModule, ExactHatchProvider {
  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    guard name == "glow" else { return }
    let color: UIColor = data["tint"] == "orange" ? .orange : .systemBlue
    view.backgroundColor = color
    view.layer.shadowColor = color.cgColor
    view.layer.shadowOpacity = 0.8
    view.layer.shadowRadius = 12
  }

  func endHatch(_ name: String, view: UIView) {
    guard name == "glow" else { return }
    view.backgroundColor = nil
    view.layer.shadowOpacity = 0
  }
}
```

### The hatch does nothing

If no Swift file is in `modules/apple/`, or if `updateHatch` skips `name`, the app draws the plain element and reports no error. If a Swift file is present and `exactModule` doesn't conform to `ExactHatchProvider`, iOS refuses the hatch at run time. A `hatch` word used in Contract without an entry under `hatches` in `app.json` fails the build with `bake-undeclared-hatch`. Every hatch word goes to your one `exactModule` class, so check `name` before changing the view.

### The web refuses a hatch that works on iOS

`"hatches": ["glow"]` claims an adapter on every host, and the web and Linux refuse the app because they have none. List only the hosts that handle the word, as in `{ "glow": ["ios"] }`. The other hosts then draw the element as written.

### `exact dev ios` refuses the Swift file

`exact dev ios` reports `dev.refused` because the prebuilt development host can't load Swift files from `modules/apple/`. [Build a standalone Simulator app](platforms/ios.md#build-a-standalone-simulator-app) to include your hatch.

### A change to the view stays after the hatch ends

`updateHatch` runs again each time the element's data changes, and `endHatch` runs when the element loses the hatch or leaves the screen. Exact doesn't undo your changes to the view. Write `updateHatch` so that running it twice has the same result as once, and reverse each change in `endHatch`.

## Websites

### An `if` in an action passes on iOS and fails on the web

On a site with routes, a simple page gets a small script that can't write state inside an `if`. `exact check web` reports `web.static-required` with `write inside a conditional arm`. Move the choice into the value.

```contract
component App:
  state count = 0
  action add:
    count = count < 3 ? count + 1 : count
  view:
    column:
      button "Add" press=add
      text `${count}`
```

The same `if` passes in an app without routes, and on a page that shows or hides something with an `if` on state that changes, because that page ships a fuller script. An unrelated edit to the view can make the error appear or go away.

### Buttons made by a loop are refused

`web.repeated-active-site` means that a simple page has a `for` with a button or a changing text in each row, and that its script can't tell the rows apart. In an app without routes, pass the row to the action, and the page ships the script that supports them.

```contract
component App:
  state size = "Small"
  action pick(v: string):
    size = v
  view:
    column:
      for s in ["Small", "Large"] key=s:
        button s press=pick(s)
      text size
```

If the action needs nothing from the row, or the app has routes, write each button out. For rows that come from data, change the list from an action or show part of the view with an `if` on state that changes. Move a text that is the same in each row out of the loop.

### A button can't be disabled from state

`exact check web` can refuse `disabled=(count >= 3)` on a simple page. Write the button twice with a literal `disabled` and choose one with `if`. [State-bound attributes on the web](controls.md#state-bound-attributes-on-the-web) lists the attributes this affects.

### A route has no page

Add `render=build` to each route with a fixed path so the web build writes its HTML file. If you declare a `notfound` route, it also needs `render=build`. If you omit the route, Exact writes a default 404 page.

```contract
routes nav:
  home "/" Home render=build
  about "/about" About render=build
  notfound render=build

component App:
  view:
    main navigationKey=`${top(nav).id}`:
      outlet

component Home:
  view:
    link "About" href=path("about")

component About:
  view:
    text "About us"
```

## Driving and testing

### A layout test passes and the screen looks wrong

`exact test` has no host. It measures text in a monospace font and gives an image no size, so text wraps at different places and a photo takes no space. Use `expect layout` for sizes that your styles set, and look at the screen on each host for the rest.

### `exact check` passes and a control is missing

A host can accept a control that it doesn't draw yet, as Android does with a `select`. `exact check` without a host checks only the language. Run it for each host you ship, such as `exact check ios`, then compare your controls with [Which control each host draws](controls.md#which-control-each-host-draws).

### A browser test reports `unknown`

`exact test web` runs `at`, plain `tap`, `type`, `back` and `expect text`. It checks the whole case before opening a browser. If any step is unsupported, the case is `unknown` and no steps run. Test the clock, requests and layout with plain `exact test`. See [Run a file in a browser](testing.md#run-a-file-in-a-browser).

### A resource stays pending in a test

`exact test` sends no HTTP requests. Put `answer fetch` before the request it should match. For a resource that loads at launch, put the rule above the first test. If you use `before data` to check the loading screen, follow that check with `clock data` to deliver the reply. A rule added after the request affects only future requests. See [Answer requests](testing.md#answer-requests).
