# LLP 1123: Content owners and local safe areas

**Type:** RFC
**Status:** Reference design. The properties below state the measured scope.
**Systems:** Layout, Contract, UIKit, AppKit, web
**Related:** LLP 1115, LLP 1245.000 S1–S4, LLP 1263, LLP 1263.000, LLP 1263.001, LLP 1263.002, LLP 1263.004
**Governs:** `kernel/schema/src/safe_area.rs`, `kernel/style/src/style/env.rs`, `engine/core-engine/tests/layout_env_1245/`

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1123/owner` | D2 and D3 clear the route and sheet once and retain the document allocation. | `cargo test -p exact-core-engine --test all layout_env_1245::owners::caltrain_cover_and_sheet_clear_once` | holds |
| `1123/edge` | D4 lets a descendant take an adjacent edge without displacing its siblings. | `cargo test -p exact-core-engine --test all layout_env_1245::owners::descendants_take_only_adjacent_edges_without_displacing_siblings` | holds |
| `1123/keyboard` | D7 accounts for host placement once while preserving the reported keyboard height. | `cargo test -p exact-core-engine --test all layout_env_1245::owners::host_placement_clears_the_keyboard_once_without_changing_its_reported_height` | holds |
| `1123/stationary-reader` | D9 keeps map badges clear while the hero reads the window. | `cargo test -p exact-core-engine --test all layout_env_1245::owners::landmarks_badges_clear_the_controller_while_the_hero_reads_the_window` | holds |
| `1123/feedback` | D6 refuses a self-moving inset reader without publishing intermediate positions. | `cargo test -p exact-core-engine --test all layout_env_1245::owners::self_moving_local_inset_refuses_without_publishing_intermediate_positions` | holds |
| `1123/header` | D12 moves fixed rows without measuring text when only top clearance changes. | `cargo test -p exact-core-engine --test all layout_env_1245::scroll_resize::safe_area_padding_translates_fixed_rows_without_measuring_text` | holds |
| `1123/panes` | D16 holds the hinge fixed when the keyboard covers either segment. | `cargo test -p exact-core-engine --test all layout_env_1245::local_regions::duo_panes_keep_the_hinge_fixed_as_the_keyboard_covers_each_segment` | holds |
| `1123/mac-scroll` | D14 preserves native scroll range and indicator clearance on AppKit. | `cargo test -p exact-macos --test navigation_insets appkit_navigation_scroll_keeps_native_range_and_indicator_clearance` | holds |
| `1123/web-edges` | D17 emits inherited local values, explicit zeroes and independent sibling overrides in both web products. | `cargo test -p exact-static-web --test dimensions local_inset_owners_publish_inherited_edges_and_keep_siblings_independent` | holds |

## Which rectangle to use

A session has one document. A content owner is a native container that
allocates space to part of that document. A box reads what reaches it
inside that allocation. These three rectangles can change independently.

In `caltrain_cover_and_sheet_clear_once`, a 390-point sheet sits over a
402-point document. Its 20-point left and 10-point right insets leave
360 points for a child at 100% width. A length of 100vw still means
402 points. As the sheet’s top inset falls from 106 to 47 points, the
form moves up 59 points. Its first control reads zero local top overlap
in both positions. The presenter stays put.

Use LLP 1245.000 for the host transaction and LLP 1263.000 for the
available Contract spellings, diagnostics and host-specific support.
The case numbers below identify scenarios. A passing property covers
only its stated observations.

## Document, owner and box

### D1 — One viewport per session

A screen fits only the sessions it owns. An embedder places its own
session and can reserve space with the child controller’s
`additionalSafeAreaInsets`. Measure the session view after fitting.
Viewport units, document segments and `env(safe-area-inset-*)` belong to
that document. With `viewport-fit="cover"`, use the full bounds and
report the exposed edges. With automatic fit, an ordinary document
fits the safe rectangle.
A native primary container can occupy the full bounds and fit its own
content. Keep automatic document insets at zero in both cases. A modal
presentation, the scale of its presenter and the current title height
cannot select root fit.

### D2 — Content owners

A route, tab page, sheet or arranged pane gets its allocation from the
mounted view. Sample bounds, insets and keyboard overlap together in
its coordinates. Identify a report by node and generation. Coalesce
pending callbacks, resample after cancellation and discard detached
reports. Withdrawing one owner must leave its neighbours intact.

### D3 — The content root

For contained content, subtract the remaining clearance once to obtain
the containing block for percentages and positioning. Author padding
is inside that block. A covering owner exposes the full allocation.
Choose coverage per owner. A covering window can present a contained
sheet. Its background can fill the sheet while the form clears its bars.

### D4 — Taking an edge

`-exact-safe-area-ignore="container top"` lets an adjoining box take
the top band. Retain the other edges and the keyboard region. Resolve
logical edges in the reader's direction. The controller decides where
its view extends under bars and which side carries a vertical bar.
Taking a region changes neither that decision nor a sibling’s allocation.

A route with intrinsic height can take the bottom edge without moving
its root. Include the container bottom choice in native change detection
and in the route’s `ControllerMargins` row. A missing row restores the
default. A keyboard-only choice or an edge taken by a child leaves the
route’s clearance alone. Toggle the edge on a stationary route with
minimum margins disabled in `controller_bottom_policy_survives_a_stationary_route_and_keeps_minimum_margins`.
Require the minimum setting to stay at 2 while the bottom flag reads
0, 1 and 0.

### D5 — Lengths

Use `max(16px, var(--exact-safe-area-inset-left, 0px))` on a box taking
the left edge for a minimum of 16 points. Adding the two terms asks for
16 points *beyond* the obstruction. Keep observations as distinct terms
through arithmetic. Equal numbers from different edges cannot pay for
one another.

### D6 — Reading geometry in logic

Prefer percentages and container units for sizing. Where logic needs
geometry, publish a coherent committed sample (LLP 1263.000 D5).
Bound feedback. A box that moves itself out of the band it reads must
never expose the oscillating intermediate frames. A later independent
change can start evaluation again.

When development tools report `layout.unstable-insets`, identify the
readers whose computed layout still changed on the last pass. Report
only the local edges they read that changed. Give both measurements
in points. Use the test identifier of the same mounted generation
after rollback, or the slot and generation if the reader has no name
or never committed. Clear the evidence when the next turn begins.
Keep this diagnostic out of mobile release builds.

### D7 — Presentations and keyboards

Document dialogs and banners keep their logical parent for actions
and inheritance. Measure them in the document viewport. Stop the
geometry, native chain and inset walks at the top-layer box. A scroll
or clip above it cannot consume the document band. If a native sheet
or anchored popover supplies an allocation there, use that allocation
instead. Use the same rule for descendants of the box.

In UIKit, a nontransparent background color on the dialog itself at
mount gives the author its surface. Present it over the document and
keep modal focus and dismissal. To center a box, set
`position="absolute" inset=0 margin="auto"` with a width and
`height="fit-content"`. A manual popover with its own background
and no light dismissal can draw a banner. Set `top=0 left=0 right=0`
on the absolute box. Leave controls outside the banner reachable.
An explicit sheet height or grabber takes precedence over paint.
A background on a child leaves the presentation alone.

An anchored native popover owns its content. The controller supplies
the bounds and safe area. Use the controller’s own guide even when
the arrow changes sides. UIKit can draw the arrow outside those
bounds. Do not add a second allowance for it. The presenting
controller’s edges remain available through the native hierarchy.

A named UIKit panel opts into sheet adaptation with explicit
`navigationDetent` heights. For example, on a `column` with
`id="details" popover="manual" navigationDetent="medium large"`, use
`width="100%" height="100%"` to fill the safe rectangle in both
presentations. UIKit chooses the floating size and when to adapt.
Give the popover’s `adaptiveSheetPresentationController` the requested
heights and grabber. Never feed a measured sheet size back as the
popover’s preferred size. A fold can change the presentation while
preserving the controller, anchor and content.

An anchored panel without heights stays a popover and uses the authored size.
Apply that size when the panel changes and again before showing it.
Install the presentation delegate before UIKit chooses an adaptation.
The two `dialog_popover_anchor` tests check reopening, live resizing,
a moving control and a partially clipped control. They also check that
an alert has no anchor and that an action sheet has a fallback anchor.
The HTML popover mode controls light dismissal independently of this
choice. The portable document validates the sheet settings and keeps
its popover. Only UIKit adapts the panel. Keep menu and alert
presentation separate. Reserve intrinsic
`fit-content` measurement for a sheet with a content-driven height.

Use the immediate presenter for nested sheets. Follow the presented
controller through detents, adaptation and dismissal. When a dialog
and a modal route overlap, check both orders of presentation. A new
panel waits for a live presenter. Check that cancelling dismissal keeps
the original content attached.

Determine docking at the screen controller. A floating keyboard can
span a narrower child and touch its bottom. Convert the docked rectangle into the
child’s coordinates before intersecting it with the child’s bounds. When
the system has already enlarged or moved the sheet, clear only the
remaining overlap. A 34-point bottom band inside 200 points of docked
overlap requires 200 points in total. An undocked keyboard is an
occluding rectangle for reveal. It cannot reserve an entire edge.

During an interactive Back transition the docked guide can move to the
side with the outgoing controller. When an editor in the same window has
focus and the reported keyboard still spans that window, use the live
guide’s vertical extent. Release the space when focus leaves the session
or the notification moves offscreen. The viewport, fold and local guide
readers use the same rectangle (LLP 1263.002 D2).

In Duo Lab, an explicit return request transfers first responder with
UIKit’s transition coordinator. Only the returning field can claim
focus from the editor on the outgoing page. Its ancestors stay covered
until Back commits. On cancellation restore the cover and the editor.
Plain Back and explicit dismissal request no transfer. Check which
field receives the next character in `duo_keyboard_handoff`.

### D8 — Margins and readable content

Read the target view’s resolved margins and readable guide. Keep
directional and physical input distinct and honour controller minima
where enabled. In a grouped list, charge only the margin remaining
inside the column. A change of column can change that amount.

A readable region used for padding can differ from the readable
content guide on the same view. Compare the text’s two side gaps with
the region and the guide reading with the guide’s frame. For corner
adaptation use the horizontal result on the sides and the vertical
result above and below. An edge may need no additional clearance.

### D9 — What a box reads

`var(--exact-safe-area-inset-top, 0px)` reads local overlap. For a bar
106 points deep, a stationary overlay reaching the top reads 106 and
a child already below it reads zero. Put padding on that overlay and
leave the map under it. Use `env(safe-area-inset-top)` for a photo
whose height should follow the window while the title collapses.
Use the mounted native chain for raw ancestor measurements. A missing
target takes the fallback. A measured zero wins over the fallback.
To share a reading with a sheet, read it at the source and pass the
value as a prop. Keep that source live while the sheet is open. A
local read inside the sheet still uses the sheet’s own geometry.

### D10 — Layout regions

Keep the region and physical edge in the length operand. Document
`env(-exact-<region>-inset-<edge>)` readings distinguish corner-safe
bounds, margins and readable content. Local observations clip the
requested guide to the reading box. Observe only requested inputs.

## Reservations and native controls

### D11 — Reservations

Keep the source of additional clearance. Apply a controller’s additional
insets through the controller. Its reported safe area already reflects
that reservation. Remove any contribution made by the layout itself
before deriving a new contribution. Descendants pay only what reaches
them. Withdrawing a reservation must restore the original edges.

On a descendant box, `-exact-safe-area-padding="20px"` adds 20 points
inside the box on each edge. It leaves the box's own reading alone.
Ordinary padding adds space but contributes no unsafe depth. Project the
incoming band into the box, add its reservation, then intersect the
result with each reader. A scroll view consumes the incoming band.
A reservation inside its document still reaches the children there.
Keep keyboard and region readings in their original coordinate space.

Accept one to four values in physical CSS order. Each can be a
nonnegative px length, zero or `auto`. Resolve `auto` on each selected
edge before layout. For example, `auto 0` reserves the platform default
above and below, with no space at the sides. Use zero when the host
has no default. Store each resolved length as an unsigned 16-bit count
of 1/64 point units. Reject overflow, percentages and expressions that
read the reservation.

The Apple metric is 16 points per edge, measured with
`safeAreaPadding` on iOS and macOS. It stays fixed across text sizes.
Link the metric into the selected style so changing a controller inset
requires no measurement of default padding. Compare against the
native modifier in the iOS acceptance test. Do not derive this length
from a controller margin or the depth of an unsafe region.

Keep safe-area padding separate from an edge waiver on the same box.
Check `layout_env_1245::reserved::box_padding` for nested boxes,
changing side bands, ordinary padding and withdrawal.

On a descendant, `-exact-additional-safe-area="0 0 -20px"` subtracts
20 points from the bottom band passed to children. Project the incoming
band into the box first, apply each signed change and stop at zero.
The box keeps its frame and its own reading. A positive value increases
the band without adding padding. A child that reads the band can use
it in its own padding. Replacing a value starts from the incoming band
again. A missing class arm or zero removes the adjustment.

Accept one to four signed px lengths or zero in physical CSS order.
Round each to the nearest 1/64 point, with ties away from zero, and
require the result to fit a signed 16-bit integer. The policy carries
the incoming `-exact-safe-area-ignore` choice separately, so a box
can reach a controller edge and still pass a modified band to its child.
Reject combinations with safe-area padding. A navigation root or tab
panel cannot stand in for a mounted page.

On a keyed page, send the signed edges to the mounted view controller
or AppKit route pane. Replace only the page’s contribution to
`additionalSafeAreaInsets`. Record it on that native object before
setting the property, since the setter can trigger layout. Do not infer
it from the effective inset, which the system can clip. On removal,
subtract the previous contribution from the current native value.
Layout continues to use the measured edges until the host reports a
change. Never pass the request down as a second reservation.
Check `route_adjustment_waits_for_the_native_report_without_charging_children_twice`
and `zoomed_inspector`.

For descendant adjustments, check `signed_box_adjustment_changes_only_the_band_passed_to_children`
and `duo_additional_insets_leave_the_box_on_the_controller_edge`.

### D12 — Bars

Projected headers and toolbars occupy their native positions once.
Preserve the scroller and let the host move the bar. When an edge only
translates a document, reuse the measured rows. In the D12 check, move
the top through 106, 98, 90, 82, 47 and 106 points with a 96-point
padding floor. Require zero text measurements and zero solver work at
82 and 47, where the used padding stays fixed. Narrowing the available
width must still allow text to wrap.

A page chooses which bars its view can extend under. On iOS, set
`edgesForExtendedLayout` and `extendedLayoutIncludesOpaqueBars` on the
page controller. When either changes, ask the navigation controller
for layout. Read the resulting bounds and safe area together. A bar
outside those bounds contributes no inset. Keep the same content
scroll view and let UIKit adjust it.

For a vertical bar the page supplies a preference. The navigation
item specifies which controls to compress. Custom containers defer
to the selected child. Read the resolved edge from the local trait
and the resulting insets from the controller. A compression request
does not predict the side or size of the bar.

On iOS a final direct row with `role="toolbar"` and literal
`toolbarPlacement="bottom"` supplies the page’s toolbar items. A plain
empty view between or beside actions denotes flexible space. Use
`view flex=1` to keep that spacing in the authored layout. Preserve
the row when any visible child cannot project or there is no action.
A projected action crosses only its own row’s cover. A disabled item
and a spacer cannot dispatch. The navigation controller shows the
destination’s toolbar and restores the source’s on cancellation.
The scroller uses its automatic inset once.

For an authored overlay, reserve the band once with local safe-area
padding. Extend the list’s wrapper back into the band. Keep the list’s
own clearance active so its document, indicator and visible accessibility
frame all clear the overlay. Size the overlay from the same local inset.
A second bar in flow takes its own height and margin once.

In a standalone iOS app, use `hatch="scroll-edge-bar"` on the overlay
box and set `data-edge` to `top`, `bottom`, `left` or `right`. Declare
the hatch for iOS and the data key `edge` in the manifest. The hatch
keeps a transparent container mounted. On iOS 26 and later, attach one
`UIScrollEdgeElementContainerInteraction` to that container. Use the
route’s nominated content scroll view in the same page. Reuse the
interaction through resizing. Remove it for `none` or a missing target.
The interaction controls the system effect. The reservation determines
clearance even when the interaction is absent.

### D13 — Reach and extension

A background can extend into a band without moving its label or changing
its hit target. A scroller can extend its native frame to an adjoining
edge while keeping its first item clear. A composer or another pane
between the scroller and the edge breaks that adjacency. Check drawing,
hit testing and the visible accessibility frame separately.

For a button at the foot of a page, give the background its own
noninteractive box. Let that box ignore the container’s bottom inset
where the button meets the guide. A gap breaks the connection. Keep
the caption above the paint and the button inside the guide. Read
geometry from the button. In Duo Lab, Reach checks the pixels on
both sides of the edge, native hits and the frames exposed to XCTest.

For a photo at a safe edge, extend only its paint (LLP 1263.001 D2).
Keep its frame and the sharp bitmap inside the guide. In Duo Lab,
`duo_extension_keeps_the_photo_inside_the_safe_guide` checks the top
and bottom through a navigation round trip. On AppKit,
`image_extension_follows_the_local_title_bar_with_one_bitmap` moves
the same photo between owners and changes the local insets.

### D14 — Scroll insets and edge effects

Give each scroll view one writer. Start with the host’s automatic
adjustment. Compare it with the obstruction at the final port and
credit matching padding once. Preserve refresh space, the current
reader position and the host’s edge effects. Do not copy content
padding into the indicator tracks.

When a fitting document first gains vertical travel as its frame
shrinks, the old top and bottom were both visible. Preserve the top
if automatic adjustment chose the new bottom during that frame
write. Leave active motion and interior positions alone.

A window can narrow before its content owner during a fold. For each
overhanging side, limit the automatic indicator contribution from the
owner’s native band to the current window band at the scroll view. Deduct
the part UIKit clears. Keep the content and accessibility clearance,
independent reservations and authored track margins. Fixed tracks retain
their own values. Resume using the owner’s full band as soon as it fits.
Check `foldingIndicators` in `s1_fold_host`.

LLP 1263.000 D5.1 specifies the five independent inputs on `scroll`
and `list`. The `-exact-scroll-` prefix takes `inset-adjustment`,
`content-inset`, `indicator-adjustment`, `vertical-indicator-insets`
and `horizontal-indicator-insets`. Withdrawing an override returns
that property to host policy. On AppKit check both ends of the native
scroll range as well as the scroller clearance.

### D15 — Native views and containers

A map, text view or collection keeps its native behaviour. Measure its
own guide before imposing more clearance. A split column, inspector
or tab page has its own owner. Keep the selected page mounted through
changes to the bar. A modal presentation contains focus and hit testing.
An explicitly undimmed stop permits interaction behind it.

For a vertical split with an intrinsic secondary height, measure the
scroll content independently of the current allocation. Add the pane’s
own top and bottom safe area once. UIKit chooses the resulting frame.
The content’s height limit applies before adding the safe area.

### D16 — Containers, folds and windows

Use the window allocation for the document and the actual column
for container sizing. Moving a Duo strip between edges can change
layout even at constant width. The hinge separates segments and stays
fixed during keyboard movement. A sensor occlusion, an aspect-fit guide
and overscan each need their own observation. Read UIKit’s divisions
and occlusions on the view that owns the allocation. A region’s frame
includes its margins and can extend past that view. Its kind alone
does not identify a particular sensor. Keep the system’s activity bit
even when the region is inactive (LLP 1263.000 D5).

On AppKit distinguish the content view’s safe rectangle, the window
content layout rectangle and the screen’s safe area (LLP 1263.000 D2).
Read the two areas beside a camera housing from the same display.
Their origins follow the window and its mounted pane (LLP 1263.000 D5).
Only the session installed as the window’s content view controls the
title bar. An embedded session takes its allocation from its parent
and its safe edges from AppKit (LLP 1252 D3).

A negative additional inset can move the safe rectangle beyond the
view. Keep each signed AppKit view edge in `exactNativeChain`. Reserve
only the part inside the view for layout. A negative top edge clears
the previous top gap immediately. The opposite edge keeps its own
clearance. Window content and display exclusions remain nonnegative.

### D17 — Web and other hosts

Use browser environment values at the document and inherited custom
properties for local overrides. An explicit `0px` stops inheritance
on that edge. A sibling still reads its own ancestors. A modal dialog or
open popover takes viewport defaults even inside a cleared parent.
A detented route sheet follows its placement (LLP 1263.000 D2).
On other hosts use their reported system bars and occlusions. A known
unobstructed edge is zero. Leave an unavailable measurement absent.

## Cases and checks

The last column gives a way to investigate a case. Where it names a
test, start there and verify the rest on the indicated host. In
particular a simulated owner sample cannot establish native placement,
animation, focus or pixels.

| Cases | Observable behaviour | Check or remaining observation |
|---|---|---|
| C1, C2, C3 | Portrait bands, landscape sides and status bar changes clear once. | LLP 1245.000 S3 root fit, including a visibility change at fixed width. |
| C4, C5 | Rotation and tiled windows use coherent view bounds. | Rotate an open sheet and resize the containing window independently of the display. |
| C6 | The embedder places the session and reserves space through the child controller. | In `s1_fold_host`, resize a child session inside a screen and vary the child controller’s insets at fixed size. Check the allocation, local edges and unchanged outer session. |
| C7, C8, C9, C10 | Inline title, large title, cancelled pop and search preserve the visible row. | `moving_edge_applies_bar_settings_and_moves_the_first_row_once` checks the guide, mounted field and row through Back. Sample cancelled transitions separately under LLP 1263.002 and LLP 1263.004. |
| C11, C11a, C11b | Tab placement, minimisation and a projected toolbar follow the selected controller. | Duo Lab Moving Edge and Bottom toolbar. Repeat in a collapsed split. |
| C12, C12a, C13, C14 | A projected header vacates its slot. A vertical bar, cover strip and inner bars clear the reported edge. | Duo Lab Vertical bar, Strip and Carousel under LLP 1245.000 S4. Change orientation and strip side independently. |
| C14a, C15 | Keep occlusion activity independent of the local fold edges. | Camera lists active and inactive regions. Segments checks both axes and restores the fallbacks when the division no longer separates the page. Camera activation on hardware remains open. |
| C16, C17, C23 | The document keeps its size during a cancelled drag on one segment and through dismissal. | `duo_page_sheet_keeps_the_document_allocation` checks that the page travels and returns while its scroll view follows the local guide. |
| C18, C24a, C26 | Changing stops changes local bounds, background interaction and residual keyboard clearance. | `duo_sheet_detents_follow_the_live_presentation` checks the undimmed stop and types into the Medium sheet. Require the field to stay focused and check all four edges of both pages. Compare each scroll view with its own guide and the keyboard (LLP 1263 R136). |
| C19, C20 | Floating and compact-height sheets follow their own guides. | `duo_form_sheet_follows_the_window_edge` and `duo_sheet_detents_follow_the_live_presentation` check floating placement and edge attachment through rotation. |
| C21, C22 | Full-screen and nested presentations resolve the immediate owner. | `duo_fullscreen_clears_the_window_and_restores_the_presenter` and `duo_nested_sheets_follow_the_immediate_presenter`. |
| C24, C24b | Content-sized sheets and adapting popovers settle against native placement. | `fit_sheet_measures_children_while_owner_updates_edges_and_width` checks layout. `duo_sheet_detents_follow_the_live_presentation` checks the mounted sheet after growth and shrinkage. `duo_popover_moves_between_anchors_without_inheriting_the_presenter` checks a compact popover on both sides of its anchors. `duo_adaptive_popover_follows_the_granted_sheet` checks the compact sheet, dismissal and a subsequent fixed panel. `document_dialog_and_banner_observe_only_their_overlap` checks geometry and inset lengths inside a clip. `duo_document_dialog_and_banner_follow_the_session` checks placement, modality and taps outside the banner. |
| C24c | The lower pane fits its content plus its own safe area. | `duo_fitted_pane_measures_content_independently_of_the_allocation` checks growth and shrinkage. `fitted_panes` compares the mounted frames in a split. |
| C25, C27, C28, C29, C29a | Docked, floating and hardware keyboards preserve reveal, resize policy and tracking. | D7 and LLP 1263.002. In Duo Lab, use Keyboard List for reveal across a fold, Resizes Content for the four region choices and Keyboard Tracking for the guide and edge constraints. Check floating and hardware keyboards separately. |
| C30, C31, C32 | Artwork can reach an edge while its controls honour an opt-out and minimum padding. | D4, D5 and LLP 1263.001. In Duo Lab, `duo_art_and_edge_choices_follow_the_page` checks the picture, captions and both bottom treatments against UIKit. `duo_padding_is_local_and_reversible` checks the larger of the side band and 16 points, plus fixed and automatic reservations through removal and restoration. |
| C33, C33a, C40 | Adjacent and contained scrollers keep content, tracks and effects independent. | Duo Lab Carousel and Composer, D13–D14 and LLP 1245.000 S3–S4. Only the list reaches under the side strip. Its text and accessibility frame stay clear. |
| C34 | Each view reports its own margins, corners, readable region and guide. | Duo Lab Margins and `view_margins` compare readings and text edges with UIKit within half a point before and after exchanging directional margins and restoring them. |
| C35, C36 | Logic and reservations follow the reader’s own column. | LLP 1263.000 D5. Change only the column minimum, then withdraw it. |
| C37, C39 | Edge bars and surface reach have distinct effects. | D11–D13. Duo Lab Bars switches from a transparent filter to an opaque one and back. Reach checks adjoining and separated surfaces under system chrome. |
| C38 | Extending the controller under translucent bars preserves the first line’s window position. | D12. `duo_extended_edges_keep_the_first_line_at_the_guide` changes the edges and opaque-bar flag on the same controller and checks the frame, guide, scroll view and line. |
| C41 | Controller numbers stop at the top of the containment chain. Named relationships can cross a presentation. | Duo Lab Ancestors and `check_ancestors` compare the mounted views and layout lengths with UIKit within half a point. Change the sheet container’s extra insets, restore them and dismiss. In Captures, change the presenting navigation controller’s inset while the sheet stays open. See LLP 1245.000 S3. |
| C42, C43 | Embedded views and split columns follow native containment. | LLP 1263.000 D6 and LLP 1263.001. Collapse a column and check for stale ancestors. |
| C44 | Feedback settles or refuses without an intermediate frame. | D6. Duo Lab Feedback exercises both stable positions. `inset_feedback_names_the_wrapping_reader_after_rollback` checks the unstable spacing, two refusals and a successful retry after an independent input. |
| C45, C46 | Aspect fit and television overscan leave the document independent. | Measure the standalone guide and focused control on their respective hosts. |
| C47 | Window chrome and screen exclusions can change independently. | `window_content_and_display_do_not_follow_view_clearance`, `window_content_and_screen_insets` and the D14 AppKit check. |
| C48 | Mobile browser viewport, local overrides and segments follow the browser. | D17. Compare computed edges on the cover and inner screens with a dialog open. |
| C49, C49a | Other hosts report their own insets. A painted app bar clears content once. | Compare system and app bars separately on Android and test an unobstructed host. |
| C50 | Modal focus enters and returns. Reached controls expose their visible accessibility frames. | `duo_sheet_buttons_move_the_same_controller` requires all four edge readings on the presenter and the sheet, including readings below the fold. Replay the taps from XCTest. Compare the Done button and the accessible presenter button with their UIKit frames within half a point at each stop. Verify that the presenter accepts taps only when exposed. Check VoiceOver focus order separately. |
