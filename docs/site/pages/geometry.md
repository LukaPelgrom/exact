# Measure elements in an action

An action can read where an element is on screen and how big it is. Use it to scroll only when a row is out of view, to place a panel beside a button, or to put a toolbar over selected text.

Reach for layout first. A popover, `position="sticky"` or a grid needs no measuring, and it follows the page when the window changes size. A measured position is a number that you have to read again.

## Scroll only when a row is out of view

```contract
component App:
  state moved = 0
  action show(id: string):
    let row = frame(id)
    let port = frame("list")
    if row.y < port.y || row.y + row.height > port.y + port.height:
      scrollIntoView(id, block="nearest")
      moved = moved + 1
  view:
    column padding=16 gap=8:
      button "Show 9" press=show("row-9") testId="show-9"
      button "Show 0" press=show("row-0") testId="show-0"
      scroll id="list" height=160:
        for n in range(20) key=n.toString():
          text `Row ${n}` id=`row-${n}` height=40
      text moved.toString() testId="moved"
```

This app passes `exact check` on the web, iOS, macOS, Android and Linux.

## The functions

| Function | Returns | Hosts |
| --- | --- | --- |
| `frame(id)` | The element's box as the person sees it, with scrolling and transforms applied | All five |
| `measure("id")` | The element's height. See [Natural height](#natural-height). The `id` must be a literal. | All five |
| `rangeFrame(id, start, end)` | The box around some of a text field's characters | Web. macOS answers only for the current selection. |
| `querySelectorAll(selector)` | The `id`s of the elements that carry a word you declared | Web |

`elementFromPoint` and `elementsFromPoint` are in the language, and every host refuses them. To find the row under a finger, put the handler on the row.

`frame`, `measure` and `rangeFrame` return a `Geometry`:

| Field | Type | Meaning |
| --- | --- | --- |
| `x`, `y` | `number` | The top left corner, measured from the top left of the window |
| `width`, `height` | `number` | The size, in CSS pixels on the web and points on a device |
| `unavailable` | `bool` | `true` when there is nothing to measure, and the numbers are 0 |
| `provisional` | `bool` | `true` when the browser gave `rangeFrame` an estimate |

## Rules

- **Actions only.** In a view, a `derive` or a `fn`, the compiler reports `type-geometry-outside-action`. To keep a measurement, store it in state.
- **A read sees the layout from before the action.** If an action makes a box taller and then calls `frame`, it gets the old height. Read first, then write.
- **A missing `id` does not fail.** All four numbers are 0 and `unavailable` is `true`. The compiler warns `lower-geometry-id` when nothing has a literal `id`, but not in an app that computes any of its `id`s.

## Natural height

On the web, `measure` gives the height the element would have if its `height` were `auto`, so you can open a collapsed box to its full size. On iOS, macOS, Android, Linux and in `exact test`, it gives the height the element has now. A box held at 50 pixels around 90 pixels of content measures 90 on the web and 50 elsewhere.

## Place a panel beside a button

Read the button's `frame`, store the position, and draw the panel in a root that fills the window:

```contract
component App:
  state open = false
  state x = 0
  state y = 0
  action place:
    let r = frame("more")
    x = r.x
    y = r.y + r.height + 4
    open = !open
  view:
    main position="relative" width="100%" height="100%":
      column padding=16 gap=8:
        button "More" id="more" press=place testId="more"
        text "Notes"
      if open:
        column position="absolute" left=x top=y padding=12 border="1px solid CanvasText" background-color="Canvas" testId="panel":
          text "Placed under the button"
```

It passes on all five hosts. The panel is an ordinary element, so a press outside does not close it, as it closes a [popover](interactions.md#popovers). Measure only for a layout that a popover cannot give you, or for Linux, which has menus but no other popovers.

## Put a toolbar over selected text

`selectionchange` reports the selection, and `rangeFrame` says where it is. This works on the web and macOS:

```contract
component App:
  state draft = "Meet at noon by the lake"
  state x = 0
  state y = 0
  state shown = false
  action edit(v: string):
    draft = v
  action selected(e: InputEvent):
    let r = rangeFrame("draft", e.selectionStart, e.selectionEnd)
    if r.unavailable || e.selectionStart == e.selectionEnd:
      shown = false
    else:
      x = r.x
      y = max(0, r.y - 40)
      shown = true
  view:
    main position="relative" width="100%" height="100%":
      column padding=16 padding-top=64:
        textarea id="draft" testId="draft" value=draft input=edit selectionchange=selected aria-label="Note" height=160
      if shown:
        row position="absolute" left=x top=y height=32 gap=8 testId="toolbar":
          button "Bold"
          button "Link"
```

- The offsets count UTF-16 units, as JavaScript does. Two equal offsets give the position of the caret.
- On macOS, pass the offsets from the event. Any others are `unavailable`.
- On the web, a password field is always `unavailable`.

## Find elements by a word

On the web, `querySelectorAll` lists the elements that carry a `data-*` word. Declare the word in `app.json` with `"data": ["paint"]`, and select it with `[data-paint~="accent"]`, the only form of selector it takes:

```contract
component App:
  state found = 0
  action count:
    found = querySelectorAll("[data-paint~=\"accent\"]").length
  view:
    column gap=8:
      text "Title" id="title" data-paint="accent"
      text "Link" id="link" data-paint="accent"
      button "Count accents" press=count testId="count"
      text found.toString() testId="found"
```

It returns the `id`s of the elements on screen, in page order, and skips an element that has no `id`.

## Test it

Save this test in `app.test.contract` beside the scrolling example. Run `exact test` to lay out the rows and check when the action scrolls.

```contract
test "a row below the fold scrolls into view, and a visible one stays put":
  tap "show-9"
  clock settle
  expect text "moved" == "1"
  tap "show-9"
  expect text "moved" == "1"
```

In a test, a closed popover or a `display="none"` element is not `unavailable`, as it is on the web. The test runner refuses `querySelectorAll`.
