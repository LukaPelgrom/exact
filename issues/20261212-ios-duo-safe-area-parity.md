# Duo Lab can meet the six-tab exit criteria without exercising its safe-area screens

**Status** Open · 2026-12-12

**Systems** Apple, Core layout, Contract, Duo Lab, Caltrain

**Related** LLP 1245 D4–D5, LLP 1245.000 S3–S4, LLP 1123

## What the audit found

At exact3 `b30982aabe5dd61b494d99506519dbce19b9b61f`, the waiver in
`rules/DEFERRED.md` includes Duo Lab and Caltrain. S1 and S2 cover viewport
sampling and multiline input. S3 and S4 have partial coverage. S4 names six tabs
and omits `/safe-areas`. The fixture in `copied/fixture.toml` comes from
exact2 `9d95ed765` (November 14). Its compile check cannot exercise the
native screens added in December.

The source snapshot for this inventory is exact2
`3ff4608c9ec9538a639d0df5b39ff49fbf5367ad`. Native hosts switched to content
roots in `1131a8318a`. The safe-area smoke suite arrived in `89fa14b886`.
The design reference is LLP 1123 at `c7d8e9962a28d2ca92757d7063f445793e6cd57b`
in its design repository. The local [LLP 1123](../llp/1123-content-owners-and-local-safe-areas.rfc.md) maps cases to checks. The
[commit index](closed/20261212-duo-commit-index.md) lists the focused checks
and the remaining work. Full screen comparisons are pending.

## Coverage in the shipping app

At `8a1732bd2c`, Duo Lab declares seven tabs. Of the 40 screen URLs below,
only `/safe-areas/scroll-policies` is in its route table. On the closed
iOS 27.1 Duo simulator, opening `/safe-areas/status-bar` keeps that URL
but shows “Page not found”. The two Contract driver checks pass with
those routes missing. The adapted C3 test below uses a separate app.

On 2026-12-23, Duo Lab declares 39 of the 40 screen URLs.
`native-views` still needs a route in the shipping app. A route
counts here even when some cases still need comparison.

## Bars (C37)

Open Bars in Combos. Expand the filter, hide the second bottom bar
and move the rail to the trailing edge. The remaining toolbar stays
against the guide. Switch to Opaque, then Translucent. The filter
keeps its space in both modes. Only the translucent one asks UIKit
for a scroll edge effect. Restore the rail and the second bar, then
collapse the filter. Scroll and expand it again.

The screen uses flow for the stacked bars and rail. The filter
reads its height from the local top reservation. The wrapper reaches
into that band, leaving the list to consume it. Putting the ignore
on the list instead gives it zero clearance. The iOS hatch keeps
the transparent filter mounted and associates it with the page’s
named scroll view. The screen does not parse `-exact-safe-area-bar`
or infer the arrangement from tree order.

`duo_bars_follow_the_controller_and_list` compares the visible port,
first and last rows, indicator clearance and control frames with
UIKit. It also checks the native interaction, list identity and
reading position. The leading rail is 12 points wide. The trailing
rail is 36. The centered bar leaves 8 points above it.

## Reach (C39)

In Combos, open Reach. The colors below the buttons belong to
noninteractive backgrounds. Teal and indigo use
`-exact-safe-area-ignore="container bottom"`. Orange uses the
ordinary bounds. The example selects these behaviors explicitly.
It does not implement automatic background selection or the old
`-exact-safe-area-reach` property.

On the iOS 27.2 simulators the three buttons end at 644 points on
the folded Duo, 635 on the open Duo and 584 on the SE. Each button
is 56 points high and reads zero bottom overlap. Teal and indigo
paint another 34 points on both Duo configurations and 83 on the SE.
Open gap lifts the row by 16 points and both fills stop at the row.
Stop paint removes the extra color without moving the buttons.

`duo_reach_keeps_paint_out_of_hit_targets_and_geometry` checks the
caption pixels, the fills and the hit targets. XCTest reads each
button’s frame. The native scroll view starts under the header.
Its accessible viewport starts below the header and ends above
the buttons.

## Feedback (C44)

In Combos, open Feedback. Press Wrap, then Reset. The orange strip
reads the top band on the first line. When 64% of the line is taken,
even its minimum width of 40% no longer fits. On the second line
it reads zero. The panel pads itself by its own top inset. Its inner
text stays in place.

The Apple input test changes the occupied width from zero to 50%.
The strip fits only when it reads zero. That moves it back under the
bar, so the next pass makes it wrap again. The diagnostic identifies
the test name and the top change from 0 to 62 points. The unrelated
right overlap changes by 17 points. Neither that edge nor the panel
belongs in the report. Two repeated attempts publish no revision.
After clearing the top band, the same action succeeds.

The app shows the stable positions. The test exercises the refusal.
The diagnostic reports the final changing readers. A live list in the
app and a complete dependency graph remain outside this comparison.

## Captures (C41)

In Combos, open Captures and choose Read in sheet. The first teal bar
keeps the strip’s reading. The second follows the page’s navigation
controller. The last follows the sheet. A measured zero hides the bar
and leaves its label visible.

The iPhone simulator restored the navigation inset from 85 to 62
points while the sheet still displayed 85. On the folded Duo, the
navigation inset went from 0 to 23 and back while the strip stayed
at 82 and the sheet at 17. With the stack callback, the sheet tracks
both changes. Close and reopen it to check the restored readings.

The screen passes live values as typed props. Arbitrary CSS custom
properties and their cycle fallback remain outside this comparison.

## Extended layout (C38)

In Combos, open Extended layout. Switch between All, None and Top.
Toggle Under opaque bars. The bars here are translucent, so the toggle
changes the preference without moving the text. A visibly opaque bar
still needs a separate comparison.

On the folded Duo simulator, the page occupied 0–678, 82–595 and
0–595 points in the window. The first line stayed at 98. On the open
Duo the page occupied 0–669, 82–586 and 0–586. The line stayed at 98.
On the SE the line stayed at 90 as the page changed between 0–667,
74–584 and 0–584. The iPhone test checks page and scroll identity,
the guide, the reported bounds and a second settled sample. Ignoring
the settings leaves the page under both bars when None is selected.

## Image extension (C39)

In Combos, open Extend. The sharp photos start at the top safe edge
and end at the bottom safe edge. The upper photo stays 160 points tall
and the lower one stays 120 points tall. Only the reflected paint
reaches the bars. Open Edge Art and return. Check both edges again.

`duo_extension_keeps_the_photo_inside_the_safe_guide` checks the
two frames against UIKit, the single bitmap at each edge and the
upper photo’s accessibility frame. One point beyond either image is
outside the target. The lower example uses a photo. Extension of
a gradient containing a scrolling list remains open.

