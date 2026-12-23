# LLP 1263: Landmarks and declarative host capabilities

**Type:** Research
**Status:** Complete
**Systems:** Contract, Core layout, Apple, web, Duo Lab
**Related:** LLP 1123, LLP 1172.007, LLP 1172.013, LLP 1245.000 S3, LLP 1248, LLP 1263.000, LLP 1263.001, LLP 1263.002, LLP 1263.003, LLP 1263.004
**Scope:** Which platform behaviors remain available when an app moves its screen definitions into Contract?

## Findings

Landmarks exercises capabilities in combination. A photo fills a moving header. A map extends behind a bar while the badges keep clear of that bar and the keyboard. A sidebar can retain search focus while the result list occupies the other pane. The distinction that matters for a port is who owns each fact and when it changes.

### R1. Three different pieces of evidence

| Evidence | Observation | Limit |
|---|---|---|
| Mechanically migrated Landmarks template at `51e32047c05ce77a530ec71136fa15f784523e82`, iOS compiler tree `59c8d5e8b6` | First 20 diagnostics include six unresolved reads of five names, thirteen attribute errors and one unknown function. | The list is capped. Repeated errors do not count independent capabilities. |
| Trial with a window environment length and a stationary padded map overlay | All six name errors disappear. The first 20 diagnostics now include nineteen attribute errors and the function error. | This is a diagnostic experiment. A clean build and matching frames are separate checks. |
| Standalone iOS port with five native view types | 13 checks on a 402 × 874 phone, seven on a small phone, six on folded Duo and two on open Duo. Native actions align at y = 66 points. Gallery image bottom and title top agree at 389 and 403. | Simulator observations of one implementation. The 31 general template scenarios and two open Duo scenarios have different assertions. Physical hardware, full frame parity and original-source compilation remain open. |

To repeat the compiler comparison, copy the template's app directory with its modules, migrate `app.contract` with `contract migrate`, then run `contract build app.contract --target ios --json` in that directory. Keep a fresh copy for the trial. Replace the window term with `env(safe-area-inset-top)`. Place a stationary absolute overlay over the map, pad its four edges with the corresponding local insets and position the badges relative to a child filling the inner box. Remove only the displaced declarations and reads. Compare diagnostic classes and locations. An image height containing `50cqh` needs a separate check of the container basis even if name resolution succeeds.

An uncapped rerun at `9a004608ae` raised the diagnostic limits in the CLI, lowerer, type checker and syntax parser from 20 to 10,000 in an isolated build. The migrated template produced 43 errors (36 unknown attributes, six unknown tokens and one unknown function). The trial produced 32 (31 attributes and one function). The difference comprises the five measurement declarations and their six reads. Production limits stay in place.

Of the remaining errors, 23 concern transfer, including previews. Four concern safe-area exclusion and image extension. The others each occur once, for `decoding`, `navigationInspector`, `keyboardgeometrychange`, `searchResultsPlacement` and `escapeHtml`. These are lower bounds on the work. An isolated literal `height="calc(50cqh - env(safe-area-inset-top) / 2)"` fails with `lower-attr-value`. Test the dynamic heights against the actual container before claiming photo equivalence. A viewport unit cannot stand in for a pane.

The diagnostic cap hides later lowering failures. Isolating transfer on a copy exposed five grouped lists with both `appearance="auto"` and `listStyle="inset-grouped"`. The migration in LLP 1172.013 §4 step 2 keeps the list style, ids and keyboard policies on all five. Compare the migrated and hand-written plans separately from checking transfer, app sources and host admission.

### R2. A moving reader changes the question

For a 62-point window top, a controller top of 106 and a child starting 80 points below that controller's top, a sufficiently tall child reads 26 locally. When the title collapses to 47 the child reads zero. The window still reads 62. Replacing every occurrence of `var(--map-top)` with a fresh local read would make the position of a badge an input to its own position.

The compiler treats arbitrary variable names in style rows as design tokens. The five template declarations store measurements. A design token cannot supply a mounted controller's current allocation. Core already measures overlap and stops ordinary local reads at a consuming scroll view. The measured compiler also borrows an unused local edge to identify a keyboard term. A formula mentioning all four edges leaves it no spare edge.

A 466 × 678 headless Chromium fixture with explicit local CSS variables exercises the overlay geometry. With 16-point clearance and a 74 × 46 badge, the badge starts at (292, 582) for an 84-point right strip and 34-point bottom band. Switching the strip to the left and setting a 280-point keyboard moves it to (376, 336). Hit testing selects the map at (32, 32) and the badge inside its rectangle across five states. This checks CSS box behavior with injected measurements. Native gestures and automatic browser measurements need independent evidence.

### R3. Which code still belongs to the app?

| Boundary | Platform responsibility | App responsibility | Design |
|---|---|---|---|
| Window, route, descendant | Measure safe bands, adjusted scroll insets, keyboard overlap | Choose which space to read, photo crop and badge margins | LLP 1263.000 |
| Info presentation and photos | Adapt a presentation, own Back, extend pixels | Select a landmark and tab, author actions and alternative text | LLP 1263.001 |
| Search | Focus, keyboard transitions, placement | Query, result identity, empty state | LLP 1263.002 |
| Transfer | Offer representations, target acceptance, lift and cancellation | Membership, order, duplicate policy | LLP 1263.003 |

### R4. The section and the visible edge

An open Duo search list can scroll its section while the header stays visible. The section’s committed frame and the header’s normal slot bound its travel. UIKit already has the adjusted edge and the active gesture. A lightweight header can have no view of its own, leaving its label in the section beside the rows. Mount the header when eligible so the hit target follows the drawing. LLP 1263.004 defines this case.

### R5. The last card in a nested strip

On the iOS 27.1 Duo simulator, a controller reserved 84 points on the right. Its vertical list had zero adjusted right inset. UIKit gave a full-width horizontal strip inside that list 84 points, and a strip ending at the safe edge zero. The full-width strip also received zero when its contents fit exactly. Growing the contents restored the 84 points.

After a switch from cover to automatic fit, a strip with 256 points of overflow could keep an offset of 256 even though the last card now needed 340. Restore the right edge only for a reader who was there already. When both the controller and the host report the same 84 points, writing the offset before crediting UIKit can move the reader from 340 to 424 and back. The probe in `s1_fold_host` records each write during the transfer. It also checks an interior reader and a drag. LLP 1245.000 S3 governs the policy.

### R6. Launch the folded app from its icon

An explicit URL can hide a missing default. On a fresh folded simulator the migrated app opened Home. Opening `/landmarks` explicitly showed the gallery. The app already declares that path in `start_url`. Use the declared path on a fresh window, keeping the choice with the router (LLP 1212.003, LLP 1242 D3).

Check the gallery with no launch argument, then Home with an explicit root and Collections with its own link. A window with saved navigation must follow its restoration path. Opening the gallery before restoring a different stack would give the gallery an opportunity to start work before it disappears.

### R7. A fixture has to reach the app

Thirteen original hostless scenarios reached the migrated app’s data module. The entry imported a JSON file, so compiling the entry alone stopped all thirteen before the first observation. Run the original scenario bodies with the app’s own import through the native development build (LLP 1208 D4). Five checks observe badges, the map, gallery, detail and collection layouts. Four more read committed collection edits. Two exercise search focus and a new location with the same inspector selection. Two open context menus.

Remove the earned badge from the first landmark in a copy of the data. Opening the badge list must fail the check for `badge-1001`. Restore the data and run the same check again. This distinguishes live fixture data from a constant answer. It does not measure home indicator clearance on a device.

Running the 31 original tests individually on the migrated app gives eighteen hostless passes. The menu cases each aim at one landmark, choose Favorite by name and check the appended ID in the committed collection (LLP 1172.025.000 §1.5). The search scenario checks filtering, the empty state, pushing a result, Back and clearing the field. The inspector scenario selects Activities, dismisses Info and delivers the next location to the navigation root (LLP 1172.025.000 §1.4).

The keyboard case checks that results are absent at launch and present after focus and a resting overlap of 300 points with an empty query. It then releases the measurement (LLP 1172.025.000 §1.6). Native presentation and timing need a separate host replay. The complete file parses, including the eight transfer scenarios. A single hostless run passes eighteen cases and reports the required hosts for the other thirteen. R79 and R80 cover all eight cases that name iOS. R81 covers all seven that name macOS. Six also name iOS. Four web-only scenarios still lack a passing replay. A pass on one host leaves the other named hosts to check separately.

### R8. A visible label can outlive a wrong edit

A detail title alone does not tell whether Favorite appended the correct landmark. Read the computed collection after the data turn. Adding and removing a favorite, accepting a picker selection and confirming deletion exercise four original assertions on nested fields. Changing one expected ID must identify the mismatching path. The same read can check the initial query and the depth of an inspector stack. UIKit still owns the side-strip gesture and search field.

### R9. A sheet has two sizes

On an iPhone 17 simulator running iOS 27.2, a medium sheet in a 402 × 874 window had a local width of 402 points. UIKit displayed it at 386 points. A 44-point button with 16-point margins measured 42.25 points high with 15.36-point margins on screen. At the large detent it measured 44 points high again. The bottom safe area stayed at 34 local points.

Compare Info with a button in a separate UIKit navigation sheet with the same grabber and detents. Both controls began at y = 430.39 in the window at medium and 78 at large. The Landmarks picker matched the reference rectangle within half a point through expansion, reduction, a cancelled drag and reopening. The recorded short drag moved the sheet edge from about 415 to 467 and back. Activities stayed selected. Dismissing Info returned to the same detail and one Back returned to the gallery. These observations cover settled frames and interaction. They do not establish the cost of every transition frame.

In a separate UIKit sheet, focusing a text field expanded the sheet before the keyboard finished opening. Its guide and the converted keyboard both covered the last 328 local points. Resigning focus restored the medium sheet. The resting guide covered the bottom safe area while the keyboard overlap was zero. The focused medium geometry in the conversion test is synthetic (LLP 1245.000 S3).

### R10. A search with and without a selected page

On the open Duo simulator (iOS 27.1, 951 × 669 points), the same search field can put its results in two different places. At `/`, the empty detail uses the projected column starting at x = 320. At `/landmarks`, UIKit gives the selected page the full window width and a 320-point left safe area. Both put the first result at x = 340.

A separate UIKit double-column split with a transparent navigation bar and a child results controller measured a zero window top inset and a 24-point top inset on the detail and its child. The child’s vertical scroll view reported an adjusted top inset of 24 and an initial vertical offset of −24. Resigning search focus left both values unchanged.

At the default text size the header occupied 40⅓ points. In Landmarks the first row began 40⅓ points below the empty detail’s list top and 64⅓ points below the selected page’s list top. Both positions returned after a 240-point drag, a native clear and a new query. The selected page also kept its adjustment after closing and reopening the device with Info visible and returning to the gallery. The two measurements distinguish the header’s own height from the clearance UIKit supplies (LLP 1263.002, LLP 1263.004).

The release velocity matters for the intermediate assertion at `/`. A simulator replay moved from (600, 315) to (600, 75) at 960 points per second and lifted immediately, matching the original 250 ms movement. The eighth row started 586⅓ points below the list top and settled 93 points above it, satisfying the 340-point upper bound. A second replay moved at 300 points per second and held for 200 ms before lifting. The same row settled 356⅓ points below the list top. Both restored the first row to 40⅓ points after clearing and retyping. Keep the bound for the original gesture. Measure displacement separately when testing a drag that stops before release.

### R11. What covers the inspector?

There are three independent surfaces above the split controller’s material. The visit’s content view can hide it even with a transparent route and list. The route and list can each hide it even with a clear content view. Test the controller independently by mounting the same visit twice around a collapse, starting with a distinct sheet background. Check that only the attached controller goes clear, and that the sheet recovers its own color and opacity. Compare transparent content with the grouped list defaults separately (LLP 1263.001 D1).

On the open dual display the system material became visible only after all three surfaces yielded. Forcing both fills clear in the contract also made the compact sheet’s white cards disappear into the white background. The resolved color alone cannot establish who supplied it. An explicit declaration can produce the same pair of colors as a grouped default. Read the compiler’s authored flag and leave both colors in the scene so the same visit can regain its grouped background without another layout.

### R12. Choosing a value and repeating a press

A UIKit segmented control with two titles divides 370 points equally by default. On the iOS 27.1 Duo simulator, assigning widths of 148 and 222 points and giving each segment a `UIAction` with its own accessibility identifier preserved both widths, both identifiers and the 44-point hit targets. Tapping the selected segment delivered no action, value change or primary action. Momentary tracking cleared selection. Keep the two button actions for a tab list that permits repeated presses. Use the published selection as the authority (LLP 1263.001 D1).

The Info picker only assigns a value. In an iOS trial the app supplied a native segmented control, sent the key through `events.change` and read the selection back from a prop. On the same simulator the 248-point row split into 99 and 149 points. Folding with Activities selected transferred the panel to a sheet with a 342-point row split into 136 and 206 points. Both targets stayed 44 points high. Switching back to Map and reopening preserved the selected identifier and the visible panel. This measures the app-owned control. The shared tab list still needs each press and its individual test target.

AppKit exposes a single-choice row through a segmented cell. On macOS, overriding the control’s child lookup prevented identifier assignments to the native segments, even when the override simply forwarded to AppKit. Filtering hidden children at the cell preserved the per-button identifiers and keyboard focus (LLP 1252 D3).

For Info, declare the row as `role="radiogroup"` and each button as `role="radio"`. Bind `aria-checked` to the same value that chooses the panel. The Map and Activities actions only assign that value. Keep their identifiers, 2 to 3 width ratio and 44 point minimum height. This selects the host’s segmented control on both Apple platforms without an app-specific view.

On the iOS 27.2 Duo simulator the two targets still covered 248 points in the column and 342 in the sheet. The edge taps and end restoration in R82 passed. Choose Activities before folding, tap it again in the sheet and check that Activities stays visible. On macOS, narrow the window from 1100 to 390 points with Activities selected, choose Map in the sheet and widen it again. The column showed the map and its Location row. These observations cover a choice with one selected value. A tab whose second press performs an action still needs that press.

### R13. What belongs to a Mac grouped card?

Measure a grouped form twice, once on the window and once in an attached sheet. Hide the scroll background and sample the centre of the card away from text, corners and separators. On macOS 27.2.1 a transparent capture of a 410 × 385 point form at 1× gave black at 8/255 opacity in light appearance and white at 8/255 in dark appearance in both windows.

Check the overlay on a coloured ground. At the same point, a background of sRGB (51, 133, 222) gave (49, 129, 215) in light appearance and (57, 137, 223) in dark appearance. Both values held in the two windows with ordinary and increased contrast. Sample the card separately from the separator. The latter reached 20/255 opacity over the clear background.

All 16 captures showed three lines for four visible rows. The card spanned x = 20 through 389. The lines spanned x = 30 through 379 at y = 110, 175 and 240. A line occupies one point between rows in this sample. The pixels immediately above and below each line matched the card. A black or white overlay of 12/255 over the tinted card predicts every line sample within one byte per channel. Applying 20/255 over the card would count the card twice.

The fill belongs to the section. An explicit list colour belongs to the list and an unpainted pinned header borrows it. Test the header’s position and the layer’s fill through a change of appearance with an inset applied. A matching opaque colour cannot establish ownership. LLP 1258.003 D4 governs the selection.

### R14. Which inset belongs to a UIKit row?

Put a five-row inset grouped table in a navigation controller. Use the default content configuration, a star on the second and fourth rows and disclosure indicators on the last three. Capture both reading directions in light and dark appearance. Read the label and cell frames in window coordinates and sample each line at 3×.

On the Duo simulator (iOS 27.1), the 466 and 951 point windows both reported 84 points of right safe area in left-to-right layout. The cards began at x = 20 and measured 362 and 847 points across. On the phone simulator (iOS 27.2), the 402 point window had no side inset and the card began at x = 16 with width 370. These outer margins belong to the controller.

All 48 lines began at the label, 20 points inside the card for plain rows and 60 for rows with the star at the default body size. Each ended 20 points before the trailing edge even beside a disclosure indicator. The distances mirrored in right-to-left layout. Each line occupied the last point of its row. There was no fifth line. Drawing the system separator over the secondary grouped background gave the same sampled sRGB values as the table, (231, 231, 232) in light appearance and (56, 56, 59) in dark appearance.

LLP 1263.004 D5 uses the measured inner distances. A change in the controller’s safe area can move the card without changing those distances. The measurements cover this configuration only. Custom cells, other text sizes and swipe interactions need separate comparisons.

### R15. Where does the section text start?

An inset-grouped table in a navigation controller supplied a default header, a plain text row and a footer. Six simulator runs measured the leading edges of the three label frames at 3× display scale. In left-to-right layout the phone at 402 × 874 on iOS 27.2 placed the card at 16 points and all three labels at 36. The Duo at 466 × 678 and 951 × 669 on iOS 27.1 placed the card at 20 and the labels at 40. In right-to-left layout the row ended 20 points inside the opposite card edge, including on the Duo with its 84-point right safe area. The footer extended one display pixel beyond the row label and the heading extended two. On the open Duo the three right edges were 847, 847⅓ and 847⅔ points.

