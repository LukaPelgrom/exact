The saved notes page edits a title, sends declared PATCH requests, shows values
and status, and refreshes a keyed list. It has no routes. Publication succeeds.
The focused acceptance command is `cargo test -p exact-static-web --test saves`.
The hourly command is `cargo test -p exact-static-web --test saves saves_hourly_ -- --ignored --nocapture`.

The build and the check share the following boundary:

| Shape | Admission and witness |
| --- | --- |
| Action sends in the reverse of mutation declaration order | Generated: `send-order`; tickets and request initiation follow the action. |
| Record, list or option source arguments | Refused: `mutation source arguments need scalar types`; flatten arguments into scalar parameters. `saves_record_argument_refusal` builds the record fixture. |
| JSON parameter declarations outside lexical order | Refused: `mutation JSON parameters need lexical declaration order`; reorder the signature and its calls. `saves_parameter_order_refusal` builds `rename(title, id)`. |
| Composition with a reply in flight | Generated: `composition`, `composition-fixed`, `composition-arithmetic`, `composition-cancel`; repeated commits, trailing input, cancellation and subsequent typing compare committed text and edit counts. |
| A held callback whose row was removed | Generated: `removed-row`; a refresh removes the row and its retained callback returns `Dropped`. |
| Structural equality | Generated: `equal-record`, `equal-list`, `equal-option`; separately constructed equal values agree with the runner. |
| Derives that read mutation pending or failure status | Refused: `mutation status derives are not generated`; read status directly in the view or gate. `head-refused` and `derive-stall` retain the refusal fixtures. |
| Sends and mutation assignments in the same action | An action can clear one mutation and send another. The publisher refuses the saves cases that send and assign `saved0` in one action. |

`apps/notes/app.contract` uses one mutation, scalar arguments declared as
`id, title`, scalar equality, composition-capable text input and refreshed rows.
It does not use record arguments, reversed parameter or send declarations,
structural equality, mutation status derives or mixed send/assignment actions.

The program dimension in `web/tests/support/saves_product.rs` produces the send
order and three equality programs in both carriers. The remaining dimensions
exercise newest, queue and parallel policies; one or two mutations and sends;
successful and trapping continuations; forward and reverse replies; successful,
transport and HTTP failures; assignments between replies; sends between reply
and landing; immediate and deferred landing; three input histories; three refresh
histories; disposal; and grouped or separate admission at 63, 64 and 65 sends.
Every accepted bounded queue is drained. Every refused program is checked for
its named build refusal before any page comparison.

The candidate census has 39,291 rows. `histories.json` selects 30,130 distinct
(program, resolved events, expected observations) histories. A program the compiler
refuses is one history, its declared refusal, whatever its landing mode; a refusal
the product does not declare fails the census. Its ranges remove 9,161 equivalent coordinates and form an
observation corpus, not a runtime table. The exhaustive hourly census recomputes
every candidate's runner trace, checks the first representative of every history
and refuses any missing or extra range. A different program remains a different
history even when its visible output agrees: record and list equality are both
checked. Within a program, refresh coordinates that cannot execute, equivalent
reply coordinates and grouped overflow aliases have one representative. The
bounded alias seed appends the same history under a new name and is refused.
The duplicate counted-composition coordinate has the same program and events as
`composition`; its behavioral seeds run against that representative.

The copied runner supplies mutation transitions, work and committed text.
`fulfill` and `land_then` remain separate checkpoints. The emitted page is checked
hostlessly and through the same feed carrier in Chrome. Development-only
`exact.deferLanding`, `exact.land()` and `exact.verdict` expose those boundaries;
release pages omit them. Page compilation is reused only for identical source
programs within a comparison run; each schedule boots a fresh runner and page.

The JSON fixtures include a truncated array, truncated object, bare word,
trailing bytes and the wrong top-level type, as well as an empty reply. JSON
syntax failures show `source: invalid JSON` and retain the `error` code. Shipping
a parser solely to reproduce serde's wording is unnecessary. Until the engine
lane adopts that same message, the runner observation projects its syntax
message to this class. Shape failures still compare exact messages and the
`shape` code; wrong top-level arrays are not syntax failures.

Selection and focus are platform stimuli. Chrome normalizes an explicitly
backward collapsed selection to forward; the hostless carrier does the same.
During composition, the browser owns marked text and its selection. Replies do
not overwrite it. Only an uncancelled composition end commits, and its trailing
input does not commit twice. The retirement comparison projects the model's
owner law onto `pagehide` with `persisted=false`; there is no independent engine
retirement call per schedule.

The server records complete requests and emits readiness events. A deliberately
slow recorder withholds publication until the waiter subscribes; the unchanged
comparison refuses a seeded read that skips that wait, then passes with the
wait. Abort arrival order is a transport fact: server identities compare as a
set, while page cancellation order and ordered fetch initiation compare exactly.
Network and timeout injections carry their request ticket.

The hourly browser run uses seed `7086118`: 512 of 38,794 feed event words, 128 of
3,240 feed program cases and 256 saves histories with `bound == 0`. Named saves
programs and behavioral seeds run alongside the sample. The seed and failing
scenario are printed for replay. Browser sampling can miss an unsampled ordering,
program combination or browser-only fault. Large bounded parallel histories run
hostlessly: holding their replies on one HTTP origin would exhaust Chrome's
connection limit before every request can reach the server. The hostless product
and the complete candidate-history census remain exhaustive. The feed command
`cargo test -p exact-static-web --test feed feed_hourly_hostless_product -- --ignored --nocapture`
compares all 38,794 event words and all 3,240 program cases: 40,954 accepted
schedules and 1,080 named nesting refusals. Its forced-refresh artifact seed
is exercised by `seeded_feed_hostless_forced_refresh`.

Measured browser totals are 31.95 s for feed and 53.69 s for saves. In the feed
event-word sample, program preparation takes 1.35 s, page/CDP setup 14.33 s,
observations and carrier driving 8.03 s, and cleanup 0.09 s. Sampling removes
repeated page setup and observation work; it does not claim a faster browser turn.

The release page is held at 30,242 raw bytes and 6,886 Brotli bytes. Its script
is held at 27,141 raw and 6,442 Brotli bytes (quality 11, window 22). The
ceilings are in `web/ratchets/saves.toml`. Composition ownership, containment,
send ordering and structural equality link only into mutation pages. Other page byte ceilings
remain unchanged. Every artifact seed edits the emitted page and must be refused
by the same comparison that accepts the unmodified page. An awaited entry must
fail, and a passing listed entry fails the check; the awaited list is empty.