## Native popover on 2026-12-22 (C24b)

Open Popover in Combos. Open below, close the panel and open above.
The popover must follow the current button and keep its content clear
of the arrow. Compare the panel with the popover controller and compare
the presenter reading with the controller UIKit chose to present it.
The panel releases both readings when dismissed.

On the iOS 27.2 Duo simulator the panel measures 320 × 288 both folded
and flat. Its four insets are zero. The presenter has 84 points at the
right and 34 at the bottom. On the SE the presenter has 20 points at
the top. The panel stays a popover on both devices.

Choose Open adaptive panel. The medium sheet on the folded Duo has a
450 × 390 allocation and a 374 × 356 safe rectangle. The right inset
is 76 and the bottom inset is 34. On opening flat it becomes a
320 × 457 popover with zero insets. At 130° the popover is 320 × 480.
Folding back restores the sheet. The same controller and opener survive
throughout. The SE sheet measures 375 × 362.5 and has no bottom inset.
Check the mounted guide at each step since the system can change these
sizes. Close the sheet and open the fixed panel again.

## Document dialog and banner (C24b)

In Combos, choose Top layer. Open the centered dialog. Its vertical
insets should both be zero. Close it and show the banner. Compare its
top edge with the session, including on a phone with a status bar.
Hide the banner, open it again and tap its opener a second time.
The modal blocks that button while the banner leaves it usable.
`duo_document_dialog_and_banner_follow_the_session` checks these
positions and taps against the mounted views.

The iOS 27.2 SE simulator reports a 20-point top inset on the banner.
The folded Duo reports 84 points on its right. Both report zero on
the bottom of the banner and on every edge of the centered dialog.

## Geometry on 2026-12-22 (C35)

Open Geometry in Combinations. The teal box takes half the page width
and a tenth of its height. At a fixed window size, set the page width
to 584 and change the right inset from 84 to 85. The box shrinks from
250 to 249.5. The labels switch from a row to a column without a remount.
Check `duo_geometry_reads_the_content_root_and_stops_self_measurement`.

On the iOS 27.2 Duo simulator, open the same page from folded to flat
and return. The content width goes from 382 to 867 points and back.
At 130 degrees the division is active. Flat, its record remains with
`active` false. Compare the rendered box with the controller's safe
rectangle within half a point. On the SE, collapse the title and tap
Measure positions again. The box can be above the visible area while
the controller reading stays positive. The tap samples the viewport
and the label inside the box. It does not subscribe to every scroll.

On the 17 Pro simulator the page initially fits. Selecting the scroll
view can collapse the large title and put the box under the bar before
the first scroll. Check the initial 16-point gap against UIKit and the
separate controller-selected position in
`chrome_nominates_lone_native_root_scroll_and_refuses_drop_seed`.

“Start growing” adds one point to the last reading. The first batch
stops at a reading of 8 and a width of 9. Continue reaches 16 and 17.
Check the stable revision and zero clock wakes in
`duo_geometry_uses_the_mounted_page_and_settles`. This exercises the
committed geometry feedback limit. For local insets that fail to
settle within a single turn, see Feedback (C44).

## Ancestors on 2026-12-22 (C41)

In Combinations, open Ancestors and tap Show sheet. Read the page and
sheet through separate `exactNativeChain` resources. Each row gives
four raw edges in clockwise order from the top. A bar takes the top
value as its width. Only a missing measurement uses one point.

| iOS 27.2 simulator | Numbered page controllers | Page top | Sheet top | Presenter top | Sheet right | Presenter right |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Closed Duo | 5 | 82 | 74 | 0 | 76 | 84 |
| Open Duo | 5 | 82 | 74 | 0 | 0 | 84 |
| SE | 6 | 126 | 70 | 20 | 0 | 0 |

The sheet has two numbered controllers. Its presenter is a relation
outside that chain. A live fold changes the sheet’s right inset from
76 to 0 and back to 76 while its presenter keeps 84. The page has no
presenter. Its bar for the presenter is one point wide even when the
sheet’s presenter reads zero. Neither a split nor a column appears.

Add 17 points above and 34 below on the presented navigation controller.
On the closed Duo its bottom changes from 34 to 68 and back. On the SE
it changes from 0 to 34 and back. The presenter’s edges stay fixed.
Compare the mounted bar widths and all four edges with UIKit in
`check_ancestors`. The app uses bound lengths from the native chain.
This case does not implement arbitrary custom property capture.

## View margins on 2026-12-22 (C34)

Open Margins in Combinations. The first view touches the top of the
page. The next view preserves its parent’s margins. The third view
asks for 30 points on the leading edge and 5 on the trailing edge.
Compare its text with the readable region, and read the guide separately.

| iOS 27.2 simulator | Plain left | Left with corners | Inherited left | Readable left and right | Guide left and right |
| --- | ---: | ---: | ---: | ---: | ---: |
| Closed Duo | 0 | 2.3 | 20 | 59.5, 89 | 30, 89 |
| Open Duo | 0 | 15 | 20 | 59.5, 89 | 30, 89 |
| SE | 8 | 8 | 16 | 30, 17.5 | 30, 5 |

The Duo’s right safe area is 84 points. The SE shows no extra corner
inset. The reference case assumes at least one corner adds clearance.
Require agreement with the mounted view on both axes, including an
unchanged edge. A missing observation cannot satisfy either comparison.

Tap Swap margins twice. On the Duo, the right side of the readable
region moves from 89 to 114 and back. Its left side stays at 59.5.
On the SE its sides exchange 30 and 17.5 points. During a live fold,
the corner adjustment on the left changes from 2.3 to 15 and back
while the chosen directional margins persist. After each swap at a
fixed width, four seconds pass without a change in view measurements,
layout revision or clock wake count.

## Fitted panes on 2026-12-22 (C24c)

The default split on a closed Duo gave the lower pane 339 points for
200 points of content. Fitted panes requests UIKit’s intrinsic height
for the secondary pane. Its scroll content has a 265-point maximum.
The safe area sits outside that maximum.

| iOS 27.2 simulator | Content heights | Lower pane heights | Bottom inset, upper and lower |
| --- | --- | --- | --- |
| Closed Duo | 200 → 250 → 200 | 234 → 284 → 234 | 0, 34 |
| SE | 200 → 250 → 200 | 200 → 250 → 200 | 0, 0 |

The mounted controller frames met at 444 → 394 → 444 on the Duo.
Both labels ended at 366, leaving 16 points before the side strip.
Two live open and close cycles kept the 250-point selection. On the
inner display UIKit showed just the upper pane. The page checks the
allocation only while the controller frames form a vertical split.

