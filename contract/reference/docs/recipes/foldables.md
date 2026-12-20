# Recipe: foldables

On native Duo hosts, `exactViewport()` reports `devicePosture="folded"` and
`horizontalViewportSegments=2` (book) or `verticalViewportSegments=2` (laptop).
Web pages need browser support for these signals; a feature flag alone does not
establish availability. `env(viewport-segment-<left|top|width|height> <x> <y>)`
places a box in segment `x, y`.

Start with automatic layout. The root’s `viewport-fit="auto"` is the default.
Let the host choose card spacing by omitting `cardInset` or writing
`cardInset="automatic"` on an inset-grouped list.

In a routed iOS app, declare `"hatches": {"arranged-panes": ["ios"]}` in
`app.json`. Put two direct `scroll` children in a `column hatch="arranged-panes"`.
Give each scroll view `flex=1 min-height=0 min-width=0` for the fallback layout.
When `exactViewport().arrangementAvailable` is true (iOS 27.1 or later),
UIKit chooses the split direction and the navigation bar’s safe-area adjustment.
You can also write both defaults explicitly. List `pane-layout` and
`safe-area-adjustment` in the manifest’s `data` array and set
`data-pane-layout="automatic"` and `data-safe-area-adjustment="automatic"`
on the column. Set `data-pane-layout="css"` to use your own layout on iOS.

For a custom pane, read the current segment from the window origin. The
window inset is `env(safe-area-inset-bottom)`. Inside a route or sheet,
`var(--exact-safe-area-inset-bottom)` is the clearance still needed there.
Avoid adding a window inset to content the container already protects.
Use `env(-exact-layout-margins-inset-left)` for a system margin where
the host reports it. Keep these expressions live as the window changes.

```contract
type Display = { devicePosture: string, horizontalViewportSegments: number, verticalViewportSegments: number }
component Reply:
  resource v = exactViewport() as shape Display
  derive book = v.horizontalViewportSegments == 2
  derive laptop = v.verticalViewportSegments == 2
  view:
    column viewport-fit="auto":
      text `${v.devicePosture} ${v.horizontalViewportSegments}x${v.verticalViewportSegments}` testId="status"
      column testId="pane" position="absolute" left=(book ? "env(viewport-segment-left 1 0)" : "0px") top=(laptop ? "env(viewport-segment-top 0 1)" : "0px") right=0 bottom=0:
        text "Reply"
```

Save the example as `app.contract` and the test below as `app.test.contract`.
Run `exact test` in the directory. These sizes and insets are synthetic.
Use `resize` to change displays. Angles between 0 and 180 split the long
axis into adjacent halves by default. Both endpoints are continuous.
`prefer hinge "390 24"` places a 24-point gap 390 points from the top
in portrait or the left in landscape. Rotation turns the hinge and safe
edges with the display. Check live regions and keyboard clearance on the
simulator.

```contract-test
test "fold":
  size 440x680
  prefer safe-area "19 3 12 7"
  fold 0
  expect text "status" == "continuous 1x1"
  expect layout "pane" width == 440
  resize 640x960
  fold 130
  expect layout "pane" top == 480
  prefer hinge "390 24"
  expect text "status" == "folded 1x2"
  expect layout "pane" top == 414
  rotate landscapeLeft
  expect text "status" == "folded 2x1"
  expect layout "pane" left == 414
  rotate portraitUpsideDown
  expect layout "pane" top == 570
  rotate landscapeRight
  expect layout "pane" left == 570
  reload
  expect layout "pane" width == 390
  rotate portrait
  expect layout "pane" top == 414
  fold 180
  expect text "status" == "continuous 1x1"
  expect layout "pane" height == 960
```

On a fold ([HIG](https://developer.apple.com/design/human-interface-guidelines/designing-for-iphone-duo#Dynamic-layouts),
[Apple's talk](https://developer.apple.com/videos/play/tech-talks/111463/)):

- Scrolling content can span the hinge; keep controls off it.
- A pane that does not scroll keeps its width: centred (full width on narrow
  screens), or on the trailing segment of a book fold.
- **A list and its detail** is a split view (`pattern list-detail`; iOS pushes until
  LLP 1127). **Peer panes** use [native containers](../contract-for-agents.md#arranged-panes)
  on iOS 27.1 and responsive CSS elsewhere (Duo Lab's Panes tab).
- A route on the trailing segment keeps its title with
  `navigationBar=(book ? "none" : "auto")`: its first-child `header` paints in
  that pane, with its own Back if pushed; otherwise UIKit makes the bar.
- Put the first pane on the leading segment: segment 1 in RTL; indices count from the left.
- Segment coordinates are relative to the viewport. Keep the pane container
  at that origin and chrome inside a pane. End a bottom pane at `bottom: 0` to fit above the page's bars.
  Book panes in a column flex container use absolute positioning, automatic
  left/right insets and `align-self: flex-start` / `flex-end` for reading order.
  Duo Lab uses the smaller segment width to clear unequal hinges. Inset controls
  from safe edges too.
- In a laptop fold, put authored controls on the bottom segment. Cap a bottom
  sheet's `max-height` at the room below its header and
  `calc(100% - env(viewport-segment-top 0 1))`, from the viewport origin.
  An iOS keyboard can leave that segment below the viewport and zero tall;
  Duo Lab's note sheet then lifts the cap.
- End panes under the keyboard at `100%` or `bottom: 0`; hosts report different segment heights.
- Keep the same pane instances to retain field text; UIKit may end editing on a panel switch.
- UIKit's alerts and sheets on a fold: [Folds on iOS](../contract-for-agents.md#folds-on-ios).