In the open Duo inspector the list began at 587 points, the Metadata heading at 619 and the Coordinates row at 627. A fixed 32-point label inset missed the row by eight points on the Duo and four on the phone. LLP 1263.004 D6 follows the card and its text inset independently. This comparison covers the default text size and plain rows. An image can move a row’s title farther inward.

### R16. A badge can fit while its symbol is too small

On a 402 by 874 point iPhone simulator, the map and route filled the window. Opening the five badges left the toggle 50 points above the bottom edge. The 76 point badge tiles alone could pass every frame check while a default-size hexagon hid behind each white glyph. Measure the system image with its requested font (LLP 1172.006 §1 and LLP 1252). In each 3× screenshot, count pixels within 12 levels per RGB channel of the badge color in the central 60 point square. The reference and the corrected host both gave 141 by 158 pixel bounds on all five hexagons. Omitting the font reduced their width to 49 or 50 pixels.

In the collection editor the name, description and grid each left 26 points at both sides. The Select button began 20 points inside the card. The first tile began 20 points below the button. Check both distances relative to the native button because its intrinsic height can change. These are native view observations, separate from the authored tests in R7.

### R17. A symbol-only command can lose its foreground

On an iPhone 17 Pro simulator with iOS 27.2 the collection editor gave Delete a system red foreground. Its header button had a symbol and an accessible name but no caption. The bar kept the action and lost the colour. The scene needs the button's own foreground independently of the caption. LLP 1172.007 E7 lets UIKit resolve the tint. In light and dark appearances Delete was red both before the alert and after Keep. Back stayed disabled until Done. Opening the collection by URL and pressing Back after Done returned to the home menu.

### R18. A zero inset can change the grid below a button

Select with zero padding measured 72 by 34 points. The reference measured 48⅓ by 20⅓. Both cards left 20 points above and below Select. At 17 point body size the UIKit label measured 48 by 20⅓. A button width of 47⅔ moved the final letter to a second line. With outward title rounding and the box supplying both insets, the button measured 48 by 20⅓ and the card matched the reference height of 394⅓. Its top still differed by 1⅔ points. At the largest standard text size, the 62⅓ by 27⅔ point title fit on one line in a 63 by 27⅔ point button.

For AppKit push cells the measured width of each of three captions at 13, 17 and 23 points exceeded the rounded text width by 24 points. Keep this allowance on AppKit. LLP 1258.003 D1 distinguishes an axis with two authored insets on UIKit.

### R19. The editor can be taller than its text

The missing 1⅔ points in R18 came from the Name field. A 17 point label measured 20⅓ points high. A borderless UIKit text field with the same font measured 22. With 16 points of padding on each edge the field grew from 52⅓ to 54. The Description field, grid and first tile then began at 282, 462 and 522⅓ points down the window, matching the reference on the 402 by 874 point iOS 27.2 simulator.

At the largest standard text size the field measured 61⅓ points including padding. In both runs the Description field kept its explicit 120 point outer height. Compare the single-line editor with the native control at each size and measure a label with the same sample separately (LLP 1172.006 §1).

### R20. A stable field frame can hide a keyboard difference

Typing in Name left the field and grid at the same coordinates in both hosts. After Return the reference had no keyboard and the port still had one. The single-line field has an Enter hint and no submit handler. Compare first responder ownership as well as the final frames (LLP 1263.002 D3).

### R21. Scroll travel and the accessible frame can disagree

On the 402 by 874 point iPhone simulator, the collection editor reached the same last row in both builds. The grid ended at 520 points with the keyboard up and 814 after Return. Yet the scroll view reported the entire 874 point window to accessibility even while the keyboard covered its lower portion.

Read the scroll frame, the Name field and the grid at rest, on focus, at the end, after Return and back at the top. With the visible area from LLP 1245.000 S3, the frame began at 116 points throughout. Its five heights were 724, 430, 430, 724 and 724 points, matching the reference. The two content frames kept their positions at each checkpoint. On the Duo simulator, changing just the share of an inset paid by document padding left the accessible edge aligned with the reorder target.

### R22. The accent can stop at a navigation boundary

The grouped list supplied a tint while the symbol renderer read the label colour. Giving the symbol its platform colour exposed a second loss. Resolving the default accent to a literal produced blue even inside a purple view. Keeping the accent live repaired an ordinary list. In a split route both the image and its parent still reported blue. The route content view sits outside the ancestor that supplied the accent. LLP 1263.004 D7 carries that accent across the controller boundary.

On the Duo simulator with iOS 27.1, the most frequent saturated icon colour in Landmarks was RGB (97, 85, 245) in the reference and the repaired build, folded, expanded and folded again. The intermediate literal colour was (0, 136, 255). The glyphs still cover less area in the repaired build. The expanded primary column also retains a grouped card, separators and disclosures. Compare those independently of colour.

### R23. A correctly measured row can shrink the leading symbol

On the Duo simulator with iOS 27.1 a standard UIKit cell and a sidebar cell both supplied a large body symbol configuration. The compact title started at 80 points and the sidebar title at 74. The images had different intrinsic widths but shared a center within each layout. Fitting each image to the reserved layout slot shrank all three symbols.

With LLP 1263.004 D8, the visible building, map and book in the compact list measured 23⅓ by 22⅔, 22 by 21 and 18 by 23 points. The reference measured 24 by 22⅔, 22 by 21 and 18 by 23. The open sidebar retained those dimensions but centered the symbols two points left of the reference. The app’s explicit 12-point gap adds four points to the grouped default. Treat alignment and the expanded presentation as separate checks.

### R24. A sidebar can precede the first detail

On the Duo simulator with iOS 27.1 the home route expanded from 466 to 951 points with a 320-point primary column. Its navigation controller remained a direct child of the screen. Selecting a detail at the same width installed the split controller and made the sidebar button appear. The reference offered that button before selection.

With LLP 1263.001 D1 the expanded root and selected detail use the same native split arrangement. The primary page reported 82 points of top and bottom clearance. The secondary stack reported 320 points on the left and 84 on the right. Folding returned the primary page to the screen with 24 points above and 34 below. Check controller identity across selection and clearing, a one-point gap and disappearance of the second frame. A secondary stack with zero pages exposed Hide Sidebar but lost Show Sidebar after the first tap. A blank native page gave UIKit the missing navigation item. In both the reference and the revised host the two controls measured 40 by 40 points at (256, 28) and (24, 28). After reopening and selecting the first destination, the Asia strip began at (320, 377⅔) in both. The section name had the same frame but appeared as static text in the reference and a generic element in the revised host. Check accessibility and sidebar row style separately.

### R25. A heading can have the right frame and lose its text role

The Asia section label in R24 had the header trait. A query for static text returned zero matches in the port and one in the reference. On iOS 26.5 the same difference affected both the mounted and synthesized text fixtures. A bare label did not supply the missing trait to a direct traits read. Use the two explicit traits in LLP 1263.004 D9. Keep the heading role on grouped content and verify the replacement control on reuse.

### R26. A picture link can lose its corners on first display

The first card in the Asia strip measured 196 by 140 points. Its control had a mask of zero width and height. Styling runs before mounting assigns the new bounds. This also leaves a resized link with its old mask. Use the frame from the publication that supplies the paint, as for a plain box in LLP 1263.003. Check that the mask excludes the corner and keeps the far edge on first display and after widening the link. Scrollers still need the live bounds origin.

### R27. Equal travel can hide a clipped card

On the open Duo simulator the vertical list occupied 951 points. It reserved 320 on the left and 84 on the right. The Asia strip’s 658 points of content travelled 111 points inside a 547 point reading area in both builds. The port stopped drawing at x = 867. The reference showed the next photograph to the screen edge.

A wider native viewport alone lost the start of the strip. UIKit supplied both insets for a wide scrollable child placed directly in the list. A plain group filling only the safe width yielded zero on both sides. The list’s own measured padding credit distinguishes that group from a fixed gutter. Reuse the scroll adjustment in LLP 1245.000 S3 for any remainder. The first card still starts at x = 348 and the last ends at x = 853 after a swipe. The accessible width stays 547. No card needs a new layout.

### R28. A button can lose its foreground without losing its tint

On a folded Duo simulator the prominent glass button over the photograph had black text on all five launches. It turned white after opening the device. A UIKit button in the same parent had white text, the same indigo tint and no explicit foreground. Clearing the configured label’s attributed text in a plain title update reproduced the loss. Leave the label to the configuration under LLP 1258.003 D1. All five launches then showed white text, as did four launches of the reference. The test on iOS 26.5 also checks that recycling releases the configuration.

### R29. A compact card can cover the native sidebar

The Duo simulator on iOS 27.1 placed the first row at (20, 82) in a 320-point primary column. The reference and the port agreed on the 280 by 52 point hit area. The port retained a grouped card, separators and three disclosure symbols over the column material. Clearing only the generated fills and the content backing exposed UIKit’s material without changing the scroll’s 82-point top and bottom insets.

With LLP 1263.001 D1, a fresh expanded root had no selection. The selected trait followed Landmarks, a nested landmark, Collections, Map and Landmarks again. All three link frames stayed fixed. Hiding and showing the sidebar preserved the search field and the detail strip’s position in both builds. Folding the home page brought back the card, separators and arrows. The probe checks duplicate links, a full-width visit key and a change of background ownership while attached. The check covers a grouped list in the shared native split. It leaves other split presentations and desktop sidebars open.

### R30. A gradient with the right stops can still draw nothing

On the Duo simulator with iOS 27.1 the first three photo overlays measured 196 by 140 points. Their gradient layers measured zero by zero. The UIKit style pass saw the view’s previous bounds. The route and sheet probe on iOS 26.5 reproduced the failure on first display and resize. Sharing the clip’s published size fixed both. Giving the probe a stale initial frame still fails the first check.

Compare the central 496 pixels of each of the first two Asia cards in the expanded view. Across the lower 210 rows the mean absolute channel difference from the reference fell from 28.76 to 2.56 on a scale of 0 to 255. Across the upper 210 rows it stayed at 1.33. The measurement includes the captions and does not establish exact text or image sampling parity. See LLP 1263.001 D2.

### R31. An inline photo and a promised file serve different receivers

Four unchanged scenarios read the migrated app’s drag offers. A card and a tile each provide a name and literal HTML containing a photo. Neither offers a standalone JPEG. A collection with landmarks offers JPEG files and an empty collection offers nothing. The card also supplies its ID under the app’s own type. All four passed in the authored runner and count toward the eighteen in R7.

Read the mounted source through LLP 1263.003 D1. This checks the formats before a lift. A receiver still needs a host test to prove the promised data arrives or a drop changes the collection.

### R32. The insertion can trail the clip by one turn

With a stationary drag over a horizontal AppKit strip, scroll to B, return to A and release before the run loop delivers the last scroll action. The worker window inserted at B and then displayed A. The direct window inserted at B and kept displaying B. The same window hit and the same 32-point safe edge accompanied both failures.

The scroll view already knows the new position. Send its queued report before resolving the drop (LLP 1263.003 D2). Keep the viewport offset in native coordinates. The app’s existing scroll action chooses the gap. This requires no second measurement of the cards or new display callback.

### R33. A scroll action can change the final UIKit hit

A simulator probe supplied the local drag session and a queued action on a real scroll view. Moving the content by 120 points carried a receiver out from under the pointer. Taking the hit before the action delivered to that old receiver. Sending reports first left it untouched. Returning the content to its origin at release delivered once. A repeated release and an item replacement delivered nothing more.

Keep the scroll view and window as the geometry owners (LLP 1263.003 D2). This probe isolates event ordering. It supplies the action directly and does not measure physical drag timing.

### R34. The keyboard moves more often than its policy changes

An owner report can include the keyboard even when its depth is zero. Every affected scroll view can also ask whether the keyboard changes its usable height. Looking up `interactive-widget` on each query made the default case walk the entire binding table. A 64-read check observed 64 scans. Keep the policy with the plan and each overlap with its own content view (LLP 1263.002 D2).

In a focused test with the engine crate optimized, nine batches of 100,000 lookups on 1, 128 and 512 authored rows took median times of 4.5, 188 and 760 ns per default lookup. Reading once brought each median below 1 ns, with one scan across all nine batches. An explicit `resizes-visual` also needed one scan. These figures measure policy lookup alone. Frame time includes host and layout work.

### R35. Highlighting a match must preserve the result’s name

The same result on the open dual display exposed “Alps E urope” for a search for “e” and “A lps Europe” for “a”. Each match starts a new font run. The title and continent are separate paragraphs. The scene supplies “Alps Europe” for either match to both Apple presenters (LLP 1172.023.000 R8).

The scene tests move a boundary between two letters, change the enclosing paragraph into a box, and replace a nested picture’s text with its authored label. They check hidden decoration, punctuation, a label on the whole result and the difference between live and inspected inert content.

### R36. A search can outlive its toolbar field

A sidebar search retained “e” across a fold but lost the keyboard. At the handoff the field had focus. On the next turn the same controller held another field with the same text. The old field could no longer receive input. Keeping the split mounted did not prevent UIKit from ending the edit.

Resolve the editor through the search controller after the sidebar moves (LLP 1263.002 D1). On the simulator, typing “e”, “u” and “r” across the open, folded and reopened displays produced “eur” without refocusing. The visible list measured 547 by 381, 382 by 284 and 547 by 381 points. The first row started 40⅓ points below its top each time. After a scroll dismissed the keyboard it stayed dismissed across both moves. That second run also exposed a separate change in reading position.

### R37. A second offset write can move a resting list on every fold

After typing “e” and scrolling 230 points to dismiss the keyboard, the first result moved by 116 points over three round trips. Keeping the search route fixed was insufficient. In a trace the top inset grew from 24 to 82 points. UIKit changed the offset from 206 to 148, keeping their sum at 230. A later change at another edge restored 206. When the bar shrank, UIKit added 58 again.

Keep the search route for policy and sample the result controller for geometry (LLP 1263.002 D1). Account for UIKit’s leading adjustment once when the extent changes (LLP 1245.000 S3). The simulator probe changes both leading insets while applying bottom clearance. It rejects even a temporary extra offset write. Two runs of three round trips on the foldable simulator kept the reference row 189⅔ points above the visible list origin at all twelve stops, with the keyboard dismissed.

### R38. Search is a destination in the detail column

Covering an empty detail with results left a newly opened landmark at the root of its stack. The first button in the side strip then opened Share. Place the results controller at the root instead (LLP 1263.002 D1). A landmark opened from that list has a native Back destination, even when the router has no earlier detail visit. The router retains any selection under search.

On the open foldable simulator the large title measured 196 by 34 points before the push and after Back. The list started at 82 points, fell to 24 as the title collapsed and returned to 82 for a new query. A 240-point drag moved a row 230 points on screen and 172 relative to the visible list. The first 58 points of the difference belong to the title. On a search over a selected page, closing the field restored the selection and retained the query. The probe also checks that dismissal leaves the result controller detached.

### R39. Follow a visible row through a controller change

When a list leaves its window, UIKit can withdraw 24 points of safe area or 82 points including a title. A pending owner report can supply the entire amount before the receiving controller reports. Undoing UIKit’s offset change at that instant moves the reader by the same amount. Keep the native movement through the interim contribution (LLP 1245.000 S3).

After the drag in R38, track the top of result 1011 relative to the visible list through three close and open cycles. Its top stayed at 414⅓ points at all seven readings. The native title returned on expansion, moving the list and row together. The first result stayed 131⅔ points above the list. The comparison uses settled frames. It does not measure animation smoothness.

### R40. Moving an AppKit page between windows

Moving a page from a full-size document window into a titled window changed the clip origin from (176, 320) to (204, 362). The document and its padding stayed the same. The difference matched the change in the two leading safe edges. The window callback installed the new insets without the position correction used during layout.

Use the existing correction for a primary scroll whose padding reads a safe edge (LLP 1252 D3). In the AppKit navigation inset test, the original point and a point near the trailing edges survive the round trip. Both limits follow the native range. The clip and scroller together clear each edge once, with partial credit and with zero credit. Removing the reads returns the adjustment to AppKit.

### R41. A drop belongs to the receiving window

A document behind a sheet accepted a local drag aimed at a point in the document. The hit test found a receiver at the same coordinates in the sheet. The drop code then converted the point using the document’s height. A text drop also asked the document to install the sheet’s field editor.

Use the pointer input window for both checks (LLP 1252 D3). Register its accepted types on the sheet pane. In the spring window test, a card held across navigation reaches a sheet with 17 points of left clearance and 29 points at the top. A hit 35 points across and 18 down inside the receiver reports (52, 47) in the sheet before and during the drop. An exit from the document leaves this preview alone. AppKit inserts a text drop after the existing draft in the sheet’s editor. The test supplies drag callbacks to real windows. It does not exercise system drag recognition.

### R42. A UIKit sheet moves independently of the card inside it

The simulator reported (201, 408) for a point at (52, 121) in a nested sheet. The receiver offsets were correct. Converting the window point through the presenting session included the sheet’s position in the window. Card frames begin in the sheet’s own viewport. Use that viewport for the client point and keep the shared viewport for columns mounted inside the session (LLP 1263.003 D1).