The native walk reads each scroll view’s content size and its parent’s
frame and safe area. The engine test also holds the old allocation
while the child changes size, then replays the final owner sample
and requires an idle result. These checks cover the observed sizes
and repeated reports. The original unsettled-box counter remains open.

## Controller regions on 2026-12-22 (C14a, C15)

On the iOS 27.2 Duo simulator, Camera showed a 40-point division,
an inactive 58 × 37 occlusion and an active 84 × 124 occlusion on the
open display. The SE also reported an active occlusion. UIKit gives
the kind, frame, margins and activity. A camera activation on hardware
still needs observation.

Segments measures two widths derived from the controller’s regions
and compares them with the document edges in local coordinates.
At 951 × 669 the readings changed from 7 and 7 to 455.5 and 495.5
when the hinge moved from 180 to 100 degrees. At 669 × 951 the split
ran across the screen and both values held. Unfolding restored both
fallbacks. All four content edges matched the guide in each posture.

The engine check moves the owner 20 points, confines it to one side,
and supplies stale local activity while the document is folded. Only
the stale sample fails the comparison. These screens use the typed
region list in LLP 1263.000 D5. The original segment variable syntax
remains untested here.

## Side clearance on 2026-12-22 (C13, C14, C33)

On the closed Duo the carousel’s layout checks passed while its native
frame stopped at 382 points. The page was 466 points wide. A standalone
rail now uses the local page’s safe area when it spans the safe width.
The list already reached both edges. Its rows use the narrower document
width and need no extra inset.

| iOS 27.2 simulator | Native list and rail widths | Accessible width | Rail left and right insets | Last card’s right edge |
| --- | ---: | ---: | ---: | ---: |
| Closed Duo | 466 | 382 | 0, 84 | 382 |
| Open Duo | 951 | 867 | 0, 84 | 867 |
| SE | 375 | 375 | 0, 0 | 375 |

The carousel row needs its intrinsic width. With a viewport-wide row,
XCTest could see the last label after a swipe but could not hit it.
Check the rail’s native frame, the accessible area and both end cards
independently of the six layout verdicts on each page.

On a live fold, the page could shrink before the rail. Restoring the
intermediate end moved the offset to 1677. The second report treated
that move as a swipe and left the last card 401 points beyond the safe
edge. Track the restored offset through that report. From Card 12,
open and close the Duo repeatedly. At rest the label should stay
hittable and end 12 points inside the accessible width in both poses.

## Vertical bar on 2026-12-22 (C12a)

At `/safe-areas/vertical-bar` the Duo page initially reported disabled
while UIKit still held an 84-point trailing inset. Updating the page
alone left that space intact. Forwarding through the window and tab
slot lets UIKit change the bar layout.

| iOS 27.2 simulator | Automatic content width | Disabled width | Restored width |
| --- | ---: | ---: | ---: |
| Duo closed | 382 | 466 | 382 |
| Duo open | 867 | 951 | 867 |
| SE | 375 | 375 | 375 |

On Duo, disabling clears the trailing inset and changes the bottom
from 34 to 83 points. The named scroller and its first row follow
the guide in both layouts. Back from disabled restores the trailing
bar on Combinations. A standalone navigation item on the SE reads
automatic after all three compression requests. On Duo it preserves
all three. Check the native readback separately from the request.

## Bottom toolbar on 2026-12-22 (C11b)

At `/safe-areas/nav-toolbar`, the last row ends 16 points above the
controller’s bottom guide. The offset is the document’s padding.
The last row observes zero bottom inset. The controller and adjusted
scroll insets agree before and after scrolling.

| Simulator | Bottom inset | Guide bottom | Last row bottom |
| --- | ---: | ---: | ---: |
| iOS 26.5 phone | 86 | 788 | 772 |
| iOS 27.2 SE | 86 | 581 | 565 |
| iOS 27.2 Duo closed | 58 | 620 | 604 |
| iOS 27.2 Duo open | 58 | 611 | 595 |

On the three iOS 27.2 runs, tapping Press, cancelling an edge swipe and
tapping again gives counts 1 and 2. The button keeps its frame. Back
removes the button and returns to Combinations. A collapsed split and
a change of posture during the gesture still need comparison.

## Navigation bars on 2026-12-22 (C7–C10, C12)

On the iOS 27.2 Duo simulator the vertical bar took 84 points on the
right. Before the route named a literal scroll target, a 466-point page
gave the introductory text 434 points. After the change its width was
350 points inside a 382-point guide. Open, the text took 835 points
inside a 867-point guide. Each side kept its 16 points of padding.

Launching directly into Header search left the search controller attached
and its editor outside the window. The mounted editor now ends at 126
points against a guide starting at 136 on closed Duo. On the SE the
corresponding edges are 170 and 180. On open Duo the editor sits in the
bar. Check typing and returning from the pushed inline page separately.

When the scroll view reattached, replacing the edge readings with a
single line moved Row 6 by 40 points before it returned. Keep all four
columns in place while the host supplies the current measurement.
On closed Duo, drag Back from the leading edge about a quarter of the
window width and hold. The moving inline page exposed the large title
behind it. On cancellation the intro returned to (16, 98, 350, 41).
Completing Back restored Row 6 at the same 186⅓-point origin as before
the push. If an upward swipe hides Next, drag down a short distance
to reveal the bar. Activating search and entering text moved the first
row from 152 to 94 points. The field ended at 68 points.

## Fitted sheet on 2026-12-22 (C24)

Open Fitted sheet in Combinations. With the keyboard hidden, the release
simulator build gave these controller heights in points. The same sheet
stayed mounted through both edits. Done restored the opening control.

| Simulator | Two rows | Four rows | Two again | Right inset | Bottom inset |
|---|---:|---:|---:|---:|---:|
| iPhone 17 Pro, iOS 26.5 | 509 | 565 | 509 | 0 | 34 |
| iPhone SE, iOS 27.2 | 455 | 512 | 455 | 0 | 0 |
| Duo open, iOS 27.2 | 488 | 545 | 488 | 0 | 34 |
| Duo closed, iOS 27.2 | 489 | 546 | 489 | 76 | 34 |

On the SE the sheet occupied 435.6 points in the window at a local height
of 455. Use local bounds for the allocation. On the 17 Pro the bottom
inset changed from 24 to 34 during presentation. Sample after presentation,
then check for movement on subsequent frames.

On the SE and closed Duo, add rows up to ten. Scroll to the last row,
remove rows back to two and tap Done. The row list scrolls after reaching
24 percent of the viewport height. The bottom checks remain visible.

