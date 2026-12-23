# Framework workloads

Run the Chromium workloads, including the [inbox](#inbox), dashboard trials and regression tests from the repository root with the [web test prerequisites](../../INTERNALS.md#verification).

```sh
bun test web/tests/workloads
EXACT_WORKLOADS_FULL=1 bun test web/tests/workloads
```

Use `-t 'navigation pinball'` to select one test. The full run takes several minutes. Each run builds the Contract fixtures with the workspace CLI and serves them on loopback. The sheet uses a development build for its work counters. The other cases use release output.

| Workload | What must hold |
|---|---|
| Typing torture | Insert 10,000 characters, type emoji, compose Japanese text, then replace a selection. Check the suggestion, focus, text, caret and formatting. A live range on the last character of the preview must survive the edits. Full uses 100,000 characters. |
| Spreadsheet | Edit a quantity against a price read from a sheet of 1,000 and then 100,000 cells. Each edit takes one turn, evaluates each of four formulas once and updates one binding. The unchanged 10 × 12 window gets zero DOM mutations. |
| Infinite canvas | Drag to pan a 64 × 64 board of buttons, pinch the viewport and tap. Check hit testing against viewport and grid geometry. At 64 and 4,096 tiles a selection reads attributes on at most two tiles without scanning the grid. Resizing keeps focus on a surviving tile and disables detached tiles. |
| Gesture wrestling | Swipe diagonally in a carousel inside a vertically scrolling sheet. Only the intended axis moves. Cancelling a handle drag restores the sheet. Releasing one dismisses it exactly once. |
| Navigation pinball | Open, edit and leave 20 details, including returns during transitions. Verify the URL, stack, last row and fresh field on each visit. No turn may make a structured copy. After forced collection, all but the most recent detail must be reclaimable. Full runs 1,000 trips in bursts of at most 150 per 11 seconds. |
| Kill and resume | Freeze and resume a draft, then discard the tab before sending, before commit, after commit with the reply held, and after confirmation. A new tab must read the last committed title from the test server. Check for duplicate writes. |
| Resize chaos | Enlarge mixed-script text and resize 12 times around a layout breakpoint, including a keyboard-sized reduction in height. Check wrapping, width, focus and selection. Keep all 48 row nodes and make no structured copies. Full resizes 120 times. |
| Live dashboard | Send 10,000 synthetic input events in batches of 100 at a target of 10,000 per second. Check the sample count and a derived quote after each batch. Three browser clicks must register, including one during the stream. |
| Do nothing | After 1,000 updates, observe 500 ms of quiet. No timer, animation frame or idle callback may run in the page. No DOM change or layout may occur. Full observes five minutes. |
| Two copies | Type different drafts in two same-origin frames, remove one, then keep editing in the other. Text and edit counts stay independent. |

On the first navigation the 32 plain text rows must have no click handlers, while the Back button must have one. Editing and resizing must keep the same paragraph nodes and make no reads of the main element’s child collection. Each check includes a positive control.

Two extra tests exercise row order at 8 and 64 rows. The editor shows repeated suggestions with distinct keys. Editing, clearing and restoring the suggestions must preserve surviving nodes and make no structured copies. The dashboard must keep the fragment when it normalizes the opening URL, return to it on Back and read no child collection on an ordered update. It must also recover after a move, a removal and a duplicate without losing input focus.

At both sizes, each dashboard edit reads the derived price once for the receipt and at most once for all quotes. The test checks a skipped branch, a changing accessibility label, the identity of a retained text node, and the counts of attribute reads, temporary arrays and binding lookups. Each probe also counts a deliberate extra operation. A separate edit to the receipt label must leave the receipt text unchanged without reading the price again. The fixed dashboard counts one lookup of the quote group per edit and no temporary write pairs or handler assignments on a retained quote. A refused calculation must leave the last accepted sample visible and the next click usable. Two other cases combine the fixed quotes with a list whose keys change and with a selectable board.

One save regression holds two replies and delivers the older one last, even after cancellation. The newer value must survive. A malformed reply must leave the stored value intact and the next save must succeed. The other regression checks that an edit after 8 or 64 saves examines zero completed requests.

Each `WORKLOAD` line contains JSON. For each visit, `inputToSecondFrameMs` gives p50, p95 and p99 from trusted input events to the second animation frame callback. An empty sample has null percentiles. The editor reports the initial insert separately. The browser also reports long animation frames, renderer task, script and layout times and the change in used JavaScript heap.

The board reports p50 and p95 synchronous handler time for 24 scripted selections after the touch test. Its retained bytes are the change in JavaScript heap after forced collection, from before loading the board to after the selections. The dashboard reports the time spent setting and dispatching its 10,000 inputs separately from elapsed time, which includes pacing delays. Compare timings on the same machine under similar load. Only behavior and work counts decide pass or fail.

The board exercises browser scrolling, zoom and hit testing over a finite surface. The restart case exercises a fresh web session backed by a loopback service. Native process death, local store durability, physical display latency and device energy require separate measurements.

## Inbox under load

Run `bun test web/tests/workloads/framework.test.mjs -t 'inbox load'` for the seven combined cases and their negative controls. Set `EXACT_WORKLOADS_FULL=1` for the counts below. To run just the hour-long case, use `EXACT_INBOX_SOAK_MS=3600000 bun test web/tests/workloads/framework.test.mjs -t 'inbox load session'`.

| Case | Full exercise | What must survive |
| --- | --- | --- |
| busy | Repeat J 120 times at 60 Hz and insert 24 threads | All 120 selections in order, the final thread and unread count |
| storm | Type, delete and retype 64 queries. Finish the last request in each group first | Every stale response leaves the current term and all result IDs intact |
| mutate | Scroll 36 steps. Insert a row at the head, drop the tail and change a visible row's height on each step | Order, height and the thread under the pointer |
| resize | Resize a three-pane window 120 times across the folder breakpoint | Pane widths, draft, focus and caret |
| rich | Open and traverse an 80-message conversation eight times | Emphasis, all decoded timelines and the last reply |
| session | Navigate, open, edit, close, search and clear for a minute. Alternate 19 and 18, each matching twelve rows | One new query per cycle, its matching reply, the same document, restored inbox, latest draft and focused, cleared search. Record heap use and DOM counts |
| pressure | Repeat the busy case with a worker touching 48 MiB | Same results and continuing worker activity |

Each `WORKLOAD` includes renderer, script and layout time in ms. The trace counts samples at or above 16, 33 and 50 ms. It keeps the recent event kinds and targets, without typed text. Event Timing records browser-reported, rounded input-to-next-paint durations for interactions meeting the browser's 16 ms reporting floor. Several events can share one interaction ID. Dispatch delay, animation intervals above 24 ms and long frame script attribution are separate observations. These clocks exclude panel scanout. The session sends incidents, input delays and long frames to the driver before each memory sample. The visit includes all five inputs per cycle. Heap and DOM counts include objects awaiting collection. Neither timings nor heap samples are pass thresholds.

## Inbox

Run `bun test web/tests/workloads/framework.test.mjs -t inbox` for the browser cases. Set `EXACT_WORKLOADS_FULL=1` for the complete matrix. Use `inbox.contract` as `app.contract` to drive the same inbox by hand. The title takes focus at launch. Use j and k to move, x to toggle a selection, a to select the loaded page, e to archive, z to undo, / to search, p for commands and Escape to return. Home and End go to the first and last pages of the current folder.

The two folders each address 50,000 synthetic threads. The Contract calculates a 200-thread window from the offset. Search and selection operate on that window. Each incoming message takes the first slot and evicts the last. A row occupies 36 logical pixels. The AppKit store below materializes the entire seed.

| Case | Full run and checks |
| --- | --- |
| Mounted buttons | Check the extent of 200 rows, fewer than 24 mounted buttons at 800 × 720, retention of a focused row offscreen and the click target after recycling. |
| Queued input | Send Escape and four moves without waiting between events. Cover search, composition, click dismissal and the reverse transition into a field. A seeded late handoff loses the first move. |
| Replacement | Switch folders and pages, archive by ID, undo, select all 200, filter and click the expected thread. |
| Commands | Run 20 searches each at 127 and 2,000 entries. Check the visible winner, execution count, no-match behavior and restored focus. |
| Repeat | Hold each direction for about five seconds each at 75 and 30 ms. Report scheduling error, event age, renderer task time and time from release through reading the expected cursor. |
| First key | Cross 1, 5, 10, 20, 40 and 60 rendered rows with 0, 25 and 100 extra key branches. Disable windowing only in this matrix so each requested row is mounted. Pair two F13 events after each style, text or disabled change. Check zero DOM writes and real Tab order. Times span capture through the root handler. Sub-resolution readings can be zero. |
| Scroll | Send 360 wheel deltas in three seconds, reversing every 40 events. Cross 24 and 90 pixels with plain and detailed rows, pointer inside and outside, with and without inserts. Verify total displacement, anchor, accessible name and click. Report animation frame intervals, event age, renderer task share and added list children. |
| Launch and edits | Check populated rows and the first key on fresh and repeated page loads. Rebuild a label, then its handler. Confirm the new label and two-row jump. Build time includes static publication. Usable time runs from navigation through two animation frame callbacks after the first successful key. |
| Search during import | Erase one query and type another while inserting rows. Deliver the cancelled reply last. Check all result IDs, no empty list and no pending work. |
| Draft retry | Cancel a failed draft, supersede another and retry the current one. Count callbacks and writes through the retry deadline and a minute of quiet. |

The browser reports milliseconds and sample counts. Key and command round trips include driver overhead. Frame callbacks measure scheduling. Physical display latency needs a separate instrument. Timing is diagnostic. Only behavioral and work checks decide pass or fail.

### Phones

Build the mobile probes only in a test application using the same Contract. Both check folder replacement, archive, undo, 40 invoice matches, clearing the filter, one palette action and selecting the expected ID after a native fling. Start each trial with a fresh session.

- On iOS, add [Inbox.swift](native/Inbox.swift) to the test application. Call `try await Inbox.run(session)` on the main actor with a trailing closure that requests an upward swipe from the UI test driver. The probe waits for deceleration and reads the applied controls.
- On Android, add [Inbox.kt](native/Inbox.kt) beside the hybrid activity. Call `Inbox(read, tap, edit, fling).run()` on a control thread. Read the applied scene on the UI thread, dispatch touches at the specified control, edit the native field and return the settled list offset in dp after an upward fling. Wait for owner and UI queues after dispatch.
- Report each platform separately. UI automation, polling and native event delivery contribute different amounts of time.

### macOS

Use the staged AppKit host checkout with the bounded mail workload. It has its own native fixture, the same thread IDs and window size, a worker and a 100,000-record store. Run the optimized deferred window there. Then read its JSON from this checkout. Set `mac` to the AppKit checkout and use an absolute output path.

```sh
out=$(mktemp -d)
(cd "$mac" && EXACT_MAIL_OUT="$out" cargo test -p exact-macos --test appkit_hardware mail::bounded_mail_on_appkit -- --ignored --exact)
EXACT_INBOX_APPKIT_REPORT="$out/offscreen.json" bun test web/tests/workloads/native/mail-report.test.mjs
```

The native check requires 40 moves at 30 ms, 120 at 60 Hz, 50 folder replacements, 96 dismissals and zero publications from 24 unbound keys. It checks view creation, key loop rebuilds, viewport coverage and all three scroll sequences. Report late keys separately from dropped moves. Deferred windows measure work through applied AppKit views. They cannot measure foreground input to display latency.

## Dashboard throughput and interaction latency

Run `bun test web/tests/workloads -t 'uncapped dashboard'` for two independent release trials. Both use a fresh [dashboard](dashboard.contract) and check the displayed number, sample count, last quote and click count after each group of 100 edits. Neither waits for a timer or animation frame between groups.

- `dashboard-uncapped` sends 10,000 edits with clicks after edits 100, 3,000 and 6,000. Divide 10,000 by elapsed seconds for `eventsPerSec`. The clock includes dispatch, delivery and checks. This measures throughput with one outstanding batch.
- `dashboard-interaction` sends the same stream with a click immediately after each group's last input, before waiting for that group to settle. The 95th smallest of 100 click-to-result times is `p95Ms`. The result requires both the click and the batch to be applied. Keep the raw samples. Browser clock resolution may round short intervals to zero.

These synthetic controls measure the time until the updated host state can be read. Display scanout, physical touch and frame scheduling are outside this measurement. The paced browser test retains its separate input-to-frame observations.

### Native drivers

Compile the same Contract source in release mode with test identifiers. Include the driver only in the benchmark build. Use a new session for each of `uncapped`, `interaction` and `paced`. The paced driver schedules a group every 10 ms and catches up immediately if late. A missing result invalidates the trial.

- **Apple.** Add [Dashboard.swift](native/Dashboard.swift) to the test application. After opening the home view call `try await Dashboard.run(session, mode: mode)` on the main actor with the mounted `SessionView`. Save the returned dictionary as JSON. This calls the text field's editing-changed action and the button's touch-up-inside action and reads the mounted labels.
- **Android.** Include [Dashboard.kt](native/Dashboard.kt) beside the hybrid activity in the test APK. Call `Dashboard(ui, field, read, tapMark, barrier).run(mode)` on a control thread. Save the returned JSON. `ui` runs a closure on the UI thread and waits for it. `field` resolves the mounted `feed` editor. `read` reads the applied scene text by test id. `tapMark` dispatches a down and up at the center of `mark` on the canvas without waiting. `barrier` waits for an empty task posted to the owner executor, then an empty task posted to the UI thread. Never wait on the owner from the UI thread.

Record the device, OS, build and individual runs. Report the median throughput and the median run p95 separately. The native and browser drivers have different dispatch and observation costs.