On the foldable simulator, place a receiver at the safe corner of a navigation page in a medium sheet. Sample a preview, increase the top inset and expand to large before release. Repeat in a second sheet above it. With a fixed receiver offset of (35, 18), the first sheet reported (52, 121) and (43, 161). The second reported (52, 121) and (43, 153). The same values matched UIKit with the device open and closed. Previously all eight client points differed. The probe supplied local drag callbacks and used UIKit for presentation, layout and hit testing.

### R43. Compare the drag with the current card frame

A press read the new card position after a resize, but the in-process drag handler read a zero origin. Subtracting the frame from the client point gave (52, 47) at preview and (43, 79) at release. With the same geometry refresh as native actions, the handler recovered (35, 18) both times. The receiver moved from (17, 29) to (8, 61) between the two samples (LLP 1263.003 D1).

### R44. Drag inside a presented page

In a release build on the foldable simulator, open a sheet and use XCTest to lift a link and drop it 35% across a card, halfway down. The card began at the navigation bar’s bottom edge. Compare the client point minus the card origin with the receiver offset. Both builds delivered the item once and ended the drag. Counting items alone missed the error.

| Posture | Card width | Previous error (x, y) | Corrected error (x, y) |
| --- | ---: | ---: | ---: |
| Open | 653 | (149, 276) | (0, 0) |
| Closed | 450 | (8, 280) | (0, 0) |

All measurements are in points. Each result held at hover and release with the same compiled app plan. The corrected offsets were (228⅔, 70) and (157⅔, 70). This checks recognition and delivery in a stationary sheet. R42 checks changes in presentation between callbacks.

### R45. The insertion follows the visible gap

On the open foldable simulator the first two Favorites cards began at 348 and 558 points in both builds. Lifting the first card and moving past the second card’s midpoint opened the second slot. Releasing exchanged the cards. Moving out of the strip before release closed the gap and left the original order intact.

For an item outside Favorites, add a source link for landmark 1018 to the sidebar in a test copy. Keep the row and handlers unchanged. Entering from the left opens a gap at the start. The first card moves to 558 and its midpoint moves to 656. Releasing at 593 placed the new card first. Crossing that midpoint and releasing at 685 put it between 1001 and 1021. In each case the gap predicted the resulting order. This tests a continuous native drag. The authored scenario enters directly at the destination.

### R46. An invisible collection highlight still casts a shadow

Each collection paints a highlight behind its preview while a drag is over it. The outer shadow sits beside the highlight to escape clipping. Its opacity stayed at one after the highlight disappeared. The two shadows overlapped in the space between adjacent previews.

Compare the strip from x = 594 to 606 and y = 355 to 551 points on the open foldable simulator at three pixels per point. With identical app plans, the mean red channel at rest rose from 209.88 to 255 out of 255, matching the reference. During a drop the empty collection showed its highlight and shadow, accepted one item and returned to a white margin. The same Core Animation fade now drives the face and its outer shadows (LLP 1258.003 D2).

### R47. A strip can scroll inside a wider native view

On the open foldable simulator, Favorites had a 547-point clip and 868 points of content. The native view was 951 points wide with 320 and 84 points of side clearance. Comparing the content width with 951 reported a vertical axis with zero travel. Opening an insertion gap widened the content to 1078 and changed the reporting axis. Both states scroll horizontally. Their ranges are 321 and 531 points. Use the same clip width for reporting and painting (LLP 1245.000 S3).

Scroll Favorites by 91 points and fold the device. Removing the sidebar inset before narrowing the window leaves a temporary clip of 867 points. UIKit can then limit the offset to one point. With the idle offset preserved across that change, the second card began 147 points inside the clip on both displays.

Drag a card across the bottom edge of the strip. The one-point insertion marker extended below the row, increasing the measured height from 140 to 140.65625 points. The native view narrowed from 951 to 547 points. In one diagnostic run the offset moved from 91 to 111 while the pointer was still down.

Use the row height as the upper bound on the reported document height when vertical overflow is hidden or clipped (LLP 1172.023.000 §9). With the same app plan and a test drag source in the sidebar, the view stayed 951 points wide and the offset held through 14 cancellations. Four started at zero, six at 91 and four at 321. In the release app, compare the visible strip before dragging the first card and after cancellation at offset 91. Each color channel differed by at most one level out of 255.

### R48. Landmarks in an AppKit window

At 390 by 844 points the compact route opened on Landmarks. The featured photo began at y = 52, the top of the window’s content layout area. At 900 by 700, enter “fuji” in the toolbar search field on Home. The result and Map row both received hits at their centers. Opening Map kept the editor and query. The map filled the 580-point detail pane and the badges ended 16 points above the bottom. The offscreen capture establishes map bounds only.

Scroll the gallery by 435 points, resize to 390 by 550 and return to 900 by 700. Repeat with search results scrolled by 323 points. Each content capture matched its own starting image byte for byte.

Scroll Favorites by 91 points at 900 by 700. Resize the window and return. Compare with a separate `NSScrollView` using the same document and viewport sizes. Growing the viewport first reset the offset to zero at 1250 by 960. Growing the document first preserved 91 points on five of six round trips. At 1250 by 805, only 55.5625 points of travel remained. Both views returned at 56 after display (LLP 1252 D3).

For the drop cases, supply window points and local items through AppKit’s destination callbacks. In the compact window, the center of Favorites placed 1018 between 1001 and 1021. Moving onto a collection closed the gap. Dropping 1012 at that same center moved it to the second slot. Collection 1003 gained a photo offer after receiving 1016 and refused the duplicate and an unrelated type. Dropping 1016 on the collection page also produced its tile.

At 900 by 700, keep the pointer at x = 610 over the open gap. Scroll the strip by 105 points and release. The new card takes the second slot. At 285 points it takes the third. In each case releasing in the same turn as the scroll and waiting for a displayed update gave identical images. Returning to zero just before release restored the second slot. At 900 by 420, scrolling the outer page by 160 points put the strip’s center under the toolbar at y = 4. The drop was refused and the gap closed. These observations exercise the mounted app with a test double for `NSDraggingInfo` (LLP 1263.003 D2). Physical gestures require a separate check.

### R49. The map and its controls follow different edges

On the foldable simulator, launch Map expanded, close the device and reopen it. Compare settled captures with the reference at three pixels per point. Below y = 490 pixels on the cover and below y = 270 pixels to the right of the 320-point sidebar on reopening, the mean absolute difference in each color channel was under 0.004 on a scale of 0 to 255. The sidebar differed by up to 4.04 on the same measure. These captures check framing after the transition. They cannot detect a jump during it.

Measure the active window. The default screenshot API returned the cover size rotated while the app occupied the expanded display. On the iOS 27.1 Duo simulator, keep the badges open while folding and reopening. In window coordinates the map’s UIKit safe layout guide ran from (320, 24) to (867, 635) in the 951 by 669 window and from (0, 24) to (382, 644) in the 466 by 678 window. The window’s own guide began at (0, 0) in both sizes. The map filled the window. The button stayed 29 points inside the map guide’s right edge and 16 above its bottom edge. Reopening restored the guide, button and badge strip. Showing and hiding the badges changed the accessible label and preserved the button frame. With the badges visible, drag 108 points to the right across the exposed map. Two markers moved 98 points while the button and first badge stayed fixed (LLP 1263.000 D1).

On macOS 27.0.1, open Map with the badges visible. Resize the content view from 900 by 700 points to 840 by 540 and back. The map measured 580 by 700, then 520 by 540, then 580 by 700. With the default window style the map began below the toolbar and reported a zero top safe inset. With `viewport-fit="cover"` on the root it extended behind the toolbar and reported 52 points at all three sizes. Both runs kept 21 annotations and showed the badges below the toolbar. The Mount Fuji map in the Info sheet reported a zero top inset in both configurations.

In a 900 by 700 AppKit window with content under the toolbar, hiding and restoring the toolbar changed the map’s top safe inset from 52 to 32 points and back. The map retained its 580 by 700 frame. Its center and span changed and returned to their original values. The badge group stayed 16 points from the bottom and right. MapKit resolved 21 places. In the separate Info sheet, resizing from 900 by 700 to 390 by 620 and back changed the map width from 820 to 310 points and back. The sheet’s top inset stayed zero and the map stayed centered on the selected place.

Check imagery and markers separately in the visible window. In one run MapKit reported a fully rendered map with zero annotations. The first window capture showed terrain, and the next showed place markers after 21 annotations arrived. The Info sheet showed the selected place on the map. An immediate AppKit bitmap showed a grid. After ten seconds the offscreen bitmap was blank and the foreground bitmap showed terrain and labels but omitted marker icons visible in the window. A bitmap alone cannot establish that the live map failed to draw.

### R50. Back and Clear on the expanded display

Replay the two open-device scenarios with XCUITest in a 951 by 669 window on the iOS 27.1 simulator. The Contract runner stops at the coordinate tap syntax. Check the visible results in the release app. For the state checks, observe the exported navigation stack and the bound field value in diagnostic builds with identical app plans and bytecode.

Open Landmarks, tap card 1016 and open Info. The selected stack grew from two visits to three and then four. Tap the side strip at (903, 148) once. Info disappeared and the featured image returned. The next exported stack contained just the original Home and Landmarks visits.

On Home, type “e” in Search. Drag up 240 points from (600, 315). Result 1011 ended 105⅓ points above the list top, satisfying the upper bound of 340 points below it. Tap Clear at (227, 621). The list disappeared and the bound value became empty. Type “a”. Result 1015 began 40⅓ points below the list top for both queries, within the specified half point of 40.

### R51. A fractional change after resizing the gallery

Scroll to the end of the gallery at 900 by 420 points. Resize to 1250 by 960 and back. Growing the clip against the old document lost the last two continents. Applying growth first and contraction last (LLP 1252 D3) kept North America and South America visible.

On a display with one pixel per point, the gallery clip began at y = 1108.21875 and returned at 1108. A separate flipped AppKit document with the same 52-point top inset and sizes gave the same three origins. The document grew from 580 by 1528.21875 to 930 by 2162.21875. The clip grew from 580 by 420 to 930 by 960. The reported distance from rest includes the top inset.

In Favorites, begin at 900 by 700, scroll 91 points and repeat the resize. The horizontal offset stayed at 91. The four card images returned to their original 196 by 140 frames. Their layers retained 270 by 193 bitmaps after enlargement, up from 197 by 141. Compare positions separately from exact pixel equality. The instrumented builds produced the same final captures as the release app.

### R52. A compact phone above the default split threshold

On a 375 by 667 point phone simulator, open the mountain detail from the gallery and rotate. Width alone admitted a 320 point sidebar, leaving 347 points for the detail and removing Back. With the session’s compact horizontal trait, the detail took all 667 points. Its title began at x 26 and measured 589 points wide, matching the reference. Rotating back restored a 297 point title at x 26. Back returned to the gallery after a selection and to the root after a direct launch.

The last location row remained reachable in the sheet in both orientations. On the dual-screen simulator the open inspector’s 280 point scroll view transferred to a 374 point sheet scroll view when folded and returned to 280 on reopening. These checks cover navigation and geometry. R82 measures the picker’s touch targets and the row on a second fold.

### R53. The name and footprint of Back

In a 667 by 375 point phone simulator, Back named Landmarks after a gallery selection and Sections after direct launch. A title alone expanded the control to 138 points. Minimal display on the originating navigation item kept the 44 point square at (38, 24) for both paths. Each tap returned to the named page. The two apps matched on the dual-screen simulator as well. The vertical strip exposed a 38 point square system control with an empty automation label. Folding and reopening kept one such control. Tapping it restored the gallery. These observations establish geometry and destinations. Speech output and long-press menu contents remain unverified.

### R54. Toolbar groups on two axes

The detail header groups Favorite and Collections together, with Share and Info outside the group. Flattening all four actions placed Share 5.5 points too far right on a compact phone and Info 16 points too high on a vertical bar. Keeping the group boundaries with native fixed spaces reproduced the reference geometry on both axes without specifying widths.

On the 375 point phone simulator, the four buttons began at 149, 205, 261.5 and 319 points. Toggling Favorite preserved the frames. Rotation moved each origin 270 points to the right. On the open dual-screen simulator the vertical origins were 189, 249, 301 and 361 points. The gap inside the group was 14 points and each outer gap was 22. Folding moved each origin down 50 points and reopening restored all four. These measurements describe the tested layouts. UIKit owns the distances.

### R55. The status bar over a scrolling photo

On a 375 point phone the document initially sat below the native scroll edge and indicators. Ordering every view again during navigation raised it above both. Restoring just the document's position changed the navigation controller's preferred status bar style from dark content to light content. Rebinding the scroll view and requesting another status bar update independently left it dark.

With ordering limited to the outlet's siblings, UIKit chose light content above the photo, dark over the article and light again after returning to the top and presenting Info. The heading returned to y = 337.5. A repeated navigation layout test keeps an overlay above the outlet while preserving the sibling order inside the scroll view.

On the open 951 point dual display the reference showed light icons on the detail photo. A standalone two-column UIKit split with the same photo and a 320 point sidebar reported the default style and showed dark icons both on direct display and after a push. The port matched that split. Leave the choice to UIKit when the page declares no style. These cases do not test an explicit status bar style.

### R56. A system weight on two Apple hosts

The detail heading requests weight 700. At 28 points the emphasized system role gave “Mount Fuji” a width of 132.996 points on the phone, matching UIKit semibold. UIKit bold measured 136.650 points. On the Mac the same role picked bold. A role alone cannot express a numeric weight on both hosts.

Applying a weight trait to the system font matched the native advances for all nine named weights at 17, 28 and 44 points on each host, upright and italic. Between named weights the text engine uses the continuous Core Text trait. AppKit's system font convenience method can round to a named weight. The fallback check mixes the title with an emoji at weight 650 and keeps the title's face through resizing and a cache reset.

### R57. WebKit can change an edge without a resize

In a visible `WKWebView` with `viewport-fit=cover`, open a sheet and vary the bottom of the enclosing controller's `additionalSafeAreaInsets` from zero to 21, then 47 points. Hold the bounds fixed. The Duo simulator reported 34, 55 and 81 points in both UIKit and CSS. The SE simulator reported 0, 21 and 47. Neither delivered a window resize. A reader listening only for resize kept its first answer until a two-point width change. Observing the CSS band followed every change, including restoration (LLP 1263.000 D2).

On the open Duo simulator, a 480-point web view at the left edge reported no right inset. At the right edge the same width reported 84 points. The bottom sheet kept that right inset and the 34-point bottom inset. A centered card at 951 points reported zero local insets while the document retained both bands. On SE the large sheet began at y = 32, clearing the 20-point status area and a 12-point gap. Its local top inset was zero.

### R58. A resource can be the only safe area reader

In a fixed-size AppKit window, a text label read all four edges through `exactViewport()`. The content view reported 11, 31, 23 and 17 points in top, right, bottom, left order while the label kept four zeroes. The plan had no fit or style dependency. Selecting the view observer and delivering its ordinary inset report through the resource turn lets the label follow the view (LLP 1245.000 S1). A second test sends 34⅓ points before open. Rebuilding that value from layout units gives 34.328125 points and changes a comparison against 34.332.

In a release UIKit app, change the session fit from cover to contain and back. The open Duo simulator reported 84 points on the right and 34 at the bottom. The SE simulator reported 20 points at the top. Both cleared every edge on contain and restored the first readings on cover. The app linked the plain inset entry point without fold or keyboard tracking.

### R59. A document edge can move without a change in total clearance

Open a sheet in a visible `WKWebView` and read all four `exactViewport()` edges inside the sheet. The document field selection originally refused the top, right and left edges. With those fields admitted, move 14 points of additional clearance from right to left and then 12 from bottom to top. In a 951 × 669 Duo simulator view the document reported 11, 115, 57, 17 points in top, right, bottom, left order, then 11, 101, 57, 31 and finally 23, 101, 45, 31. The centered sheet kept zero local edges. In a 375 × 667 SE simulator view, the bottom sheet cleared the top band and kept the other three document edges.

On Duo, UIKit reported 2⅔ points at the top of the web view. CSS supplied 2.6666667461395264 pixels. Reading the laid out box returned 2.65625. Using the box to observe changes and reading the CSS input directly preserved the CSS value (LLP 1263.000 D2).

In Chromium 159, mount Duo Lab’s Native Views web provider in a 951 × 320 viewport. Hold its 375 × 160 frame at (250, 80), entirely inside the safe region. Override the document’s top, right, bottom and left insets with 11, 84, 34 and 0 CSS pixels, then move the 84 pixels from right to left. The embedded page’s computed padding and readout followed all four document edges. Its bounds and time origin stayed fixed. A page’s `env()` reading can therefore be nonzero even when the frame has no local overlap. Measure the containing box separately for local clearance (LLP 1263.000 D2).

### R60. A local AppKit reader under an obstruction