The original settlement check reads `exactSafeAreaUnsettled`. Duo Lab
checks whether the next detent calculation gives the same height.
The native test also requires one stable pair of guide and content frames
after each edit. These checks leave the global pending count unverified.

## Measurements on 2026-12-12

Reference snapshot `3ff4608c9e`, exact3 base `95002b6e25` plus the owner changes. Rerun the focused checks from the repository root.

| Check | Result | Scope |
|---|---|---|
| `cargo test --locked -p contract --test all behavior::duo_lab` | 2 passed | The 23 files emit the same tests arrays as the reference. The comparison includes 74 cases, 774 steps, 82 layout assertions, six focus assertions, 25 folds and 12 turns. It validates the test inputs. |
| `cargo test --locked -p exact-core-engine --test all layout_env_1245::` | 26 passed | Core samples, local inset expressions, rollback and keyboard policies. The Fold tab uses two supplied items. The pane test mounts the complete Pane component twice with the app's 40 rows, edits one draft and presses in the other. |
| `cargo test --locked -p exact-android --lib` | 16 passed | Hostless IME samples for three keyboard policies, cover and safe placement, duplicate updates, dismissal and refusal. Kotlin compiled against API 36. |
| `cargo test --locked -p exact-static-web --test dimensions local_inset_owners` | 3 passed | Generated CSS for inherited edge overrides and typed fallbacks. Refuse invalid lengths and unknown nested variables. |
| `cargo test --locked -p exact-apple-session --test window_abi_1212` | 2 passed | Includes a sheet override, stale generation, duplicate report return to group bounds and revision checks on scroll queries through the C ABI. |
| `cargo test --locked -p exact-apple-tool --test s1_fold_host` | Passed on iOS 27.1 | Simulator probe with supplied frames and the actual viewport bridge. Also exercises controller callbacks and scroll and indicator changes on UIKit views with a test bridge. |
| Reference `cargo test --locked -p contract --test it -- duo_lab` | 14 passed at the pin, 15 with one fixture repair | `KeyboardResizeScreen` requires `autoEdit`. Supply `autoEdit=false` only at its call in the test wrapper. No assertions changed. |
| Reference UIKit tests on iPhone 18 Pro, iOS 27.0 | 27 passed | LocalInsets, ScrollInsetsCrossAxis and ScrollInsetsTransition. |
| Reference UIKit tests on Duo, iOS 27.1 | 88 passed, four skipped | The same three classes plus ArrangementSizing and ContentOwners. Includes unfolded sheet bottoms, scroll position through a deeper inset and pane focus. The skips cover overlay rows, an overlay tap, full-screen presentation and tab-bar reach. |

Run the reference UIKit classes using
`bun host/apple/build.mjs --ios --test --sim <udid> --only <classes>` in
the reference checkout. Use the class names above with the suffix
`IOSTests`. The pane and unfolded sheet files extend `ContentOwnersIOSTests`.

### Viewport comparison

A temporary UIKit probe ran both Swift fold computations on the same
view. The reference used the division query, viewport conversion and
`Segments.split`. Exact3 used the FoldHost observer and sampler with a
view double that requested a reading on layout or a viewport update.
Both reported the same posture, counts and rectangles in the settled
samples. The insets below are UIKit's, in top, right, bottom, left order.

| Display and angle | Window in points | Safe area | Segments |
|---|---:|---|---|
| iPhone 18 Pro | 402 × 874 | 62, 0, 34, 0 | One |
| Duo closed, 0° | 466 × 678 | 0, 84, 34, 0 | One |
| Duo open, 180° | 951 × 669 | 0, 84, 34, 0 | One |
| Duo book, 130° | 951 × 669 | 0, 84, 34, 0 | Width 455.5 each, second starts at 495.5 |
| Duo turned open, 180° | 669 × 951 | 82, 0, 34, 0 | One |
| Duo laptop, 130° | 669 × 951 | 82, 0, 34, 0 | Height 455.5 each, second starts at 495.5 |

The Duo started closed. Open, bend, open, turn, bend, open, turn back,
close and reopen. The keyboard stayed down. The two 130° readings each
had one active division. The closed panel's corner-adjusted margins were
20 on the left and 84 on the right. This compares geometry after each
action. It does not exercise the full app on either device. Screenshots
of this probe cannot qualify the 40 screens or their transitions.

### Route clearance in Core

Run `cargo test --locked -p exact-core-engine --test all layout_env_1245::duo_visual`.
The original `keyboard-visual.contract` boots in a 402 × 874 document.
Without a route report the list ends at 874. With 62 above and 34 below,
the route starts at 62, occupies 778 points and ends the list at 840.
The draft and list frame survive keyboard presentation and dismissal.

The Core test supplies the report and checks 34 points of bottom reach
and 328 of keyboard overlap. The Swift probe writes the remaining 294
to both content and indicator insets, repeats the update, then dismisses
the keyboard. It checks the reader in the middle and at the bottom.
It also checks a 34-point gap below the session with zero port reach,
and a cover bar moving from 106 to 47 to zero without a new revision.
The C test queries an in-flight snapshot and refuses a stale revision
and a non-scroll node without overwriting the output.

A generated Core app on the closed Duo simulator (iOS 27.1) used
`keyboard-visual.contract` with a back action on the outlet and a local
top padding read on the header. The native title was visible. The
document measured 466 × 678. The route and native list each started
at y = 82 and measured 382 × 562. A cover variant with the navigation
bar hidden and the title in an ordinary column kept the full route
frame. Both runs used a dismissed keyboard.

A second closed Duo run added a fit-content sheet and presented the
software keyboard. Increasing the content from 140 to 240 points moved
the sheet button from y = 496 to 396. The list stayed at (0, 82) with
size 382 × 562. The 21-point text field moved from y = 607 to 337.
The keyboard began at 418. Presenting the sheet dismissed the keyboard.
After sheet dismissal and scrolling back, the field was at 607 with
its edit intact. This probe used an adapted route on iOS 27.1.

### The 15 reference checks

The rows follow `contract/cli/tests/it/duo_lab.rs` at the reference
snapshot. Use the 402 × 874 phone with 62 above and 34 below. The strip
variant adds 84 on the right.

Run the named Core checks with
`cargo test --locked -p exact-core-engine --test all layout_env_1245::`.
They use sampled geometry. The [driver tests](../contract/cli/tests/behavior/duo_lab.rs)
preserve inputs and reject malformed actions. Neither run establishes
native screen parity.

