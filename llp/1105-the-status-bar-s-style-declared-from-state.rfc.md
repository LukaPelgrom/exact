# LLP 1105: The status bar's style, declared from state

**Type:** RFC
**Status:** Implemented for linked UIKit apps and status icon contrast on Android 11 and later
**Related:** LLP 1172.023.000, LLP 1242
**Governs:** `apple/system-bars/SystemBars.swift`, `apple/tool/tests/navigation/system_bars.contract`, `android/hybrid/app/src/main/java/exact/android/window/StatusBar.kt`

## 1. Declarations

A page can request light text over a photo and dark text when a compact header
covers the photo. The app knows which header is showing. UIKit owns the bar,
its geometry and the resulting changes to the safe area.

```
column status-bar-style=(compact ? "dark-content" : "light-content") status-bar-animation="fade"
```

`status-bar-style` describes the text. `auto` uses the nearest explicit UIKit
appearance on the view or an ancestor. A dark appearance gives light text and
a light appearance gives dark text. With no override, UIKit supplies the
default. An invalid bound style contributes no preference.

`system-bars-hidden` requests status bar hiding and home indicator auto-hiding.
An explicit false requests visibility. UIKit decides whether to honor a
request. The declaration leaves navigation bars, tab bars and scroll indicator
insets under their existing owners.

## 2. Controller scope

The window and each presented navigation stack hold separate preferences.
UIKit chooses the controller to consult as a sheet changes size or covers
the screen. A page in a pushed stack competes only when it is the top page.
A sheet can request hiding while its presenter keeps light text.

Inspect the retained declarations and their view ancestors at the end of
each scene application. Check again in the navigation controller's
`didShow` callback because UIKit can attach the revealed page after the
revision that popped the detail page. Skip missing placements, hidden branches and branches
with zero opacity. Resolve style and visibility separately. A descendant
wins over its ancestor. Between branches, compare layer depth at the split,
then scene order. Removing the winner reveals the next preference. Without
one, use the controller's normal behavior.

Request a UIKit update only when the resolved value changes. The winning
declaration can request a 0.3 second fade with `status-bar-animation="fade"`.
The default is `none`. Animation alone creates no row. The update schedules
no extra layout pass in the engine.

## 3. Scope and checks

The Apple build selects the controller source for a plan with a style
or visibility declaration and for a reloadable host with native hints.
An animation alone does not select the source. Both development templates
advertise the linked controller preferences as `system_bars` (LLP 1242 D2).
Check that withholding that capability still admits animation alone, scroll
policies and view margins in `loaded_scroll_policies_require_a_capable_template`.

The linked app uses controller-based status bar appearance. The manifest's
fixed `host.ios.statusBarHidden` option opts out of controller control on
systems that honor it. Other hosts do not consume these UIKit preferences.

Run `cargo test -p exact-apple-tool --lib status_bar_declarations` to check
link selection with and without a declaration. Run
`cargo test -p exact-apple-tool --test navigation_phase system_bars_follow -- --ignored`
to read UIKit preferences in both the plain and colour-scoped builds at
seven checkpoints covering insertion, removal, push, presentation, dismissal
and pop. All seven must match, including the automatic style inside a dark
view and both controller preferences while the sheet is up.

Put the first and last controls against the four local safe edges. Compare
their window coordinates with the top page's UIKit safe area layout guide,
including the presenter's and the sheet's guides separately. Allow less than
half a point per edge. After restoring the bars and again after popping the
detail page, both controls must return to their initial frames.

A label can meet the guide and still lose its first letters to a rounded
sheet corner. Keep the label's frame against the guide. Use the sheet's
local corner insets (LLP 1263.000 D2) as top, left and right padding on
the text. The page already consumes the rectangular safe area.
`status_bar_sheet_text_clears_the_local_corners` checks the remaining
padding at each side and its removal when the corner report goes away.

After each toggle and during sheet presentation, find the top control by
its test identifier. Compare its top with its own controller’s guide in
page coordinates at each commit from the first window attachment through
the next checkpoint. Require at least one sample.
Read configured buttons from their configuration and fall back to the
current title for buttons without a configured title.
UIKit can change its guide later than the visibility preference or leave
it unchanged. The control must follow the sampled guide within half a point
at every observation. The last sample must reach the settled guide. Run
`cargo test -p exact-apple-tool --test navigation_phase status_bar_samples`
to reject a missing sample, a stale endpoint or a control that moves late.

## 4. Android status icons

On Android 11 and later the last declaration in canvas paint order that
intersects the status bar chooses its icons. Use the first content pixel
when the window reserves the top inset. Apply the displayed transform,
height, scroll position and ancestor clips before testing the intersection.
A covered page, closed dialog or transparent branch cannot win.

`auto` follows the local colour scheme. Without a visible declaration
the system theme chooses both sets of icons. Navigation icons always
follow that theme. Set both bars from the theme before the first frame.
Keep the last choice throughout predictive Back, even without a preview.
Sample the settled scene on completion, cancellation or callback removal.
Android 10 keeps its theme defaults. Android does not animate or hide
the bars on request.

In the Android canvas probe, moving the badge out of a rounded corner
must change the winning declaration. Scrolling it past the top edge must
restore the parent. Removing that parent’s preference leaves no override.