In a 130-point reader with a 40-point bottom safe area, WebKit reported no obscured content and a fixed footer ended at 130. Passing the reader’s inset to WebKit moved the footer to 90 without changing the frame. Placing the frame ten points above a window edge with 50 points of clearance gave the same result. After a width change, reducing the overlap from 40 to 20 gave a 20-point difference between `100lvh` and `100svh`.

At an outer width of 800, side insets of 40 and 60 reduced the page width to 700. The same document’s media query changed its height from 312 to 145 points and back on withdrawal, in both direct and worker sessions. During a separate refused delivery, a side inset change made a queued height of 75 obsolete. Retrying it before the new 40-point measurement gave two heights for the same outer width. Cancel the stale delivery when the available width changes (LLP 1253.002 D6).

### R61. Fixed content and full bleed on iOS

With the WebView embed adapter mounted in a controller, adding 40 points of bottom clearance changed the scroll view’s adjusted inset. A fixed box still ended at 669 on the Duo simulator and 647 on the SE simulator. Supplying the local obstruction to WebKit gave heights of 635, 595 and 615 on Duo and 647, 607 and 627 on SE for additional insets of 0, 40 and 20. At the last step the large and small viewport heights still differed by 40.

Applying that obstruction to a `viewport-fit=cover` page also shrank its box and erased the CSS safe-area values. Following WebKit’s scroll adjustment restored the whole 951 by 669 viewport on Duo. CSS reported 84 on the right and 74 at the bottom with the extra 40. The scroll delegate matters when navigating at fixed size. Layout alone left the old page’s clearance until the next resize. In-place edits of the viewport declaration did not always change WebKit’s adjustment immediately, even in a plain web view. Follow the native change when it arrives (LLP 1263.000 D2).

### R62. The document can reflow at a fixed frame size

Adding 60 points of left clearance narrowed the Duo reader from 867 to 807 points and the SE reader from 375 to 315. A media query changed the document height from 910 to 1234 CSS pixels on Duo and from 810 to 1155 on SE. The synchronous snapshot kept the first height. At 1.5× zoom the Duo scroll view reported 1851 points for the 1234 pixel document. Copying its height would have changed the unit.

Across automatic, full-bleed, desktop-width, zoomed and short documents, the snapshot agreed with the rendered scroll height at 44 of 70 settled positions before following WebKit’s content size and all 70 afterward. The first desktop-width reading on SE could still arrive at 1743 before settling to 1691. Reading on the first visible frame gave 1691 directly in the repeat run. The `webview-embed` simulator probe checks both directions of reflow, document replacement and teardown (LLP 1263.000 D2).

### R63. Separate the visible scroll region from travel

In the expanded Duo detail, the title and description started at 331.7 and 367.7 points in both builds. The first dark rows of the two labels moved by one physical pixel in opposite directions. Moving the page cannot align both. A standalone UIKit split with a 320-point sidebar exposed the full 951 by 669 scroll view to accessibility. The mounted controller gave the detail 24 points of top clearance. The accessible frame in LLP 1245.000 S3 excludes that band as well as the sidebar, toolbar and home indicator.

A separate 360 by 400 list with a controller and keyboard had a visible rectangle of (24, 64, 320, 196). Content margins of −14 at the top, −9 on the right, −21 at the bottom and −5 on the left enlarged the drop target to (19, 50, 334, 231). Compensate at the covered edges while keeping the native scroll range. The simulator checks the same target with and without the document paying the full clearance through padding (LLP 1263.000 D5.1).

### R64. A heading can move under the Mac toolbar at an unchanged offset

At 50 points of top clearance and 14 points of matching padding, applying a −3-point margin preserved the logical scroll position. The clip inset shrank from 36 to 33. The header used the padding alone to find the remaining clearance and pinned at 47. In a grouped list with a −12-point margin, the first header began at document coordinate 90 when the safe edge was 102.

Keep the full clearance for visible placement while letting AppKit clamp the clip inset at zero. A nested reveal checks the row’s leading and trailing corners in the outer clip against the pane’s converted safe rectangle. The inner list gets no second copy of the band (LLP 1263.000 D5.1).

### R65. A short document can scroll on both axes

A 220 by 40 document in a 240 by 40 view has no layout overflow. Add 16 points on the left and 84 on the right. On the iOS 26.5 simulator the document reached a native horizontal offset of 64, or 80 from rest. The app saw no horizontal change. Its enclosing vertical page still reported the expected 800 points at the end.

Add 10 points at the top and bottom on AppKit. The clip had 80 points of horizontal travel and 20 of vertical travel. Inferring the axis from the document size sent the horizontal listener a maximum of 20. Switching the same port from row to column and back should report maxima of 80, 20 and 80. The native clip retains both ranges throughout.

The iOS 26.5 simulator now reports 80 points of horizontal travel in both release and development builds. The release fixture listens only for `scroll`, so it also checks that reporting works without the animation tracking used by `scrollend`. The AppKit fixture reports 80, 20 and 80 through the same mounted view.

The listener's axis is a property of its computed style and list ownership. The reachable range comes from the mounted scroll view. Publish the former even on a short document and sample the latter at delivery (LLP 1172.002 E7).

### R66. A compact strip can regain travel with both side insets at zero

In the Duo simulator, withdraw the side clearance from a strip with 40 points of travel. Widen the viewport until UIKit limits the reading position to one point. Narrow the viewport while keeping both side insets at zero. Waiting for a side inset to return left the reader at one point even when the original 21 points were reachable.

Use the adjusted native range on each resize. Keep the original distance or trailing attachment separate from the last reachable position. Check that position against UIKit before restoring again so a new scroll wins (LLP 1245.000 S3).

### R67. The pane can gain clearance without a new padding value

An 868 by 278 document starts in a 580 by 140 pane. Expand the pane to 830 by 240 under controls that occupy the last 84 points on the right and bottom. AppKit can limit both offsets to 38 before the clip receives those insets. The final limit on each axis is 122.

With the navigation refresh first, a reader at (91, 91) jumped to (122, 122). With native layout first, the reader stayed at (91, 91). The earlier refresh discarded the saved position because the document's safe area credit had stayed at zero. The temporary limit then looked like a choice to read the end.

Use the mounted view's safe area while the original position is still available. Keep an attached end through a clearance change. Growing the document by another 90 points on each axis without changing clearance must leave that reader at (122, 122). Check the native clip and the report delivered to the app (LLP 1252 D3).

### R68. A header search field already has a keyboard

On the expanded Duo simulator, typing `e` in the original Landmarks search showed a magnifying glass. The port showed an arrow, a period key and suggestions. The field already belonged to a search controller. Applying the resolved hints for a generic search input overwrote the editor's own keyboard and correction settings. An explicit request for the search keyboard and an omitted input mode resolve to the same hint. Preserve the presence of each override independently (LLP 1263.002 D1).

With the app source unchanged, the magnifying glass returned on the Duo and the compact phone. On the phone the search field and first result had the same frames as the reference. On the Duo, after a 240-point drag, Clear and a second query, the first result started 40⅓ points below the list top, as it did for the first query in both builds. The port reported 323 points of list height up to the keyboard. The reference reported 553 including the covered region. The visible rows agreed.

Back from Info returned to the gallery. Choosing Activities on one landmark and opening the next retained the selection. The 44-point control puts the list at 81 points instead of 71⅓ under the reference's 31-point control (LLP 1263.001 D1). These simulator interactions exercise the native controls. The isolated Contract test can find the shared Activities control but cannot address its native replacement.

### R69. A visible insertion point needs two scroll views

On the 390 by 844 phone simulator, open collection 1002, edit Description and rotate with the keyboard up. The keyboard finished moving while the page still had 20 points of bottom clearance. The new 208-point inset left 104 points between the navigation bar and keyboard. The field started at 244, below the keyboard at 182. Typing changed the text without bringing it into view.

Use the adjusted bounds after the owning scroll view receives its keyboard clearance. A caret alone exposed 45 points of the editor. Asking UIKit to show as much of the field as fits around the caret exposed all 104. Unchanged clearance must leave a subsequent manual scroll alone (LLP 1263.002 D2).

With seven lines, the text view scrolled but the visible lines did not change. The material had moved the native text container into its stationary content view. Remount only scene children. During rotation the backdrop moved 21 points sideways while the frame guide stayed at zero. Follow the editor's visible bounds after native layout (LLP 1053.000).

### R70. A Back identifier can outlive an edit

Open collection 1002 on a 390 by 844 phone. In Edit, drag from x = 2 and x = 123 at y = 409. Both gestures must leave the editor and its text in place. Tap Done, then repeat each drag in a fresh run. Both should return to the menu. A short drag that ends at x = 75 should cancel and leave a subsequent swipe usable.

The enabled control still had a press handler, but its whole body popped the router. Clearing the guard alone left the collection on screen. The identified item hid the system Back button. On the 375 by 667 simulator, setting the identifier on the preceding navigation item's back bar button exposed only `BackButton` to automation. Keep the identified item and let the existing gesture delegates handle the hidden system button (LLP 1172.007 E7). The edge drag, content drag, cancellation followed by retry, and a direct tap on `collection-back` each returned to the menu on the 390 point phone simulator.

### R71. A clear bar releases one edge

On a 390 by 844 phone simulator the gallery’s transparent bar gave the page the full height of the controller. The featured photo measured 398⅔ points and the badge button ended 16 points above the screen edge. Keeping the bottom safe area in the default fit gave the page 810 points. The photo measured 381⅔ points, the first card measured 162 points high and the button cleared the bottom by 50 points. The same app plan produced both sets of measurements. The map still filled all 844 points through its explicit container exclusion (LLP 1245.000 S3).

On the open Duo, keeping the safe sides restored the 547-point link at x = 320. A screenshot still showed blank bands. The scroll view clipped the photo’s background at the same edges as the link. To reproduce the gallery and detail, give each route `-exact-safe-area-ignore="container left right"` and its vertical scroll view border-box padding from the two local side insets. Keep the badge overlay inside the local right inset. The 951-point scroll view can now paint behind the sidebar and the controls while the link keeps its original frame (LLP 1263.001 D2). In landscape on the phone, check the 750-point link at x = 47 and inspect the image on both sides.

### R72. A gallery row keeps its place through a fold

On the Duo simulator, scroll the 658-point row to its end, fold the display, swipe to the end again, reopen, then fold and reopen once more. The visible width changes between 547 and 382 points. In the port the offset followed the end from 111 to 276 points and back on both cycles. The last card stayed 14 points from the trailing edge. The earlier app kept 111 points on the first fold, hiding 151 points of the last card. After the second swipe it returned to 27 points on reopening and zero on the next fold.

Repeat from 58 points inside the row without another swipe. The port held 58 points throughout. The earlier app returned to 27 on reopening. Check both cases. Always aligning to the last card would break the second one.

Start folded and scroll to 190 points. Opening the Duo leaves 111 points of travel. Fold again without scrolling, then repeat with a pull past the last card. In both cases the row should return to 190 points. On a third run, swipe back into the row and return to 111 before folding. The last card should now follow the end to 276. The position at the end of the gesture alone cannot distinguish these cases.

On some unfolds the window offered 867 points before the sidebar arrived. The measured row shortened to 644, then returned to 658. UIKit moved the offset from zero to 111 during the frame change to 547. Treating that move as a swipe discarded the saved 190 and the inset exchange restored zero. Sample the native offset inside the frame change whenever the whole row fit, including when it had spare room.

Fold during a drag, too. Drag left at 110 points per second and switch displays during travel or while holding at the end. For the reverse case, reach the end first, then drag right. Measure the final visible gap between cards before the switch. After the switch, subtract the first card’s leading coordinate from the row’s leading coordinate plus 28 points of padding. Repeat on reopening.

On the Duo simulator the port kept offsets of 63 and 69 points during forward drags and 43⅓ points during a reverse drag, through both switches. Holding at the end still gave 14 points of trailing space. The earlier app kept 67 points in one forward run but reset from 65 to zero in another and from 41⅓ to zero on reversal. A previous visit to the end must stop controlling the row as soon as the user moves away.

Record one display per run. In 11 runs of the port, every measured gap center was within two physical pixels of the position predicted by the settled frames. The sample covers 452 frames in the first half second of readable video on the folded or reopened display. It excludes the dark interval and cannot establish uninterrupted touch delivery on hardware.

### R73. Height alone can change the inspector document

Open Info at 390 by 430 and scroll the map list to 144 points. Widen to 1100 by 700, shorten to 1100 by 430, then return to 390 by 430. Repeat with the two wide sizes reversed. The 270-point column kept its width while the document changed from 517.47 to 534.80 points. Counting that difference as a row edit lost the reader. Keeping the distance through both axes restored the same sheet image at 69 and 144 points in both orders. A new scroll to 20 in the short column won on return (LLP 1263.001 D1).

On a Mac without a display, sample the main thread if the probe stalls after opening Info. A place lookup waited inside text input initialization while the app worker was idle. Moving the request to an asynchronous helper still left the service call on the main thread. Using the template’s local coordinate annotations when there was no screen let six sheet runs and three column runs settle within the existing limit. These captures check the rows and their clearance. They cannot establish map tile rendering or place card behavior on a display.

### R74. Tile height sets the last scroll position in Collections

On a 390 by 844 phone simulator, the collapsed bar was 54 points high and the accessible list was 709 points high. The first card still stopped at y = 147⅔ instead of 144⅓. Each of the two grid rows used a 20⅓-point label for its name. Selecting `font="-exact-body"` for the name gave it the body style’s 22-point line. Leave the count in the callout style. This restores a 219-point tile and moves the card by 3⅓ points without changing either inset. On a 375 by 667 phone, the tile height changed from 210 to 211½ points and the card’s final y from 21½ to 18.

Check launch, the end of the list, the return to the top and Back from a collection. At the next larger text size the tile heights are 223 and 215½ points. Compare both rows as well as the title and list. A fixed correction to the scroll offset would leave the second row in the wrong place.

### R75. A safe frame can hide a clipped photo

On the open 951 by 669 display, Favorites starts at x = 320 and its accessible width is 547 points. Both measurements hold even when the last visible photo stops at x = 867. Check the photo below the Add control in the remaining 84 points. Swipe to the end and check that the first card moves from x = 348 to 27 while the badge button stays at (790, 573). Open the badges and check the first earned badge too.

In a contained window let the Collections route ignore the container’s left and right edges. Apply both local safe insets to the vertical list as border-box padding. This leaves UIKit room to draw the horizontal strip through the side bands (LLP 1245.000 S3). Give the separate badge overlay its own right padding and position the button inside the padded area. With the list padding alone the button follows the window edge into the side controls.

### R76. An earned badge must fit its own glass

In a short Collections window, a bottom-aligned column can put the first badge above the page. On an 844 by 390 display the page starts at y = 78 and the first badge started at −148. Keep the toggle 16 points above the bottom of the local safe area. Let just the badges scroll between a 16 point top margin and a 20 point gap above the toggle. Give each badge its own glass so the scroll view clips the effect with its contents.

After rotation, check the first badge at y = 94. Scroll to the last at y = 212 while the toggle stays at y = 308. Rotate back and check that all five fit. On macOS check the native frame after window layout as well as the scene frame. A 76 by 76 scene box could end up 10 by 10 when AppKit fitted the effect (LLP 1253.000 D7).

### R77. Two scroll views share one transparent bar

In the gallery, open the badges and turn the phone sideways. The photo extends behind the transparent bar. Without top padding on the stationary overlay, the first badge starts at the bar’s lower edge and the glass scrolls underneath it. Reading the overlay’s local top inset preserves the 16 point margin above the list (LLP 1263.000 D1). The photo and its scroll view keep their frames.

On both 844 by 390 and 667 by 375 displays the bar ends at y = 78 and the first badge starts at y = 94. Swipe to the last badge and back. The gap above the toggle stays 20 points. On the open 951 by 669 display all five still fit, with the first at y = 117. Check both scroll limits. A stationary toggle alone cannot show whether the list clears the bar.

### R78. A screen distance is not a safe margin

On the map the button ends 16 points above the local safe bottom. Its distance from the window bottom measured 50 points in portrait and 36 in landscape on a phone with a home indicator. On a phone without one it measured 16 in both orientations. A 36 point minimum rejects the second phone and lets a misplaced button pass on the first.

Read the mounted map’s safe layout guide independently (LLP 1245.000 S3). With the window fixed, adding 31 points at the controller bottom moved the expected button bottom from y = 794 to 763 on a 390 by 844 phone. Substituting the window inset left it at 794. Check the right edge and restoration too.

### R79. Replay the compact cases on a phone

On a 390 by 844 point iOS 26.5 simulator, replay the parsed steps from the original file against the migrated app. Launch without a location for the compact case. Both `route-landmarks` and `featured` were present. Open `/collection/1002` and tap `edit-collection` by identifier. All ten layout checks passed, including both 20 point gaps in R16.

Open `/map`. All four route edges matched the app. The badge button ended 50 points above the bottom, satisfying the original 36 point minimum. The local check in R78 passed on the same phone. The map container’s UIKit safe layout guide ran from y = 101 to 810 while the window’s ran from 47 to 810. The button ended at x = 361 and y = 794, leaving 29 points at the right and 16 at the bottom.