| Input | Observation to retain | Exact3 coverage |
|---|---|---|
| Keyboard resize | Root, ordinary, ignore container, ignore keyboard, ignore both end at 840, 840, 874, 840, 874. With keys they end at 546, 546, 546, 840, 874. Dismissal restores the first set. | Core checks all five bottoms together in `local_regions::duo_row_tracks_the_keyboard_and_the_trailing_strip_independently`. The document stays 874 points tall. The same checks run with the 84-point strip. |
| Overlay composer | Composer stays at 840. Field ends at 840 → 546 → 840. A Core test includes an intermediate 200-point overlap with the field ending at 674. | Core checks both edges through dismissal in `owners::overlay_composer_tracks_only_keyboard_overlap_inside_the_route`. |
| Visual resize, partial | List keeps its frame. Bottom reach is 34 and keyboard overlap is 328. Core ends the list at 840 and retains the frame and edited field through dismissal. Core reports both terms. The adapted simulator route above exercises a live docked keyboard. | Core checks the list and draft in `duo_visual_list_ends_above_the_home_indicator` and `duo_visual_keyboard_keeps_list_frame_and_draft_across_dismissal`. |
| Four bars | Filters and toolbar end at x = 318. Toolbar bottom is 840. Center the second bar over it and leave 8 above it for the list. | Pending the stacked bar reservations. |
| Bar grammar | One side before options. Accept `left edge-effect region`. Refuse reversed options, missing side and two sides. | Pending the side and option parser cases. |
| Margins | Left and right pairs are 8/8, 16/16 and 30/17.5. | Pending the directional and readable margin pairs. |
| Container units | 201 × 77.8 becomes 150 wide under a 300-point owner with unchanged viewport. | Core checks the full width, narrow width and return in `container_units::duo_geometry_follows_the_route_while_the_screen_stays_fixed`. A viewport-sized sibling stays fixed. |
| Ignore | Full box reads the strip. Side and bottom probes read 84 and 34 respectively. The aligned 44-point child ends at 874. | The same Duo row test checks the full allocation, local readings and aligned child as the strip appears and disappears. The route narrows to 318 while the side row spans 402. |
| Safe-area padding | Minimum 16 leaves 84 on the strip side. Parent and cleared child read zero. A child that reaches back sees 20. | Core checks reentry and a narrower strip in `owners::nested_padding_only_charges_the_strip_a_child_reenters`. |
| Additional inset | Removing the addition leaves both boxes at 874 and both readings at 34. | Pending the removal and both readings. |
| Attribute lowering | Keep keyboard-bottom/top alignment distinct from both regions/center. Expand the addition to 0 above and 20 below and padding to auto above and 0 left. | The padding shorthand is covered by `box_padding_uses_the_session_default_only_on_auto_edges`. Compare alignment and addition separately. |
| Keyboard variables | Lower docked, undocked and fallback forms. Refuse an unknown nested variable. | Core checks fallback substitution in `owners::keyboard_remains_live_after_environment_fallback_substitution`. The undocked and invalid forms remain pending. |
| Outside overlay | Reads 62 above, then 62 on each side after rotation, with no bottom overlap. | Core compares the bar and page in `local_regions::outside_overlay_reads_only_the_session_edges_it_overlaps`. The bar follows the top and side insets through rotation and a strip change. Only the page reads the bottom inset. |
| Owner segments | Endpoints 7/7 → 455.5/495.5 → 7/7 at fixed size. | `duo_uses_the_routes_own_regions_through_fixed_size_folds` checks the page probes in both orientations. `regions_follow_the_controller` compares the region list with UIKit. |
| Moving edge | Both start at 168. Collapsing the title moves the live edge to 116 and keeps the held one at 168. | Pending the held edge comparison during collapse. |

The app inputs are retained separately from the shipping lab. The
reference asserts 39 distinct iOS routes explicitly and covers
`geometry` with a host-independent test. The other two menu entries
target web and desktop. Migration alone does not make the screens run.
The remaining dependencies include local geometry and native chain
readings, presenter and keyboard variables, fixed overlays and the
native scroll writer. Keep each screen open until the relevant host
has executed its assertions.

### Status bar and sheet clearance (C3)

Run `cargo test -p exact-apple-tool --test navigation_phase system_bars_follow -- --ignored`.
The adapted route uses all four local insets. Compare its controls with
the controller's safe area layout guide after hiding the bars, restoring
them, pushing, presenting, dismissing and returning. While the sheet is
up, compare each page with its own guide. LLP 1105 describes the sampling
and the check for a delayed move.

In the iOS 26.5 simulator the top edge moved 20 → 0 → 20 points on the SE
and stayed at 62 on the 17 Pro. On the iOS 27.1 Duo it stayed at zero
with the cover upright or the inner display wide. The guide and top button
agreed at every sampled commit during these toggles.

To check the Duo separately, leave the large sheet up. Start open, bend to
130°, reopen, turn to portrait on the inner display, bend and reopen, turn
back, close and reopen. The sheet's safe width changed from 653 to 459⅓
points at the first bend and to 374 when closed. The presenter's safe
width was 867 when wide and 382 when closed. In portrait the two safe
widths were 653 and 669. Every sampled edge differed by less than 0.01
point. These comparisons use settled positions between posture changes.
These sheet samples cover the adapted route.

The shipping lab also exercises C3. Open Combinations → Status bar or
launch `/safe-areas/status-bar` directly. On a phone, use More to reach
Combinations. Check the first frame before tapping. More owns Back at the
root and the stack owns it on the detail. Counting both bars on launch
left 54 extra points until the first status bar change. Go back to Combinations, scroll
the button above the tab bar, push the detail and repeat the check.

On iOS 27.2 simulators, the SE scroll view’s top moved 74 → 64 → 74
points as the bar hid and returned. Its bottom inset stayed at 83. The
Duo reported 82, 84, 34 and 0 points clockwise from the top when closed,
open and bent to 130°. The scroll width was 382 points on the cover and
867 on the inner display. All four local comparisons held in each state.
The 17 Pro simulator on iOS 26.5 also checked the scroll edges against
UIKit at each sampled commit during both changes. Run
`cargo test -p exact-apple-tool --test navigation_phase system_bars_follow -- --ignored`.
Physical device checks remain open.

## Controller insets on 2026-12-22 (C11, C41)

Open Combinations → Controller insets. The page reads each controller by
kind and displays its position and raw insets. In the three-entry fixture,
navigation and tab are entries 2 and 3. The app also has a tab slot. On
the iOS 27.2 SE simulator, More adds a second navigation controller.
The nearest navigation controller was entry 2 and the tab controller was
entry 5. Both top insets went from 20 points to zero and back. Their
bottom insets stayed at 83 and zero respectively.

On the Duo simulator the tab controller was entry 4. With the status bar
hidden, its right inset changed from zero on the inner display to 84 on
the cover and back to zero at 130 and 180 degrees. The navigation
controller kept 84 points throughout. Check both controllers separately
while folding. All four content edges and both pairs of layout probes
held across the change. A device run remains open.