With the badges open, rotate to each landscape orientation and back. In the 844 by 390 window, the window’s safe area began at y = 0. The map’s UIKit guide ran from (47, 78) to (797, 370). The button kept both margins. The strip ran from y = 94 to 288, leaving 20 points above the button. Part of the third badge showed at rest. Drag the strip to each end and intersect the end badge’s frame with the strip. In both orientations all 76 points of the first and last badges came into view at their respective ends. The button stayed fixed. Returning to portrait restored the original guide.

Use accessibility frames for the route groups, which have no separate view. A second build with the same plan and bytecode checked the groups’ sizes against the scene and the controls’ frames against the mounted views. In copies of the test files, requesting a missing featured item, a 60 point screen clearance, a 26 point safe margin or a 30 point gap before the first tile failed the corresponding check. These replays cover settled geometry on one phone size. The hostless runner still reports all three cases as requiring a host.

### R80. A preview and its committed card must agree

Replay the five original iOS transfer cases on a 390 by 844 point simulator. Use the mounted target’s center in the window for each step. Supply the local item through UIKit’s destination callbacks and read committed state from the same session. A direct drop without a preceding hover must exercise the release path alone. The observed build used the same app plan, bytecode and assets as the standard build.

At (195, 273), the gap opened before 1021. Its origin was (238, 203) and it measured 196 by 140 points. After release, card 1018 occupied that rectangle between 1001 and 1021. Moving to collection 1003 instead removed the gap without changing the order. Dropping 1012 directly moved it from fourth to second in the same rectangle.

On both the phone and the 951 by 669 point open Duo simulator, collection 1003 highlighted on entry, cleared on drop and offered a JPEG after receiving 1016. Loading the provider’s `public.jpeg` representation returned all 577,720 bytes of the bundled image unchanged on both devices. A duplicate and plain text were refused and left membership unchanged. Dropping 1016 on the collection page mounted its tile. The three scenarios with a fixed size ran only on the phone. Changing one expectation in each of the five cases failed the corresponding step.

Check gesture recognition separately on the standard build. Scroll Favorites to the end, drag 1012 onto collection 1003 twice and open it. The last card ended at x = 376 on the phone and 853 on the open Duo, 14 points inside the visible edge in both cases. The reference and port each showed one tile at (26, 275) on the phone and (346, 228) on the Duo. A tile count alone cannot establish a refusal.

### R81. Keep Home reachable while search owns the editor

Replay the seven original cases that name macOS in separate AppKit windows. At 390 by 844 points the compact launch mounted Landmarks and Featured. At 900 by 700 points enter `fuji` through the Home field editor. The centers of the three ordinary rows and the matching result all hit their controls. Press Map at its center. The map route appeared with the committed query and the field both still reading `fuji`.

Use the five transfer schedules from R80. Read the committed collection order both immediately after inserting 1018 and after the data settles. The same 1001, 1018, 1021 prefix appeared both times. Leaving Favorites closed its gap. Moving 1012 put it between 1001 and 1021. Collection 1003 cleared its highlight after receiving 1016, offered a JPEG file promise and refused a duplicate. Dropping on its page mounted the tile.

Set the initial content size before creating the session and window. The diagnostic build used the standard build’s plan, bytecode and assets. It supplied items to the destination callbacks and read committed state. All seven cases passed. Changing ten expectations across the seven cases produced ten failures at the intended lines.

On macOS 27.0.1, put the text `Mount Fuji` on a uniquely named system pasteboard. Read it back and pass that board to `performDragOperation` through the dragging information. Both collection 1003 and Favorites refused it. The observed state stayed unchanged after each refusal. After adding 1016 to the empty collection, ask the file promise delegate to write the photo. The 577,720 bytes of `Mount Fuji.jpg` matched the bundled JPEG. This checks the provider without requiring a receiving application.

Check gesture recognition separately in the standard build. Add Mount Fuji to Favorites, open Collections and scroll the strip to the end. Its last card ended 14 points inside the trailing edge. Check that the system and the app agree on the window under the pointer along the drag path. Drag the card to 2023 Trip, open the collection, go back and repeat. Posting mouse events for the drag and click showed one Mount Fuji tile each time. Clicking that tile opened Mount Fuji. Only the destination replay established that the duplicate was refused. For map imagery see R49.

### R82. A shorter inspector can hide a chosen row

On the iOS 27.2 Duo simulator, open `card-1016`, tap Info and leave Map selected. Fold the 951 by 669 point window to 466 by 678. Scroll to the end of the sheet, reopen the device and fold it again without touching the list. Measure the signed distance from the bottom of the Location row to the bottom of `info-map`. A negative value places the row’s lower edge outside the visible list. A hit test alone can report success there.

| Distance in points | First sheet | After scrolling | Open inspector | Second sheet |
|---|---:|---:|---:|---:|
| Reference at `7fdeb616b` | −50.7 | 60.7 | 46.7 | −50.7 |
| Port at `dd90767a4b` and `8d93c1b072` | −50.0 | 58.3 | 80.3 | 58.3 |

The reference returned to the start. The port kept the reader at the end in both presentations. To distinguish restoration from following the end, repeat with a 69 point scroll. The inspector could show 33 points of travel. Folding restored all 69. Repeat once more and scroll back 26 points in the inspector. Both the sheet and inspector then showed 7 points of travel. A new choice supersedes the saved distance (LLP 1263.001 D1).

On a 3× Duo simulator running iOS 27.2, start 69 points down the sheet and open a column with 49⅔ points of travel. Fold without scrolling and the sheet returns to 69. Repeat and scroll back one physical pixel in the column. The map starts six points below the list’s top in both the column and the returning sheet. Relative to the resting position of 55⅓ points, that retains 49⅓ points of scroll. Treating half a point as rounding restored 69 and put the map 13⅔ points above the top.

Repeat the one-pixel drag, then scroll back to the column’s end before folding. The map now starts 5⅔ points below the list’s top. At `3a786032cb`, folding restored the earlier 69 points. At `8d93c1b072`, folding kept the chosen 49⅔ points. Leaving the column untouched still restored 69. Both runs end at the same position in the column. To distinguish them, observe the movement while the reader scrolls (LLP 1245.000 S3).

The picker in the port measured 44 points high in both presentations, compared with 34.3 in the reference. Tap 21 points above and below the center of each segment before folding, in the sheet and after reopening. Each tap switched the visible list. These checks cover settled positions and touch targets on the simulator. They do not measure the transition on hardware.

### R83. Does the list move with the sheet?

Open `card-1016`, tap Info and keep Map selected. On the iPhone 17 Pro simulator (402 by 874 points, iOS 27.2), leave the list at the start. On the SE simulator (375 by 667, iOS 26.5), first drag the list up 36 points at 70 points per second and hold for half a second. Both builds scrolled 24.5 points.

Start 29 points above the picker center. Drag down 132 points at 210 points per second, hold for 0.9 seconds, then release. After the sheet returns, repeat with 500 points on the larger phone and 410 on the SE to dismiss it. Compare the reference at `7fdeb616b` with the port at `d50600ddf8` using the radio group from R12.

In the screen recording, find the top edge of the sheet across its flat center. Measure down to the top of the white card surrounding the map and to the top of the selected segment by its contrast with the adjacent segment. Count the recorded frames from the first downward movement through cancellation and the second drag while the sheet edge stays above y = 241 points. Distances in the last two columns are display pixels.

| Simulator and build | Frames | Sheet top at rest and at the first hold (pt) | Card | Selection |
|---|---:|---:|---:|---:|
| 17 Pro reference, 3× | 184 | 62 → 184⅓ | 334–335 | 58–60 |
| 17 Pro port, 3× | 151 | 62 → 184 | 333–334 | 58–59 |
| SE reference, 2× | 136 | 30 → 152 | 174–175 | 38–40 |
| SE port, 2× | 160 | 30 → 152 | 173–174 | 38–40 |

Within each run the card moved at most one pixel relative to the sheet. After cancellation, the picker, list, map and Location frames returned to their starting rectangles, including the scrolled position. After dismissal, XCTest reported Info as hittable again. Recording samples establish relative motion only. They cannot count layout passes or establish a frame rate.

### R84. The same text edge can hide different card margins

Open the same Info sheet on both phones with both runtimes, leaving the list at the start. Compare the leading edge of Location with a separate UIKit sheet presenting an inset-grouped table in a navigation controller. Use a default header and a value cell with its default content configuration. Read the table's horizontal layout margin and the cell's content margin separately. All distances below are points in left-to-right layout at the default text size.

| iOS | Width | Table margin | Cell inset | UIKit heading and label | Reference label | Port label |
|---|---:|---:|---:|---:|---:|---:|
| 26.5 | 375 | 16 | 16 | 32 | 32 | 36 |
| 26.5 | 402 | 20 | 16 | 36 | 32 | 36 |
| 27.2 | 375 | 16 | 20 | 36 | 36 | 36 |
| 27.2 | 402 | 16 | 20 | 36 | 36 | 36 |

The controller minimum was 16 in all four cases. On the wider phone, switching runtimes moved the card and its inner inset in opposite directions. The label stayed put. The map has its own 20-point padding and began at 36 in both builds throughout.

The fixed 20-point row inset in LLP 1263.004 D5 misses the SE label by four points on iOS 26.5. Using 16 throughout iOS 26.5 would still leave the wider table's outer margin unresolved. A fresh inset-grouped `UITableView` reported the measured inner distance in `separatorInset.left` before attachment at widths 0, 375 and 402. Its unattached layout margins did not predict the card edge. Check the two distances independently when replacing the fixed inset. Preserve authored padding and measure the mounted table separately from the controller minimum.

### R85. Measure the cell separately from the controller

Repeat R84 with the inset-grouped table inside a child controller and then as a subview of an ordinary view. Both arrangements gave the same label origins as the table controller. The separator inset of a fresh table predicted the inner margin in each case.

Read that metric on the host (LLP 1263.004 D5). In the R83 release case the SE assertion at 32 points failed at 36 with the fixed inset. With the host reading, Location began at 32 on both iOS 26.5 phones and 36 on the 402-point phone on iOS 27.2. The map kept its authored padding and began at 36 throughout. A cancelled dismissal preserved the label frame. All three label origins match the reference.

On the 402-point phone on iOS 26.5 the separate UIKit table still places the label four points farther in. The table uses 20 for its outer margin. The contract follows the controller minimum of 16 (LLP 1263.004 D6). Changing the inner inset to compensate would misalign the cell with its own card.

### R86. Which native list matches a full-width grouped section?

In the pushed list check, push Detail and place a UIKit collection view with an inset-grouped list layout in the same controller at the same frame. Give a list cell its default text configuration. Compare the card width with the cell width, the text inset with the cell’s content margin and both the first label and its heading with the cell’s text edge. Check the opening scroll offset and navigation bar separately.

In both the grouped list and plain scroll view, the content must fit in the window but overflow the space below the bar. Otherwise a misplaced initial scroll position can go undetected. Size the plain content from the viewport height. The list requires a finite set of row heights, so choose one by window height. Check both inequalities after layout.

These measurements in points agreed within half a point in both release and development builds.

| Simulator | iOS | Card width | Inner inset | Heading and row start |
|---|---|---:|---:|---:|
| SE | 26.5 | 343 | 16 | 32 |
| 17 Pro | 26.5 | 370 | 16 | 32 |
| 17 Pro | 27.2 | 370 | 20 | 36 |
| Duo folded | 27.1 | 362 | 20 | 40 |
| Duo open | 27.1 | 847 | 20 | 40 |

On the 402-point phone on iOS 26.5 the collection list and the reference agree. The table in R84 has a different outer margin. Forcing `cardInset=20` in the pushed case narrowed the card to 362 points and moved both labels to 36. The check rejected all three changes and accepted the unchanged 16-point inner inset.

Keep the controller minimum for the full-width case (LLP 1263.004 D6). R87 covers partially inset lists. On the same phone on iOS 27.2, moving each edge of a native collection list inward by eight points kept its label at 36. Moving each edge inward by 16 points placed the label at 44. The two Duo measurements cover settled postures.

### R87. How much of a controller margin has the list already cleared?

Repeat R86 with six points outside the list on the left and 16 on the right. Compare a native collection list in the same frame. Read the label edge in page coordinates and the card width in points.

| Simulator | iOS | Card width | Heading and row start |
|---|---|---:|---:|
| 17 Pro | 26.5 | 348 | 38 |
| 17 Pro | 27.2 | 362 | 36 |
| Duo folded | 27.1 | 346 | 40 |
| Duo open | 27.1 | 831 | 40 |

On iOS 26.5 both card margins stay at 16. On the 27.2 phone the left margin falls to 10 and the right to eight. Reversing the two gaps on a native list reversed the margins. On Duo the leading margin falls from 20 to 14 and the trailing minimum stays zero. A fresh view reported eight points on the 27.2 phone and zero on Duo. These values also held when a native list had 20 points of space on both sides outside its frame.

Always applying both controller minimums put the heading and row six points too far right on all three iOS 27 allocations. It narrowed the card by 14 points on the phone and six on Duo. Credit the distance to the list edge once per side (LLP 1263.004 D6). Keep safe-area clearance independent. In a separate edge-to-edge Duo controller the trailing safe area was 84 points. A list ending 16 points before that edge had 68 points of clearance left to pay.

In release and development builds, the full-width and partially inset lists matched the native widths and label edges in all four configurations. Open and refold the Duo simulator while the pushed page stays mounted. At three pixels per point the same process drew a white card 1038, 2493 and 1038 pixels wide. In each settled frame the card began at pixel 60. This measures the endpoints of each transition.

### R88. Does the card fill the page as the display lights up?

Keep the pushed list from R87 mounted on the Duo simulator running iOS 27.1. Record each display separately with `simctl io recordVideo` while cycling the hinge between 0 and 180 degrees. Compare with a native inset grouped collection list. At pixel rows 660 and 900, locate the card edges midway between the background and card brightness. Skip frames with less than four levels of contrast in green. Allow five pixels per edge for sampling and compression.

On two unfolds the card stayed about 426 points wide for 343 and 377 milliseconds from the first measurable frame. The page ended at the old display width of 466 points. The native list already spanned the expanded safe area. UIKit had resized the navigation controller, but the pending acknowledgement waited for a bar layer whose presentation position differed without an animation or a controller transition.

Let the next layout proceed in that case (LLP 1245.000 S3). Keep UIKit in charge of the navigation frame. Record three returns to each display per build. All 314 measurable release frames and 327 development frames matched the native card edges, including the first measurable frame on every return. The folded and open widths were 346 and 831 points. The heading and row stayed in place. This comparison covers visible geometry on the simulator. It cannot measure layout work while the display is dark.

### R89. Which page sizes reach the engine during a display switch?

Repeat R88 with the same pushed page and three round trips in each release build. Trace navigation frames, controller samples and nonempty scene takes from the first window transition through the last settled layout. This includes work that video cannot show. A positive controller result requests a new scene.

| Six display changes on Duo, iOS 27.1 simulator | Clip the previous placement | Follow the window and sample it first |
|---|---:|---:|
| Changes reporting a 466 by 669 page | 6 | 0 |
| Controller samples | 23 | 12 |
| Positive controller results | 10 | 6 |
| Nonempty scene takes | 16 | 12 |

UIKit had already resized the navigation view. Clipping the previous placement combined the folded width with the open height. On every unfold the first page sample also lost the 84-point trailing inset. Resizing the navigation view alone still allowed a page report to run before the pending window sample.

Use the last reported viewport to recognize the full root until the window report catches up (LLP 1245.000 S3). Let a pending window resize run before the asynchronous page report. Each switch then delivered one changed sample at the destination size with 84 points of trailing clearance and one unchanged sample. The counts measure reports and revisions. They do not measure CPU time or physical display latency.

### R90. Does removing the intermediate page save CPU time?

Compare the R88 and R89 uninstrumented release builds on the iOS 27.1 Duo simulator. Both ran identical plan bytes. Measure user plus system CPU time for the app process with `proc_pid_rusage`. Convert Mach ticks with the host timebase. A 180 ms CPU clock interval on this host measured 4.32 million ticks. Start before the hinge command and stop 1.6 seconds after it returns. The next 280 ms used at most 0.30 ms of CPU time.

Run the two builds in ABBA then BAAB order, with A for R88 and B for R89. Discard the first round trip after each launch. Retain three round trips per launch, 12 per build. The median CPU time for unfolding and refolding together was 94.6 ms for A and 84.6 ms for B. Median physical footprint after a display change was 18.5 and 18.6 MiB respectively.

Pair adjacent launches. The differences between launch medians, B minus A, were −14.1, +10.9, +0.4 and −16.6 ms. A separate build ran during the first block. In the second block each build won one pair. The work counts in R89 are reproducible. The timings do not establish a speedup or a result on hardware.

### R91. Does a fixed outlet inherit the width of the next display?

Set the pushed list’s root to 466 by 678 points with `viewport-fit="cover"`. It exactly fills the folded display. Unfold to 951 by 669. The fixed page should be 466 points wide and clipped to 669 high. Its trailing edge now lies inside the safe area. This is the size R89 rejects for a root that actually grows with the window.

The card looked correct when the screen lit up. In two traces UIKit had already resized the controller and the window update returned no scene changes. The page first reported the entire 951-point width with 84 points of trailing clearance. The resulting scene restored the fixed outlet, triggering a second changed report at 466 points with zero clearance.

If the window size changes without a pending scene, check whether the root placement still equals the previous window and apply it before measuring the controller (LLP 1245.000 S3). On three subsequent round trips the first reported width was 466 in both directions. The trailing inset was zero open and 84 folded. Each unfold took one scene revision. The session keeps no additional copy of the placement.

### R92. Can a scroll view recover a safe edge its parent cleared?

At 200% page zoom put a column 12 page points inside each edge of the window. Let the primary scroll view extend 12 points beyond the column on all four sides. Compare a separate AppKit window at actual size with the same logical dimensions and scaled root clearance. In top, left, bottom, right order, the direct child receives 21, 16, 15, 12 points. The nested scroll view receives 9, 4, 3, 0, even though both cover the same rectangle. Skipping the column gave the direct child’s values.

On macOS 27.0.1 compare all four clip insets at 50%, 100%, 125% and 200%. Inset the parent by 12, 48 and zero points. Check a centered scroll and one displaced five points horizontally and three vertically. All 24 placements matched AppKit when each parent passed its remaining clearance to the next view (LLP 1252 D3). At 50% move just the parent. With four points of document padding and remaining top insets of 2, 0 and 10, the clip receives 0, 0 and 6 points.

Measure the isolated calculation with an optimized build, alternating implementations on the same hierarchy. With four levels inset one point each and no local additions, median time per call moved from 272 to 279 ns. At 32 levels it moved from 1.74 to 2.11 µs. Adding two points of clearance at every third level changed the 32-level result from 4.81 to 2.35 µs. These measurements cover one Mac and exclude drawing and layout. The extra work on deep hierarchies without additions remains a cost of checking each boundary.

### R93. Do native children inherit the page’s clearance?

At 200% zoom give the session 42, 32, 30 and 24 window points of clearance in top, left, bottom, right order. Place a primary list and an ordinary AppKit scroll view four page points inside both sides and six inside the top and bottom. Correcting only the list gave it 15, 12, 9 and 8 points while the native clip received 36, 28, 24 and 20. Converting the session view’s safe area at the page boundary gave both the first result. The intermediate parent and clip also matched AppKit in all 24 placements in R92. At a fixed size and 125% zoom, changing the window insets to 25, 10, 5 and 15 gave a native child and the engine 20, 8, 4 and 12. A repeat layout delivered no further sample.

Measure the scroll view’s safe area getter in an optimized build on one Mac. Alternate the parent walk and AppKit inheritance, discard the first pair and take the median of six batches per implementation. At four levels with no local additions, 40,000 steady reads per batch took 300 and 35 ns per read. At 32 levels they took 1,879 and 34 ns. Alternating the root’s additional top inset between 44 and 16 points for 600 reads per batch at 32 levels took 24.88 and 23.18 µs per change and read. The sums of all four edges agreed. These times exclude drawing and a layout pass.

### R94. Which scroll policies can move a row at fixed padding?

Give a vertical scroll view at least 140 points of top padding and 90 at the bottom, each reading the corresponding window safe edge. Scroll until the large title collapses. Add 28 and 17 points to the root controller’s top and bottom insets, reduce them to 12 and 5, then remove both. Measure the same row in window coordinates after each change. The document keeps its padding and scene revision throughout.

With `always` and `scrollable-axes`, saving the reader only for `automatic` let the row move from −132 to −104 points on the SE simulator running iOS 26.5. It finished at −120. On the folded Duo simulator running iOS 27.2 the row moved from −80 to −76 and back. UIKit changed the scroll view’s native top inset by 28 points on the first phone and four on the second.

Remember the position for all three native adjustment policies (LLP 1245.000 S3). In release builds the row stayed at −132 on the SE and −80 on both Duo displays. Repeat with the default policy under ordinary and transparent bars. All twelve runs kept the same row position and revision. Check an elastic pull during the first change so even a window without a home indicator has bottom clearance. Under `never`, moving from 220 to 224 while a report is pending must leave the reader at 224.

### R95. Who owns a scroll between a window change and its report?

Start a padded scroll view at (120, 220). Schedule a window inset change, move to (124, 224) and deliver the new insets. In the host probe, model tracking, dragging and deceleration separately at the first reading and let each finish before the report. Checking for motion only at the report took the reader back to (120, 220). Skipping the initial snapshot during motion left all three at (124, 224). An idle reader still returned to (120, 220) under each native adjustment policy in R94.

Repeat from idle with a scroll request before the report. Keeping the entire snapshot lost the request. Replacing it entirely kept UIKit’s displacement on the other axis. On the Duo and SE simulators, accepting only the requested axes gave (248, 220) for `scrollLeft` of 300 and (120, 342) for `scrollTop` of 400. Requesting both coordinates already reached by UIKit kept (124, 224). Requesting zero on one axis kept the first column at −80 or the first row at −82 after the insets changed (LLP 1245.000 S3).

### R96. Does the reader still want the old row when search opens?

At the end of a list, focus the header search field or a floating find field. In the viewport probe, lower the bottom inset to 66 points before the keyboard arrives. This clamps offsets of 1,350 and 1,364 to 1,330. Requesting `scrollTop` of 1,330 leaves the offset unchanged. Comparing offsets alone restored the old row in both cases.

On the Duo and SE simulators, discard the saved search row when the list accepts a new vertical request (LLP 1263.002 D2). With 347 points of keyboard clearance for header search and 320 for the floating field, the list followed the bottom to 1,677 and 1,650 respectively. Changing only `scrollLeft` to 20 kept that horizontal position and restored the original row in each case.

### R97. Can two searches start at the same row and scroll different distances?

On the open Duo simulator running iOS 27.2, start at `/` and enter `e`. Drag from (600, 315) to (600, 75) slowly and hold for a quarter second before release. Measure result 1004 in window coordinates. In both apps it started at 356⅓ points. The list top moved from 82 to 24 as the title collapsed. The reference row moved 230 points to 126⅓. In the port it moved 288 points to 68⅓. Both returned the first row to 122⅓ after Clear and a new query.

Put `-exact-safe-area-ignore="container top"` on the results column. Two alternating comparisons measured 288 points of travel without the declaration and 230 with it. Putting it on the list itself started the first row at 40⅓ in the window, under the bar. For empty results, wrap the message in a stationary column with `padding-top="var(--exact-safe-area-inset-top, 0px)"`. Using that inset as the message’s own margin moved its measurement edge and the engine refused the edit.

With the wrapper, appending `zxzz` to `a` in one operation and one letter at a time both produced the full query. In both runs the message started at 82 and result 1011 after the drag was 414⅓ points below the list top, matching R39. The held drag missed the original 340-point travel bound in the reference as well. Keep that gesture check separate. The port’s list ended at the keyboard and its cell started at x = 320. The reference list continued behind the keyboard and its cell started at x = 340. These are settled simulator observations (LLP 1263.002 D2).

### R98. Why does an inset-grouped result touch the sidebar?

In R97 the page was 951 points wide. Its safe area excluded 320 points on the left and 84 on the right. The controller’s minimum layout margins were 20 leading and zero trailing. Place a UIKit inset-grouped collection in the same controller and vary its frame. Measure the cell separately from its label.

| List x | List width | Cell x | Cell width | Label inset within cell |
|---:|---:|---:|---:|---:|
| 320 | 547 | 320 | 547 | 20 |
| 0 | 951 | 340 | 527 | 20 |
| 0 | 867 | 340 | 527 | 20 |
| 326 | 525 | 326 | 525 | 20 |

The narrower list already clears the controller margin (R87). Let the results column extend under the sides as well as the top with `-exact-safe-area-ignore="container top left right"`. The grouped list takes its side padding from the local safe area automatically (LLP 1245.000 S3). Give the stationary empty column its own local left, right and top padding. This leaves the card and section label on automatic margins (LLP 1263.004 D6).

On the iOS 27.2 Duo simulator, leave both list sides unspecified. With the field focused, type `e`, fold, type `u`, reopen and type `r`. The first result moves from x = 340 to 20 and back to 340. Its width changes from 527 to 362 and back to 527. Its top stays 40⅓ points below the visible list edge. The query ends at `eur` without refocusing.

In the R97 sequence, the port and reference both placed the first result at x = 340 with width 527 before and after Clear. Result 1004 travelled 230 points. With no matches the message started at (320, 82) and spanned 547 points. On an SE simulator running iOS 26.5 both first results started at (16, 60½) and spanned 343 points. The empty message containers differed in height by 1½ points there and 1⅔ on the open Duo.

### R99. Does the list stop at the keyboard?

Measure the scroll view separately from its accessibility frame (LLP 1263.002 D2). With the R97 declarations the native list’s bottom moved from 405 to 635 as the keyboard went away. Set `-exact-safe-area-ignore="keyboard"` on the results root identified by the search field’s `aria-controls`. It owns the controller allocation. Leave keyboard clearance on the scroll view.

In the open Duo simulator the list now occupied (0, 0, 951, 635) throughout the drag and second search. Content and indicator bottom insets went from 230 to zero and back to 230. The accessible rectangle ended at 405 with the keyboard up and 635 with it down. The reference exposed 635 in both states. Requiring identical accessibility rectangles would reject the matching bottom edge and hide whether the content and indicator cleared the keys.

Repeat R36 on iOS 27.2 with a four-second pause after each hinge change. On reopening, removing the primary from its parent could reenter placement of the same columns. The split still named the primary, but the primary had no split parent. The field retained `eu` and could not accept the next letter.

Record sidebar ownership before the first removal callback (LLP 1263.001 D1). The port and reference both accepted `eur` without another tap. The first result started 40⅓ points below the list top at all three stops. Its left edge moved from 340 to 20 and back to 340. Repeat with a drag that dismisses the keyboard and require it to stay down (LLP 1263.002 D1).

### R100. Can the split change without moving the inspector?

In `zoomed_inspector` on macOS 27.0.1, add 19 points on the left of the split at 125% zoom. Only the detail touches that edge. Read the split through the inspector’s `exactNativeChain`. Expect 19 on the split and 3 on the list. A stale parent reading fails even if the first row stays put.

Add 7 points above the split’s children, 20 above the inspector’s content and 15 to the window’s 52. The session and window report 67 window points. The split reports 60.6 page points and the inspector 80.6. At 50% they report 141 and 161 page points. Check the local variable, automatic clip insets and displayed row, then remove the additions separately (LLP 1252).

The right edge also depends on the frame. A pane ending at 1151.6 in a 1152-point page cleared 0.4 points before the list began. With 5 points on the split and 8 on the pane, AppKit supplied 12.6 on the right. Adding both insets in full overcounts that edge.

### R101. Which row stays visible when the results title returns?

On the iOS 27.2 Duo simulator, start at `/`, search for `e` and drag up as in R97. Leave the keyboard dismissed. Fold and reopen twice, waiting four seconds after each hinge change. Read the top of result 1004 in window coordinates and subtract the top of the list’s accessible rectangle. Check the preceding row visually as well.

The list began at 24 points after the drag. Reopening placed the large title above it and moved the visible edge to 82. Holding result 1004 at 126⅓ window points reduced its distance from the visible edge from 102⅓ to 44⅓. The preceding row disappeared behind the title. In two reference runs the top of result 1004 on the first reopening differed by 52 points. Use the visible edge as the guide.

The results controller keeps the same route through the move. UIKit can briefly supply 58 points of top inset and adjust the offset from 148 to 90. When UIKit withdraws the inset the controller can still report the full 82. During a fold a report with zero clearance can precede the final 24. Use the final adjusted inset of each update for the result list (LLP 1245.000 S3). No separate position or delayed correction is needed.

On two Duo simulators result 1004 stayed 102⅓ points below the visible edge at all five stops. The preceding row remained visible. The keyboard stayed down. Tap the field and add `u`. The first result started 40⅓ points below the visible edge in both runs.

### R102. Which inset scales in a sheet presented by another sheet?

On macOS 27.0.1, open two sheets in succession. Leave both open while changing page zoom from the second sheet. At 125% the document’s 32 window points occupy 25.6 page points. Read the latter through `env(safe-area-inset-top)`. The hierarchy still reports 32 for the session, 23 for the presenter and 31 for the child. Reading the session view’s scaled inset in the hierarchy gave 26 after rounding and failed the check.

Change the child’s top inset to 43, the presenter’s to 42 and add 53 to the document. At 50% the document now reports 170 page points. The child’s local variable still gives 43. Restore the child while zoomed out, then restore the other insets and return to 100%. Check all three readings and both ancestor frames at each stop on both delivery paths (LLP 1263.000 D6).

### R103. Does a slow search keystroke mean the editor lost focus?

On the iOS 27.2 Duo simulator, begin a search with no selected detail. Enter `e`, then type one letter after each fold and reopening until the query reads `europ`. Type the final `e` without changing displays. Record when XCTest sends each event, the field value and the position of the first result.

One run took 520 seconds and passed. Starting on the first reopening, XCTest waited 60 seconds for an animation notification before each event and another 60 afterward. In all 103 samples during the first wait the main thread was idle. Screenshots showed `eu` before delivery and `eur` during the second wait. In another stalled run, only the blinking caret was animating on the layers we could observe after the fold. Passing runs also had a blinking caret. These observations leave the missing notification unexplained.

Check selection separately. Double-tap `europe` to select it, fold and type `e`. Restore the word, select it, reopen and repeat. Both edits replaced the word. A retained string alone would miss a lost selection (LLP 1263.002 D1).

### R104. What survives repeated changes of sidebar ownership?

Keep the query at `e` for six round trips. At each stop check the keyboard, field, list and first result. Every third of a second, walk the layer tree of each window in the scene. Keep weak references so the measurement itself releases the layers between samples. Count a detached button only when its layer survives outside those trees. Compare the same posture after each transition.

In Landmarks the list ended at 374 points folded and 405 open. The first result stayed 40⅓ points below the visible top. The open scene settled at 458 attached layers. The number of detached search Close buttons rose from two after the first reopening to seven after the sixth. The number of detached Clear buttons stayed at two. Suppressing animation around the two primary column assignments did not stop the growth. This measures retention during the run. It does not establish a permanent leak or explain the wait in R103.

A separate two-column UIKit split with a search controller lost keyboard focus on collapse. Restoring focus after collapse and expansion kept the field editable. In that trial the total number of observed live layers on reopening stayed between 224 and 225.

A Landmarks trial kept the split mounted with no selected detail and asked UIKit to show the primary on collapse. Asking the active field to resume after each change left only one detached Close button. All six folds lost the keyboard, yet the list still stopped at 374. On reopening the field measured 220 points wide instead of 587. Check the keyboard, the native editor frame and the list clearance together (LLP 1263.001 D1).

With UI automation disconnected, activate search and insert `e` through the field. Across six round trips the detached Close count again reached seven. The focused field measured 362 points folded and 587 open. Resigning before both transfers held the count at one but left the reopened field at 216 points and the results heading out of view. Resigning only on the way out of the split still left seven buttons. Resigning only on the way in lost focus during the run. These observations do not establish a cause for the animation wait.

### R105. Who settles a marked range when the toolbar changes?

On the Duo simulator with iOS 27.2, start once open and once folded. In the active search field insert `e`, then call `setMarkedText` with `u` and the caret after it. Check the first responder, field identity, text, marked substring and caret offset before and after changing posture. Repeat in a two-column UIKit split with the search controller on the primary navigation item. Let that split collapse to the primary and resume editing after collapse or expansion if necessary.

In both directions, both applications started with `eu` and a marked `u`. Each settled with a different focused field, `eu`, no marked range and the caret at offset two. Landmarks showed the three Europe results. The replacement field measured 362 points folded and 587 open in both applications. The native input owns this transition. Recreating the old mark would start a composition in a different input. This probe exercises a programmatic mark. Check candidate selection with a live input method separately.

### R106. Can the same split own search through a fold?

On Duo with iOS 27.2, use the primary for collapse while search has no selected detail. Keep the split attached even during the interval when UIKit has expanded and the projection still has no columns. Repeat R104. All twelve stops had one keyboard and a reachable first result. The field measured 362 points folded and 587 open. The visible list ended at 374 and 405 respectively. The count of detached Close buttons stayed at one across six round trips. With the sidebar detached on each fold it reached seven.

Check the selection separately. By the expansion delegate callback the old field had left its window. UIKit focused its replacement with the caret at the end and typing `e` changed a selected `europe` to `europee`. Capturing before the size transition and restoring the selection into a replacement at the end caret gave `e` after both moves. In separate trials, opening Alps while folded and returning kept the query and results. Closing search while folded and reopening left the keyboard and results dismissed.

### R107. What clips a card before the context menu opens?

Hold Mount Fuji in the Asia row on the iPhone 17 Pro simulator with iOS 27.2. The card widened while its top and bottom stayed at the original row edges. The rounded corners returned as the menu appeared. Returning a preview with the default target reproduced the same cut.