## Scroll Policies on 2026-12-18 (C40)

Run `cargo test -p exact-apple-tool --test navigation_phase duo_scroll -- --include-ignored`.
The release app opens `/safe-areas/scroll-policies`. Check the initial
verdict, select Never, then add 20 points per edge. Switch between fixed
and automatic indicators and try all four content adjustment modes.
Remove the margin. At each of the 11 stops, compare the mounted list
with the controller’s safe area layout guide to within half a point.

| Simulator, keyboard hidden | List size | Adjusted top and bottom | With 20 points added |
|---|---|---|---|
| iPhone 17 Pro, iOS 26.5 | 402 × 874 | 168 and 83 | 188 and 103 |
| iPhone 18 Pro, iOS 27.0 | 402 × 874 | 168 and 83 | 188 and 103 |
| Closed Duo, iOS 27.1 | 466 × 678 | 82 and 34 | 102 and 54 |

The vertical offset stayed at the negative adjusted top. The explicit
vertical indicator insets stayed zero. All three restored the initial
pair. On the iPhone 17 Pro, forcing automatic indicators in the app
left the verdict at “as expected”. The native comparison rejected the
first toggle. The open display, folds and paired reference runs remain
pending.

## Indicator movement during a fold on 2026-12-22 (C40)

In `s1_fold_host`, place a 951-point page in a 466-point window with a
172-point right safe area on the page alone. Before the correction both
indicator tracks took 172 points. The controlled sample now gives both
tracks zero on the right and 140 at the top. Content keeps all 172 on
the right. A 12-point window band with 5 already cleared by UIKit leaves
7. The test also checks the left side, independent margins, fixed tracks,
smaller and larger reservations, repeated writes and the settled width.
The `stale_indicator_band` mutation restores the failure.

On the iOS 27.2 Duo simulator, launch Scroll Policies on the inner
display. Select Never, add 20 points per edge and fix the indicators.
Close the device, bend it to 130 degrees and open it flat. The adjusted
top and bottom stayed at 102 and 54. Returning to automatic adjustment
and removing the margin restored 82 and 34. These samples check the
settled content. The controlled test exercises the intermediate width
and checks both native indicator properties.

## Edge Art and Ignore Edges on 2026-12-22 (C30 and C31)

In Duo Lab, open Combinations and choose Edge Art or Ignore Edges.
These two pages use automatic window fit. Their children can take one
edge without releasing it for the rest of the page. Going back restores
the prior fit. Check the original scroll frame, adjusted insets and
offset in `duo_art_and_edge_choices_follow_the_page`.

| iOS 27.2 simulator | Picture width × height | Body width | Top label y | Footer height | Aligned height |
|---|---|---|---|---|---|
| Duo cover | 466 × 282 | 382 | 90 | 58 | 44 |
| Duo inner | 951 × 282 | 867 | 90 | 58 | 44 |
| SE | 375 × 326 | 375 | 134 | 107 | 44 |

The photo starts at the window origin. Only the area behind the title
gets a translucent background. The body starts 200 points below the
top guide. The 24-point footer extends through the bottom inset. On
Ignore Edges the top label starts 8 points below the guide and the side
label stays 16 points inside both safe edges. The bottom fill grows.
The aligned block moves to the window edge without growing. Repeat
with each page visible while opening and closing the Duo.

## Padding on 2026-12-22 (C32 and part of C36)

Open Padding in Combinations. The top row keeps at least 16 points
on each side. The right gap was 84 on the Duo cover and inner display,
and 16 on the SE. Remove the padding and add it back. The label box
moves from (20, 20) to (0, 0) and back. The teal strip reaches the
sides and bottom of the outer box in each state. Its height goes from
44 to 24 and back to 44. The outer box and label box both report zero.
Only the strip reads 20 on the sides and bottom when padding is active.

On the SE, check the first box before touching the screen. The
scroll view shrinks from 610 to 401 points as the bars appear.
The 470.5-point document should still start at the top. The first
box begins 16 points below the clip on opening and after both taps.

Compare the layout against `duo_padding_is_local_and_reversible`.
The scroll view consumes the controller band. Nested boxes can still
reserve their own edges. The second box uses `auto 0`. Its label
moves down 16 points with both horizontal edges unchanged. The iOS
test compares all four gaps with a view using `safeAreaPadding(.vertical)`.
The same modifier on macOS 27 gave 16 points above and below at
both Large and Accessibility 3.

## Signed native insets on 2026-12-22 (part of C36)

In a child controller, set the additional top inset to 0, 20, 20,
−20, −200 and 0 points. Read the view, its safe rectangle and the
automatic scroll inset after each change. On iOS 27.2 all three read
68, 88, 88, 48, 0 and 68 on the Duo simulator and 81, 101, 101, 61,
0 and 81 on the SE simulator. On macOS the view and its safe rectangle
read 39, 59, 59, 19, −161 and 39. The scroll view reached zero at −200.

Keep signed AppKit measurements available to hierarchy readers. Check
that the window, sheet and zoomed split column release the previous
gap and recover on removal.

## Additional Insets on 2026-12-22 (C36)

Open Additional Insets under Safe Areas. Add 20 points, subtract 20
and remove the adjustment. Compare the bottom values for the controller,
the box and the child. Only the child changes. Its teal line ends
8 points above its local bottom band. The box extends to the controller
edge even when the child reads zero.

Under Controller top, add 20, subtract 20 and remove the adjustment.
The upper tick follows the controller’s safe edge once. The lower box
remains at the screen edge. Check the mounted controller separately.
Start with an independent 9 points, add 20, then let another
writer add 4. Replace the 20 with −20, then −200, then zero. The native
additional inset must end at 13. Repeat the addition and removal and
check that the same 13 points remain.

## Keyboard List and Resizes Content on 2026-12-22 (C25, C27–C29)

Open Keyboard List in Combinations. Tap Show Keyboard, type a note,
open the Duo and close it again. On iOS 27.2 the inner field ended at
389 points from the top of the window, 16 points above the keyboard.
Closing moved the keyboard from 405 to 374. The list gained 9 points of height but narrowed by 485, wrapping
the text above the note. With the same app plan the field ended at 511
before the width check and 374 with it. Focus and text survived. The
native list still fills the page and its adjusted bottom inset changes
from 264 to 304. Hide restores the 34-point bottom inset.

In Resizes Content, the columns ignore neither region, the container,
the keyboard and both, in that order. The document keeps its size while
the keyboard moves. These are bottom edges in window points.