Target the enclosing controller and convert the live center and axes as for a drag. Both edges and the shadow clear the row during the initial lift. In the link menu probe, scroll and scale the strip between configuration and highlight. Require the original control, a clear background and the transformed target outside the clipping strip. Disable the link and require no custom highlight.

On a 440 by 956 point display at 3×, compare frames at the same horizontal expansion. At rest, the first photo starts at x = 84 and spans pixel rows 1470 through 2022. With the left edge at x = 63, a clipped lift still occupies those 553 rows. On the iPhone 17 Pro Max simulator with iOS 26.5 and 27.2 the photo reached rows 1455 through 2037 before the menu appeared. Both ends gained 15 pixels. Measure before the menu crosses the photo. The menu can hide a corner briefly even when the strip no longer clips the lift.

### R108. Can the gallery fill the bottom band without moving a card?

On the iOS 27.2 simulator the gallery cut off the second row at y = 840 on a 402 by 874 phone and at y = 635 on a 951 by 669 open Duo. Extend the page through the bottom band. Leave the scroll view on automatic adjustment and give the stationary badge overlay its own local bottom padding. In a nested controller the window can report zero while the overlay needs 34 points.

The taller pane also enlarged the photo by 17 points. For this full-height gallery, subtract half the window bottom inset from the photo height and a fifth from the strip height before applying the 140-point minimum. Compare the initial screen, scroll to the last row and toggle badges. The first card stayed at y = 449 on the phone and 377⅔ on Duo. The last row still ended at 840 and 635. The photos filled the bottom band in both Duo postures. On a 375 by 667 simulator with iOS 26.5 the last row ended at 667 in both builds. A tap at the badge button’s center opened and closed the badges even though the automation query reported the button as unhittable.

### R109. Can a scrolled caption obscure a stationary button?

On the SE simulator from R108, scroll to the last row. The badge toggle kept its 48 by 46 frame at (298, 605). The caption behind it filled a 196 by 66 rectangle at (238, 601). XCTest reported the button as unhittable. Dragging just that strip sideways by 200½ points restored the hit. Tapping the button's center worked in both positions.

Order the existing automation entries using the window hit (LLP 1172.015). With the same app plan and bytecode, XCTest found one hittable toggle at launch, at the last row, after opening badges and after closing them. Check the button by identifier at each stop. This measures automation. The container test checks the accessibility list separately.

### R110. Can AppKit observe the map in a release build?

Search for Fuji in Landmarks and select Map. In a stripped release with conditional Swift runtime records, AppKit started tracking the scroll separator as the map entered the window. Objective-C could not find the class for the map subclass's metaclass and aborted. The development build opened the map.

With LLP 1258.002 D3, the signed release opened both the main map and the map in Mount Fuji's Info pane. At 900 by 700, scroll the gallery by 435 points, resize to 390 by 550 and return. The gallery captures before and after matched byte for byte. Repeat the resize with Activities selected in Info. Those captures matched too. These checks cover settled content. They do not measure the animation between sizes.

### R111. Does a scroll change the card’s lift or its return?

On a 440 by 956 point iOS 27.2 simulator, hold Mount Fuji for 1.1 seconds at the initial position, then repeat after two upward drags. At rest the three top edges were at pixel rows 1470, 1012 and 497. Each photo was 553 pixels tall. During each lift, with the left edge at pixel 63, the photo reached 583 pixels. Both ends cleared the strip by 15 pixels. The menu opened above the photo at the first position and below it at the other two.

Dismiss by tapping outside the menu. Each time, both the card and the stationary badge button returned to their original frames. Open the card from the third position and go back. The card returned to y = 165⅔ points and the badge button to y = 860. These measurements cover geometry. The automation waited for an animation notification while the menu was open, so its elapsed time does not measure interaction latency.

### R112. What happens to a partially visible card when the menu closes on a fold?

On the iOS 27.2 Duo simulator, scroll the Asia row left by 105 points. Mount Fuji starts 28 points inside the page, so 77 of its 196 points now lie outside it. Hold the visible part for 1.1 seconds. In both postures UIKit lifted the complete photo. With the sidebar visible it extended over the sidebar. Folded, it moved in from the screen edge.

Change posture while the menu is open. UIKit dismissed it. The card started at x = 243 with the 320-point sidebar and x = −77 without it. Tap the visible part, check the Mount Fuji title and go back. The card returned to the same frame in both directions. Repeat without scrolling. The corresponding origins were 348 and 28. These checks cover the menu and the settled frame after transfer. They do not measure every frame of the display switch.

### R113. Where does a heading go as the next section pins?

On the expanded Duo simulator with iOS 27.2, place a plain UIKit table under a navigation bar. Give each section a 36-point header, five 50-point rows and zero header top padding. The adjusted top inset is 82 points. Compare both headings in document coordinates with a scroll view carrying the same section frames and adjustment.

At an adjusted edge of 285 the headings start at 250 and 286. At 286 they stay there. At 287 the second moves to 287 while the first stays at 250. At 341 the first still occupies the last 36 points of its section under the bar. Jump forward to 596 and back to 290. The visible headings return to 250 and 290. Returning the first to zero when the second takes over would expose a row through the bar. Use the physical clip top as well as the adjusted edge to preserve the outgoing heading (LLP 1263.004 D2).

### R114. What can matching gallery and detail frames miss?

On the open Duo simulator with iOS 27.2, start in the gallery, tap Mount Fuji and return with Back. The card starts and ends at (348, 377⅔) with size 196 by 140. The detail title begins at (346, 331⅔) and Info at (884, 361). Both runs matched these frames even when only one showed a press.

Record the display at 3×. Before the incoming page moves the gallery, sample one pixel per point over a 128 by 83 rectangle starting at (374, 408). Average the distance of each RGB channel from 255. Repeat 206 points to the right on the next card. On a tap the reference reading was 98 against 151 at rest. Without feedback it stayed at 151. With UIKit highlighting the link it reached 98 while the next card stayed at 144. Back restored the card at its original position and it accepted hits. These samples check feedback and placement at the start of the push and after the return. They do not establish identical animation timing.

### R115. When does a grouped list omit the space above its first card?

On iOS 27.2, put two sections with one row each and no headings in a UIKit table and a collection list. Use grouped and inset-grouped appearances. Read the first row’s origin in content coordinates and the distance between the rows. Repeat with the list starting 71 points down, then present the same controller in a sheet. The second gap stayed at 35 points.

On the SE simulator, the first gap was 35 with an inline title and zero with a large title. Both lists had three points of adjusted top inset in the same frame. Setting the item’s large title mode to never restored 35. On the open Duo the visible vertical bar gave zero even with that item setting. Hiding the bar restored 35 while the vertical edge trait stayed the same. A sheet with a hidden bar also gave 35. Neither the inset nor the edge trait alone decides the gap.

Open Mount Fuji and tap Info on the SE. Turn to landscape, choose Activities, return to portrait and choose Map. The sheet’s list starts at 71 points in landscape and 91 in portrait. Its Map heading carries its own space. The Activities card starts at 106 and 126, exactly 35 points from the list origin. The reference list and card each start half a point lower. The Map card returns to 131½ points. Changing the owner’s first margin at fixed size must leave an authored margin and the second gap alone. A repeated report must skip layout (LLP 1245.000 S3).

Check a native split separately. On the open Duo an inline primary column 320 points wide gave an inset-grouped collection list 35 points and a sidebar collection list zero. Keep the first sidebar row at (20, 82) through selection (R29). On the SE the ordinary list opens at 74 and the first row begins at (16, 109). Giving both lists 35 points would move the sidebar row to 117.

Push a page with an automatic title after a page that sets `largeTitleDisplayMode` to `.never`. With large titles enabled on the navigation bar, the SE kept a 35-point opening gap in both a table and a collection list. The gap stayed at 35 with one or two automatic pages between them. A nearer large title removed it. On the open Duo the vertical bar kept the gap at zero throughout.

On each simulator, vary the bar preference, the four display modes of each of the first and last items, zero to two intervening automatic items and two text sizes (Large and Accessibility Extra Extra Extra Large). Of the 192 combinations, assuming every automatic title was large when the bar allowed it missed six on the SE. Reading the nearest preceding explicit request on the same bar matched both list types in all cases. The second gap stayed at 35 points.

Turn the SE from 375 by 667 to 667 by 375 points and back. With the same title settings and text sizes, omit the intervening items. In landscape the horizontal bar kept the first gap at 35 even when it allowed a large title and the item requested one. Using the bar preference alone missed 22 of 64 landscape cases. The compact height check matched the table and collection list in all 128 cases. Varying the vertical size class without rotating gave the same result on the SE. The open Duo kept its vertical bar and a zero first gap in both size classes. Later gaps stayed at 35.

Override only the page’s height class on the SE. A compact page under a regular bar kept its large title and zero gap. Then give the navigation controller and its bar opposite height classes. Across the same 128 cases the gap followed the bar in both directions. Read the bar’s trait directly.

The measurement above mounts each list separately. Keep a table and a collection list together through two round trips on the SE. With a large title in portrait, the first mounted list opened at zero and the other at 35. Reversing their order exchanged those gaps. Selecting the second list with `setContentScrollView(_:for:)` for the top edge gave both zero in portrait. In landscape the selected list opened at 35 and the table kept zero. A single controller margin cannot describe both lists in those cases.

On the SE and open Duo, give each of two lists half the width of the controller. Try all four pairings of tables and collection lists. Set the top scroll view before presentation. Whenever the title removes the opening gap, the chosen list gets zero and its sibling 35 even though their adjusted top insets agree. Without a selection, the first child gets zero through a wrapper. Put an ordinary view or a different scroll view before the pair and both get 35. Hiding the first list, disabling its scrolling or turning off automatic inset adjustment did not pass the zero gap to its sibling.

Setting the second list after presentation can leave the first flush even after a data reload. The rule in LLP 1245.000 S3 follows the current selection as on a fresh presentation. It does not retain the previous list’s gap. In `only_the_primary_grouped_list_takes_the_title_gap`, move the binding from the second list to the first and back without changing the owner’s allocation. Check both gaps and the projected bar before repeating the controller report. The repeated report must cause no layout.

Check a release build with two 176-point inset-grouped lists under a native heading. Give each list two sections and name the right list as the top scroll view. Use no custom inset policy. Without a controller report, both first rows appeared 35½ points below their list origins on the SE. With the report, the rows began at 109 and 74 on the SE and at 117 and 82 on the open Duo. Switching to the left list exchanged the two positions. Switching back restored them. Both second gaps stayed at 35 through all three readings on each simulator.

### R116. Which window receives a click in the landmark picker?

On macOS 27.0.1, edit collection 1002 and open the picker. Deliver a mouse down and up at the center of Deadvlei through the active sheet. Choose Done and wait for the sheet to close. The editor stayed open with the new tile at 390 by 550, 540 by 420, 900 by 700 and 1100 by 840 points.

In a 900 by 700 window, add 23 points above the sheet content, 31 on the left, 17 below and 11 on the right. The center moved from (450, 372) to (460, 349) in sheet coordinates. At 540 by 320 the center started at (280, −31). Asking AppKit to reveal the row brought it to (280, 51). Both clicks added the tile.

In the nested sheets of R102, hit test row 5 in the front sheet at every stop. Deliver the mouse events to the hit view and check the sequence of selected row numbers. Scroll down 1600 points and select row 45. Using the document as the root of the hit test passed the inset checks but missed row 5 at (463, 389) on the first click.

### R117. Why can a search result disappear during a hold?

On the open Duo simulator with iOS 27.2, type `e` in Search. Hold Alps for 1.25 seconds, then drag it to the search field. Record the active display and follow the blue thumbnail and the dark label through the hold. Before the drag moves, the row occupies (340, 122⅓, 527, 78). On the SE it occupies (16, 60½, 343, 78).

With the results root one level above the controller’s normal content, both the thumbnail and the label disappeared for 705 ms on the Duo. A menu without a drag offer still lost them for 698 ms on the SE. Removing press dimming or using the default drag preview left the gap. A UIKit control with the same two interactions kept its contents visible. The settled menu alone missed the problem.

Keep the controller-relative target of R107. Stop inheriting paint order at the result controller (LLP 1263.002 D1). The thumbnail remained visible throughout the hold on both displays. Use the same rounded background for the menu and drag. With the card’s transfer on the result, dropping Alps into the field changed `e` to `e Alps` on both. Without the offer, the field kept `e`. Share, Favorite and Collections appeared on the Duo. The simulator did not offer Ask Siri.

### R118. Can the last badge scroll into view without moving the map button?

Open Map in the active window on macOS 27.0.1 and click Show Badges. Start with 900 by 700 points of content. Add 13 points of clearance at the top, 31 at the left and bottom, and 23 at the right. Shrink the content to 320 by 240 with the toolbar hidden. The native map’s safe area measured 266 by 196. The button ended 29 points from its right edge and 16 from its bottom. The strip was 98 points tall, with 16 points above it and 20 between it and the button.

Send a wheel event to the view hit at the center of the strip. The vertical scroll offset moved from 258 to 338 points. All 76 points of the last badge came into view. A hit 55 points left of the center went to MapKit. Remove the extra insets and restore the toolbar and window. The same map occupied the 580-point detail pane and all five badges fit. Window captures showed tiles and markers in both sizes.

In the AppKit navigation tests, reduce the safe height to 196 by changing only the bottom inset. Giving the badge group the full safe height lets the strip extend 16 points above the safe area. Check both ends of the strip, the button after scrolling and the hit beside the strip (LLP 1263.000 D1).

Check visibility by intersecting the item’s bounds with its AppKit `visibleRect`. Before scrolling, AppKit reported a 76 by 98 rectangle starting at y = −360 in the last item’s coordinates. That rectangle is nonempty and lies entirely outside the item.

### R119. Does a long hold start a drag or select a menu action?

On the open Duo simulator with iOS 27.2, add Mount Fuji to Favorites and scroll to the trailing end of the strip in Collections. The card occupied (657, 132, 196, 140) and the empty 2023 Trip tile occupied (606⅔, 330, 246⅓, 297⅔) in window points. Repeat with a plain UIKit control in a horizontal scroll view at the same position. Attach a drag interaction and a context menu with Share, Unfavorite and a Collections submenu. Give the tile a drop interaction. Record the menu action and the drag and drop callbacks separately.

Set the XCTest drag velocity to 360. Each path produced the same visible outcome in Landmarks and the UIKit control.

| Hold | Path and time at destination | UIKit control | Landmarks |
|---|---|---|---|
| 0.5 s | Center to center, 0.3 s | Drag began and the receiver got a drop. | The trip gained Mount Fuji. Repeating the drop left one tile. |
| 1.1 s | Center to center, 0.2 s | The menu stayed open without a drag. | The menu covered the empty tile. |
| 1.1 s | From (90%, 65%) of the card to (10%, 14%) of the tile, 0.2 s | The menu invoked Unfavorite without a drag. | Unfavorite highlighted, Mount Fuji left Favorites and the trip remained empty. |

For a drop check, confirm that a drag began before attributing a missing item to the receiver. Preserve the native menu’s tracking after a long hold (LLP 1263.003 D1). The times above describe these gestures on this simulator. UIKit chooses when to open the menu.

### R120. Which row takes the opening gap after insertion?

Start a grouped table and a grouped collection list with two headerless sections of one row each. Insert a section at index zero without animation, then delete it. Repeat with both inset styles, a large visible title and a hidden bar on the SE and open Duo simulators with iOS 27.2. Across 48 readings the first row started at zero under the large title and at 35 points with the bar hidden. Each later gap measured 35 points.

An opening margin attached only to the first section in source order put the first repeated row 35 points too low. Resolve the position in the mounted list instead (LLP 1245.000 S3). In `opening_gap_follows_the_first_visible_section` skip a hidden section, toggle a section before 64 repeated ones and retain the final authored margin. Move the safe edge by eight points after each change. The move requires at most four layout child visits and no host measurements.

Check the rows as well as the sections. The native full-width card occupied 52 points including one point at either end for the separators. Reserving those points again put two 52-point rows at 75 and 164 in the SE window. With the separators inside the card (LLP 1263.004 D5), the release app put them at 74 and 161 on the SE and 82 and 169 on the open Duo. Inserting a leading row moved both down by 87 points. Deleting it restored the original pixels on each display.

### R121. Does Increase Contrast change a grouped list in place?

Show two headerless sections with one 52-point row each in a grouped table and a grouped collection list. On the SE and open Duo simulators running iOS 27.2, change contrast in each appearance without replacing the controller. Read the system colours in that controller’s traits. Sample the centre of each row, the space between sections and both edges away from the labels.

The light ground changed from RGB (242, 242, 247) to (235, 235, 240). The dark card changed from (28, 28, 30) to (36, 36, 38). A stored light and dark pair kept both surfaces at normal contrast. With UIKit resolving the generated colours, the release build followed both changes on each simulator. Both light edges measured (232, 232, 232). The dark edges changed from (56, 56, 59) to (60, 60, 63). The card still occupied 52 points including its two lines, with 35 points between cards.