| Simulator | Document | At rest and after Hide | With software keyboard |
|---|---|---|---|
| Duo cover | 466 × 678 | 644, 678, 644, 678 | 374, 374, 644, 678 |
| Duo inner | 951 × 669 | 635, 669, 635, 669 | 405, 405, 635, 669 |
| SE | 375 × 667 | 584, 667, 584, 667 | No software keyboard |

The SE accepted input and kept its 83-point bottom clearance.
`duo_keyboard_list_reveals_the_note_and_resize_preserves_the_document`
compares the mounted field and scroll view with UIKit before and after
editing. `keyboard_narrower_list` removes width tracking for a visible
caret away from the edge. The keyboard probe also exercises floating
and hardware input with controlled frames. An iPad with a floating
keyboard and physical input still need separate runs.

## Keyboard Tracking and Composer on 2026-12-22 (C29a, C33a)

In Duo Lab, open Combinations and choose Keyboard Tracking. Focus the
field, type and tap Hide. The field uses the local keyboard inset and
returns to 8 points above the safe bottom. In Composer the route resizes
instead. Type, tap Mine, scroll to the end and tap Send. The draft clears
and focus stays in the field until Done. The list alone reaches under
the side strip. The last row ends 12 points above the composer.

| iOS 27.2 simulator | Field bottom at rest | Keyboard top and field bottom | Composer bottom at rest | List right | Accessible right |
|---|---|---|---|---|---|
| Duo cover | 636 | 374 | 644 | 466 | 382 |
| Duo inner | 627 | 405 | 635 | 951 | 867 |

Open and close the Duo with each field focused. The text and focus
survived both round trips. The SE accepted text without a software
keyboard. Its field stayed at 576 and its composer at 584. Floating
keyboards and physical devices still need separate runs.

The ignored navigation test `duo_composers_follow_the_keyboard_guide`
needs a software keyboard. It compares the displayed guide and tracking
flags with UIKit and checks the mounted controls against the page’s safe
area. The two focused regression tests reject stale placement, a second
inset, a lost gap and a list that clips its surface or exposes its text.

## Keyboard handoff during Back on 2026-12-22 (C25, C29, C29a)

A UIKit navigation stack with two native fields exercised the keyboard
host on iOS 27.2 simulators. The returning field had a 42-point accessory.
Hold the pop at 42 percent and move focus. The docked guide began at the
window’s right edge. Both hosts cleared it when UIKit supplied a fresh
end frame. Replaying the previous editor’s notification while keeping
the live guide in place exposed the difference below. Values are content
bottoms in points from the top of a full-window session.

| Simulator | Previous host with replay | Live guide and corrected host | Cancel | Completed pop | Dismiss |
|---|---|---|---|---|---|
| Duo cover | 374 | 332 | 374 | 332 | 678 |
| Duo inner | 405 | 363 | 405 | 363 | 669 |
| iPhone 18 Pro | 546 | 504 | 546 | 504 | 874 |

The focused keyboard test also moves the guide to the left, resigns
the editor and checks an unrelated first responder. The transition
comparison exercises the host with native fields.

On the Duo cover, choose “Open editor; return focus here”. Type in
the editor, cancel a Back swipe and type again. The editor received
both edits. Complete the next swipe and type without tapping. The
returning field received the edit and the keyboard remained visible
at each stop. Plain Back and explicit dismissal both left it hidden.
The simulator test `duo_keyboard_handoff` checks input delivery at
each stop of the handoff. Physical devices still need a separate check.

On an iPhone 17 Pro running iOS 26.5, Keyboard Check opens under More.
The editor bar started 62 points below the window top. Cancelling a
Back swipe exposed the outer bar too, moving the editor bar to 116
points and leaving two Back buttons. Keep the outer bar hidden while
the inner stack is interactive. The editor bar stayed at 62 after
cancellation and the editor kept the next keystroke. Completing Back
restored the More button at the root. Check the button count and the
editor position within half a point in `duo_keyboard_handoff`.

## S3 acceptance case

The `caltrain_cover_and_sheet_clear_once` test takes the deck padding
from Caltrain and mounts it in a small routed app. Cover leaves the
deck button at 82 points (62 from document `env()` plus 20 authored).
A sheet takes its own 390 × 844 allocation. Under a 106-point top bar,
the cleared button observes zero and an overlapping sibling observes 106.
After collapse the readings are zero and 47. Dismissing the sheet leaves
the deck in place and invalidates the old target.

`owner_refusal_keeps_the_previous_allocation_and_reactive_restore`
forces layout overflow, retries with a valid allocation, then withdraws
the report after an authored change. The scroll probe checks a partial
overlap and zero below the scroll port. The Contract probes combine
document and local lengths, follow a bar collapse and refuse a
self-moving box without publishing intermediate frames. The nested
scroll test checks all three keyboard policies.

Static Apple builds select the new path for a literal keyboard policy
or a local safe-area or keyboard style read. A fit sheet keeps intrinsic
height through growth, width changes and owner withdrawal. Nested
padding clears an 84-point strip once. A child that reaches back 20
points observes 20. When the strip narrows to 8 it observes at most 8.

For a non-routed composer the host reports the gap below the session
with the keyboard height. At 328 points of keyboard, 34 points already
cleared leave 294 for the composer. With content resize, all 328 are
already clear. Both cases keep the original keyboard height available.
Combining a document fallback and a keyboard read with `max()` tracks
34 → 328 → 34 as the keyboard moves.

Stacked bar reservations, automatic web tab and
sheet overrides, the remaining scroll transitions and device checks for
`nav-large` and `sheet-page` remain open.
Use `kernel/src/kernel/content_root_tests.rs` and `observe_tests.rs`
at the reference snapshot for those cases.

## Screen inventory

Each name is a suffix of `/safe-areas/` in exact2's
`apps/duo-lab/safe-areas/screens.contract`. The case IDs come from that
index. These are targets for comparison. Some source tests check only part
of the behavior. Retain each original assertion when adapting a screen.