### R122. Does a system sheet use its own colours through the safe area?

Present two grouped sections in a large sheet without an authored colour scheme. On the SE and open Duo simulators running iOS 27.2, compare a grouped table and a collection list with the release build. Read the colours in the presented page’s traits. Sample the card away from its label, the gap, the top band and the bottom of the page. Repeat with increased contrast and launch directly in dark mode.

In dark appearance the window gave black behind a card at RGB (28, 28, 30). The sheet requested (28, 28, 30) behind (44, 44, 46), rising to (36, 36, 38) behind (54, 54, 56) at high contrast. In light appearance the controller’s white bands interrupted the grouped ground. Reading the layer owner’s traits and giving the sheet controller the generated dynamic page colour matched the native samples in both appearances on both simulators.

Check the frame before comparing automatic insets. In the Duo sheet a scroll view ending 17 points above the bottom received 17 points of automatic adjustment. A scroll view filling the page received all 34. A short document and a long one gave the same readings. Leave that calculation to UIKit.

### R123. What sets the opening height of a sheet title?

In the same large sheet, give the root a large title and nominate its grouped list. On the open Duo, replacing an empty stack placed the first row at window y = 82. Giving UIKit its root at initialization or pushing it without animation put the row at 134. Forcing layout before the sheet joined a window reproduced the 52-point loss even with the root initializer.

On the SE the presenting window contributed 20 points before the sheet had bounds. UIKit already adjusted the list by 122 points. Applying both contributions could collapse the title as the list moved to its final safe frame. Ignore the provisional window overlap while the sheet is detached. The opening adjustment then comes entirely from UIKit. Once the frame meets the safe top, the adjustment falls to zero.

In the release probe the first row began at 142 on the SE and 134 on the open Duo in both appearances with Increase Contrast off and on. These match the grouped table and collection list. Opening the sheet with a button also placed both the bar’s lower edge and the first row at those coordinates. The navigation probe rejects a replaced root, forced layout while detached, skipped layout on attachment and loss of the distinction between window and sheet measurements.

### R124. Does the sheet move a row twice as its title collapses?

Present a large sheet with a large title and 32 grouped rows of 52 points. On the iOS 27.2 simulators drag up 180 points at 120 points per second and hold before releasing. Drag back 86 and then 190 points. Compare the fifth row in window points with a grouped UIKit table at each stop.

| Host | Open | Up | Partway back | Top |
|---|---:|---:|---:|---:|
| SE, native table and release list | 350 | 180 | 256 | 350 |
| Open Duo, native table and release list | 342 | 172 | 248 | 342 |

A scroll view fitted to the moving safe rectangle shifted the row 222 points on the first drag. UIKit shifted it 170. The other 52 points came from moving the scroll view as the title collapsed. Extending just the list through its parent recovered the travel but lost the top clearance. The first row appeared 122 points too high on the SE and 126 on the Duo.

When the route paints the ground around its sole list, extend the native route and list together. The controller supplies automatic clearance to both. Keep the scene’s safe frame for the document and the accessible viewport. A separate control above the list needs its own space. Leave authored boundaries, explicit inset policies and ordinary scroll views in place.

Use the same pixel placement for the route and its list. A difference of 0.01 point before snapping can otherwise give them different backing heights. In the default window fit, insert a 60-point control above the list and remove it without closing the sheet. The fifth row moved down 60 points, returned to its opening position, then travelled 170 points on the next upward drag on both simulators.

### R125. Does the first drag match the second after a restore or a push?

Restore a stack with a grouped list on top. Use the rows and gestures from R124, then drag up 180 and back 235 points. Repeat by tapping a button that pushes the list from a page with a hidden bar. Compare each path to a native grouped table. On the iOS 27.2 simulators both paths gave a 106-point opening bar on the SE and a 58-point bar on the open Duo.

| Fifth row in window points | Open | Up | Partway back | Top | Up again | Top |
|---|---:|---:|---:|---:|---:|---:|
| SE, UIKit and release list | 334 | 164 | 240 | 334 | 164 | 334 |
| Open Duo, UIKit and release list | 290 | 120 | 196 | 290 | 120 | 290 |

Installing the stack before setting the large title put the SE row at 282 until the first return to the top. Setting the item’s mode before an animated push but enabling large titles on the bar afterward gave the same opening error. Set both before UIKit begins the transition. Without the stable frames, the next upward drag moved the row 222 points. On Duo the visible top moved from 82 to 24 and the row moved 228 points. Keep a stable native frame for both the route’s ground and the list. The accessible viewport still follows the safe edge. Both drags then moved the row 170 points. In the placement probe, change the route’s children, the list’s size and its inset policy separately. An unrelated row change must leave both frames alone.

Check motion inside a sheet separately from the stops in R124. Record an upward drag of 115 points at 65 points per second. In the first 50 points of collapse compare the displacement of the large title with that of the row text. The difference in the release build stayed within a quarter point over 43 sampled frames on the SE and 42 on the open Duo. This measures alignment while both texts are visible, not rendering time.

### R126. Does a cancelled Back swipe preserve the reading position?

Push the list from R125 from a page with a hidden bar. Scroll it up 180 points and begin a swipe two points from the window’s leading edge. Use the displayed list’s coordinates. On the open Duo the application reported a width of 669 while the window was 951 points wide. Drag across 22 percent of the bar, hold for 0.45 seconds and release. In the recording the previous page appeared over 70 points on the SE and 195 on the open Duo before sliding back. Both UIKit and the release list left row five at 164 and 120 respectively. Complete a second swipe and reopen. Row five starts at 334 and 290.

Repeat with a grouped list as the first page. Scroll it up 180 points before opening the second. On the SE, row six on the first page stayed at 216 after Back by swipe or tap. On the open Duo use 11 percent for cancellation. Both native and release lists moved row five from 120 to 178 as the bar returned. On a completed swipe the first page’s sixth row moved from 172 to 230. Preserve UIKit’s change in clearance. Subtracting 58 points again would put the row under the bar.

### R127. Where does a grouped list end?

In a window and a sheet on iOS 27.2, compare one row with 32. Measure from the final section footer to the end of the document, before the scroll view’s adjusted bottom inset. Grouped and inset-grouped tables left 20 points with or without footer text. A grouped collection list without a footer left the same 20 points after the last item. Both plain appearances left zero. The table’s own empty footer occupied another 17½ points on the SE and 17⅓ on the open Duo. The controller supplied zero and 34 points of bottom clearance respectively.

Push the 32-row grouped list from R126 and scroll to the end. Omitting the closing space placed row 32 at 597½ points on the SE and 565⅔ on the open Duo. With the list default from LLP 1245.000 S3 the release build and the table both placed it at 577½ and 545⅔. Cancel Back at the end and check the same row again. Reverse by 86 points and check row 30 at 549½ and 517⅔. Count the space once even with repeated sections and leave authored padding in control.


### R128. What if only one class computes the closing space?

Use the release list from R127. Let the first class omit bottom padding. Derive the second from it with `padding-bottom=(6 + 6)`. When the linker kept only inset expressions alongside a computed number, it lost the first class’s fixed length. The app built, but the list did not appear in the accessibility tree within five seconds of opening it on either simulator.

Keep the fixed length when the choice returns it. Scroll to the end, switch classes, then switch back. After each switch drag to the end again. Row 32 moved from 577½ to 585½ and back on the SE and from 545⅔ to 553⅔ and back on the open Duo. In the Mac layout test the gap after the last card went from 10 to 22 points and back. The extra 20 points belong to iOS alone.

### R129. Does the closing space survive selection in a sheet?

Open collection 1002 in the release app on iOS 27.2. Choose Edit and Select landmarks. Scroll to the end of the inset-grouped list, tap Uyuni Salt Flat twice, then choose Done. Measure the top of the 78-point row in window coordinates and check for a return to the editor.

| Simulator | First row at opening | Last row without the closing space | Last row with the closing space | Distance from row bottom to window bottom |
|---|---:|---:|---:|---:|
| SE | 130½ | 571½ | 551½ | 37½ |
| Open Duo | 122⅓ | 539⅔ | 519⅔ | 71⅓ |

Only the last stop changed. The row held its frame as the checkmark appeared. The distance includes the empty footer and the 20 points from R127. The open Duo also has 34 points below the safe edge. Check the sheet on the active display. An attachment from the other display can be black even when the test reads the correct frames.

### R130. Does a long wait in the menu test measure the lift?

On the SE simulator, put a 196 by 140 point photo in a horizontal UIKit scroll view. Add a context menu with three actions and target the controller’s view for the highlight as in R107. Press for 1.1 seconds, read the menu, tap outside and check the card’s return. With only the menu interaction, the XCTest case finished in 8.8 seconds.

Add an enabled `UIDragInteraction` to the same view and offer a single string. The menu was visible while XCTest waited for an animation completion notification. XCTest waited 60 seconds after the press and another 60 before delivering the outside tap. The case finished in 128 seconds. The release app on both simulators showed the same two waits.

Measure the release lift at a photo width of 210 points, before the menu appears. The photo cleared both edges by ten pixels on the SE and fifteen on the open Duo. On the SE the menu was visible within 0.82 seconds of that frame. The photo returned to its original frame on both displays.

Check the animation in the recording and the return in the final frame. A missing notification in this test can occur in UIKit alone. The total test duration cannot establish how long the user waited for the menu.

### R131. Can an editor disappear while the keyboard stays still?

On the open Duo simulator with iOS 27.2, add a 180 by 40 point input to the last metadata row in the Info inspector. Let the list handle the keyboard inset. Scroll to the end, tap the input and type a digit. Add 140 points below the controls above the list. Keep the same field, selection and keyboard.

The visible list began at 71 points and ended at 405. Growing the header moved the top to 211. The keyboard’s accessibility frame began at 449, below the suggestion strip. Measure clearance at 405. With only an inset-change check, the field moved from 319⅔–359⅔ to 459⅔–499⅔ and could no longer receive a tap. Checking the caret when the list shrank put the field at 365–405. Removing the extra height returned the field to 319⅔–359⅔. The next digit reached the same editor.

On the SE simulator, the field accepted text with no software keyboard visible. Its accessibility tree still contained a keyboard starting at 711 points, below the 667-point screen. After the same resize, checking only lists that reserve keyboard space left the field at 721½–761½. Following the focused editor placed it at 627–667. Shrinking the header returned it to 581½–621½.

On Duo, use a 160-point multiline editor in the last row and the ordinary header. Type nine lines, fold into the sheet and reopen the column. Before typing again, check the insertion point on the last line. The editor ended at 405 points in the column and 374 in the sheet. The caret and keyboard stayed visible in both directions.

### R132. Should a shorter list bring back an editor the reader scrolled past?

Use the release test from R131 on the open Duo simulator with iOS 27.2. Type a digit and scroll back to the first rows without dismissing the keyboard. Grow the header by 140 points. Measure the top of the input relative to the top of the list. Revealing every focused field moved it from 604⅓ to 154 points. The reader lost 450⅓ points of position.

Check the opening before resizing. The top of the list moved from 71 to 211 points and its lower edge stayed at 405. The field remained 604⅓ points below the top, outside the opening. Type another digit without tapping the field. Its value advanced from A1 to A12 and its frame returned to 365–405. This distinguishes an edit from a change of available space.

On the SE simulator the keyboard frame began at 711 points, below the 667-point window. The field held its distance of 651½ points below the list top as the list moved from 91 to 231. Limiting reveals to lists with keyboard clearance accepted the next digit but left the field at 882½–922½. Checking the adjusted opening on the edit brought the field back to 627–667 without another tap.

### R133. How far should a list scroll when the keyboard covers its last field?

Compare the Landmarks test from R132 with a UIKit scroll view and a single text field on the Duo simulator running iOS 27.2. In one control, end the scroll view at the keyboard layout guide. In the other, use the overlap as a content inset. Neither control requests a scroll. Type a digit, scroll back to the map, fold into the sheet and reopen the column.

Both controls brought the field back on the fold. The bottom of the field reached 405 points in the column, 374 in the sheet and 405 on reopening. Pinning the end of the document left 45⅓ points below the field in the column. Letting the visible field set the distance matched both controls in three release runs. The next digit reached the same field without a tap.

Isolate the inset change from the presentation change. In an 844-point list with 1,500 points of content, a field ends at 1,455. Start at the end of the document and add 336 points of keyboard clearance. The field needs an offset of 947. Following the footer moves to 992. Separately, scroll away from a multiline editor and change the inset from 662 to 612 points and back. Neither change should request a scroll.

Repeat without scrolling away. Both controls reached the same edges. On one return to the column, UIKit began revealing a field ending at 898 points while the list was 653 points wide. The width then fell to 280, the field moved up and the list stopped at the document end. The field ended 45⅓ points above the opening’s lower edge.

Exercise that sequence with a 690-point document and a 564-point list. The 230-point inset leaves 334 points visible. A field ending at 644 needs an offset of 310. Clamping to the document end leaves 356. Repeat at 356 and while the animation is still at 150. Require 310 for a reveal aimed at the field and the unchanged offset for a request 32 points to its right. Repeat with the field already on the clear lower edge and the keyboard docked throughout. Require 310 again. Leave 356 alone if the field had a 12-point gap or the list was disabled. In the separate inset test, repeat after a 1,900-point document shrinks to 1,500. The old end offset of 1,056 must give way to the live offset before revealing the field.

### R134. What covers the detail as the inspector returns to its column?

Record the inner display as the Duo simulator opens from 466 to 951 points on iOS 27.2. Open Info on Mount Fuji and fold the inspector into a sheet first. Repeat with the field from R133 focused. In three release recordings, an empty sheet covered the detail for 159 milliseconds with the keyboard closed and 160 and 155 milliseconds while editing. A separate trace showed the navigation stack already empty while its presentation container remained in the window for another 278 milliseconds.

Check the outgoing container when the inspector takes the page, before waiting for the split transition to finish. Leaving that container visible failed the check on both the SE and Duo simulators. With the dismissing surface hidden, all three repeat recordings showed the detail as soon as the inner display lit up. Both edits kept 44 points of clearance and accepted another digit without a tap.

### R135. Which page owns a fold during search over Map?

On the Duo simulator with iOS 27.2, open Map, show badges and type `e` in the sidebar. Fold from 951 points to 466, then reopen. With the selected visit on top, the fold lost the field, keyboard and results. Keeping the list visible alone still left the input gate on Map. Projecting the search source for input and keeping the primary in the split let the field accept `u` while folded and `r` on reopening without another tap. The field measured 362 and 587 points respectively. Alps began 40⅓ points below the list origin in each size.

Test both orders of the bounds and entry changes. UIKit can still own the secondary after its parent disappears. Restoring Map on that outgoing stack can give two navigation bars the same item. Moving the primary out of the collapsed split can lose the keyboard or turn the return to the source into Back.

In separate release runs, tapping Alps while folded opened its detail and reopening kept it in front. Closing search while folded returned to Map with badges open. The map filled the window after reopening. Its button stayed 29 points from the safe right edge and 16 from the safe bottom edge in both sizes.

### R136. Does a sheet keep its editor and keyboard clearance through a fold?

On the iOS 27.1 Duo simulator, open the medium detent in Duo Lab, tap Note once and send one digit to the application at each width. Type `1` at 951 points, fold to 466 and type `2`, then reopen to 951 and type `3`. Addressing the application prevents a fresh tap from hiding a lost responder. Compare the sheet and field with a UIKit page sheet using medium and large detents. Read the docked keyboard from the window’s root view. The keyboard element exposed to XCTest began 44 points below that guide.

The same sheet grew from 385 to 661 points high on focus. The field stayed focused and read `1`, `12` and `123`. The field, sheet, safe frame and keyboard guide matched UIKit at all three stops. In window coordinates, the sheet’s safe frame went from (149, 8, 653, 627) to (8, 8, 374, 636) and back. Both the sheet and presenter ended their scroll frames at the keyboard top, 405, 374 and 405 points. All four edge readings held on both pages at each stop. Dismissal restored the presenter’s scroll frame to (0, 82, 867, 553).

Separate delivery from placement (R103). On reopening, XCTest waited 60 seconds for an animation notification before sending the third digit and another 60 afterward. The digit was visible during the second wait. All 172 samples of the main thread during the first wait were in the event loop. The waits occurred with or without the navigation walk and with the keyboard resize animation disabled.

A smaller Contract app kept just the detent page, its sheet and six placeholder tabs. The fifth tab reproduced the waits. Moving that tab to the first position took 13 seconds for the entire test, as did removing the tabs. A UIKit comparison with seven tabs, the fifth selected, a child navigation stack and a sheet also completed in 14 seconds. These runs narrow the conditions for reproducing the wait. They do not measure touch latency or establish a cause.

## Confidence and exit criteria

Confidence is high for the reported diagnostics and the measured frames. Other applications and host versions need independent checks. Track each original scenario as unchanged, migrated with a stated equivalence test, or pending. A native screen can serve as an oracle while a declaration is being implemented. Remove that screen only after the same inputs drive the same observable results through Contract. Keep compiler acceptance, emitted host behavior and device evidence separate.