| Screen | Cases | What to compare |
|---|---|---|
| `status-bar` | C3 | Hide and restore the status bar. The content returns to its original position. |
| `nav-inline` | C7, C12 | A header moved into the bar leaves no second gap. |
| `nav-large` | C8, C9 | First row, inset and header agree through collapse and push. |
| `nav-search` | C10 | Search activation changes the space under the bar. |
| `nav-toolbar` | C11b | The last control stays above the native toolbar. |
| `more` | C11, C41 | The route reads the correct navigation and tab controllers under More. |
| `vertical-bar` | C12a | Toggle the vertical bar and check its side and the space left for content. |
| `strip` | C13, C14 | Content clears the cover strip while the scroll view reaches the edge. |
| `carousel` | C14, C33 | The rail scrolls under the strip while its end items remain reachable. |
| `camera` | C14a | Compare the inner camera exclusion with the actual reserved region. |
| `segments` | C15 | Change posture at fixed bounds. Route segments update and disappear when flat. |
| `sheet-page` | C16, C17, C23 | The sheet owns its dimensions while the underlying document keeps its size. |
| `sheet-detents` | C18, C20, C24a, C26 | Check each stop with and without the keyboard and test input behind an undimmed sheet. |
| `sheet-form` | C19 | Only the attached sheet inherits the window's bottom obstruction. |
| `sheet-fitted` | C24 | Changing content resizes the sheet and its height settles. |
| `sheet-nested` | C22 | The inner sheet reads its immediate presenter. |
| `fullscreen` | C21 | The presented route clears its own window edges. |
| `popover` | C24b | Verify the anchor and presenter when a compact width changes the presentation. |
| `dialog` | C24b | A centered box reads zero and a top banner sees the top inset. |
| `panes` | C24c | Grow and shrink the lower pane. Only that pane takes the bottom inset. |
| `moving-edge` | C8, C11a | One hero follows the collapsing title while the other keeps the largest inset. |

The 21 screens above each have a sibling `<screen>.test.contract`. The next
19 use `apps/duo-lab/safe-area-screens.test.contract`. Together the files
contain 40 explicitly iOS tests. Keyboard has two and geometry has a shared
test. The other two index entries are `web-owners` (V6) and `mac-window` (C47).

| Screen | Cases | What to compare |
|---|---|---|
| `keyboard` | C25, C27, C28 | Check the field and last row with docked, floating, hardware and dismissed keyboards. |
| `keyboard-resize` | C29 | Both columns end at the keyboard while the document keeps its height. |
| `keyboard-tracking` | C29a | Compare the composer with the keyboard frame as it approaches and leaves. |
| `composer` | C33a | Keep the list between the controls and the moving composer. |
| `edge-art` | C30 | Artwork fills the unsafe edges while text stays clear. |
| `ignore` | C31 | Each edge opted out of clearance reports its overlap. |
| `padding` | C32, C36 | Compare minimum spacing with the local inset and check what children read. |
| `additional` | C36 | Add, reduce and remove an inset without feeding it back into the next measurement. |
| `bars` | C37 | Check the list against authored bars on all four edges. |
| `extended-layout` | C38 | Check the visible route's bar preference and bounds after each toggle. |
| `reach` | C39 | Painting beyond an edge leaves geometry and observations unchanged. |
| `extend` | C39 | Reflected pixels stay behind children and leave layout unchanged. |
| `scroll-policies` | C40 | Check adjusted content and indicator insets separately in each mode. |
| `ancestors` | C41 | Compare each reported inset with the matching controller in the chain. |
| `captures` | C41 | A sheet can read the measurement captured by its ancestor. |
| `margins` | C34 | Compare margins, readable width and corner adjustments with UIKit. |
| `geometry` | C35 | Check container units in local space and the next update after reading geometry. |
| `native-views` | C42 | Check the native view's visible edge separately from its layout box. |
| `feedback` | C44 | An unstable measurement reports the chain responsible. |

## Evidence for closing the issue

1. Map each case to an exact3 test or an explicit scope decision in S3 or S4.
   Start with the 15 hostless tests in `contract/cli/tests/it/duo_lab.rs`
   and the separate `apps/duo-lab/fixtures/` for root auto, cover, embedded
   controllers, split views, aspect fit and keyboards. Keep fast tests in
   the gate. Retain a failing mutation for each claimed behavior.
2. Preserve native assertions from `host/apple/tests/ExactKitTests/`,
   especially `LocalInsetsIOSTests`, `ContentOwnersUnfoldedSheetIOSTests`,
   `ScrollInsetsCrossAxisIOSTests` and `ScrollInsetsTransitionIOSTests`.
   Include the indicator change during a fold (`4c413a23f9`), keyboard
   focus during a back swipe (`4cd2df5554`) and both pane bottoms on a
   book fold (`e84a195b1b`). Review later changes to these paths at cutover.
3. In the device tier, compare the same actions on both builds with
   UIKit as the reference for disputed behavior. Use exact2's
   `scripts/duo/safe-areas.mjs` for open and closed, and
   `scripts/duo/fold.test.contract` for book and laptop folds. Check on a
   conventional iPhone too. Record build, OS, pose, keyboard state, frames,
   offsets, reachable taps and screenshots. Check focus, selection and
   scroll position through transitions.
4. Check native scroll frames independently of the app's own verdicts.
   On `nav-large`, `strip` and `carousel`, compare the distance from the
   frame to the scrollport with the obstruction to within half a point.
   On the closed Duo with a 34-point bottom inset, the lower pane should
   measure 234 → 284 → 234 points. The open layout hides that pane.
5. Record executed cases by pose. The exact2 driver in
   `scripts/smoke-duo.mjs` can exit zero on
   an unsupported simulator and can skip software keyboard checks. Mark
   missing runs as pending. Keep severe failures open under LLP 1245 D4–D5
   until the regression test passes and its negative control fails.

## Landmarks acceptance case

Use the Landmarks template at `51e32047c05ce77a530ec71136fa15f784523e82`
with the reference engine at `7fdeb616b6670b0822ca693bec2df2beaed8c82e`.
Keep the 31 general cases and both open Duo cases intact. Run each on
its declared platforms. The open Duo tests need platform touches.

1. Migrate a copy of `landmarks/app/app.contract`. Check that the window
   and map declarations remain on their original elements. Syntax
   migration succeeds. Lowering still refuses the six uses of the five
   capture names. Moving the local reads to the moving children changes
   their meaning.
2. The alternative in LLP 1245.000 S3 uses a document environment length
   in the hero and a padded overlay with a positioned inner box for the
   badges. This clears the six name errors in a trial build. The iOS build
   still refuses safe-area ignore and extend, keyboard geometry events,
   search placement, the inspector, drag and drop, and `escapeHtml`.
   Keep those behaviors in the app while resolving the diagnostics.
3. With the build runnable, compare the compact map, hero pull, search,
   detail transition, favorites, editing and inspector on a phone and
   closed Duo. Open the Duo to 180 degrees and replay both cases in
   `duo/open.test.contract`. Check the single Back action and the restored
   40-point search gap. Compare keyboard and sheet transitions as well as
   settled frames.

The Core map case isolates the window term using a fixed 200-point
base. It does not exercise container units or the pull gesture. The
UIKit test uses a nested controller, a grouped list and an injected
84-point side band. It counts invalidations added by the writer after
UIKit settles each top change. It leaves total work during a live
navigation transition and full app parity open.
