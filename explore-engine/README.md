# The shipping engine under the hostless explorer

`exact-explore-engine` drives the interim through `engine/api` (LLP 1177 §5
and LLP 1172.000 E19). It compiles the runner corpus's fixtures with shown
controls for their actions. It takes and acknowledges scene revisions, reads
the fixture's rendered content, and collects new turn records. Presses carry
the identity and generation of the applied scene. The fixture's synthetic
refusal must be chosen before posting. A later command cannot edit the FIFO.

The carrier returns app-source answers on the capabilities it received and
exercises foreign-session delivery with a second engine. The timer fixture
renders its task serial. An active timer's payload is configured by a shown
input, after which the carrier captures and posts the newly published arm.
A stale wake posts its originally captured arm.

Replay compares the engine's verdict, ordered calls, armed deadline, written
slot values and published fixture text. For the reference, native ticket order
identifies the released targets, the fixture declares their sources and
arguments, and the runner's observed slot changes give the expected writes.
Model-only inputs and inputs without a carrier operation have a recorded
reason and contribute no matching steps. A refusal after a queued press and
an unrepresentable lifetime or recovery operation count as cannot-take.

The search runs at the runner's bound of 2 and seed 4660 with 80 seeded attempts
per fixture. It records failed edges and continues the other candidates.
`findings.toml` keys unresolved findings and declared boundary differences by
their reproducing schedules. The named tests pin `[[contract]]` rows against
both sides. A second send to the same Contract mutation slot cancels the
first request. The model's independent-request fixtures still accept both
replies on those schedules. The `[[independent]]` controls replay the
separate-slot program, where both legs agree. The trapped one-shot's replay
also compares its verdict and control with the model. The selected lifecycle
receiver is compared with the model for suspension. The clock contracts
also exercise the clock door without the lifecycle receiver.

The `owner-pause` contract checks that the compiler refuses a child's
mutations and tasks under `if`. On each listed fixture the model retries a child's
reply after its owner resumes, and the engine adapter refuses owner pause.
The `owner-pause-without-child-work` contract pins the idle and root-owned
fixtures. The adapter drives no `Life HiddenPaused` step at the boundary. After
End, the adapter takes each step but a checkpoint import as the model's
witness, because no engine is live.

A posted control or fixture refusal waits behind a queued press
(`posted-input-waits-behind-queued-presses`). A live reload has no engine input
(`reload-has-no-engine-input`). On the durable and refused-commit fixtures the
adapter drives a sender's hiding unless the model would retire that sender's
pending, held or queued work.

The adapter refuses suspended visibility and Drop commands by name.
`visibility-waits-for-resume` compares each side's drained outcome with its
own running control. A posted visibility control waits for Resume, while
the model applies the command immediately. `drop-while-suspended` checks
that a refused Drop keeps its ticket. A separately pressed authored cancel
waits for Resume and reaches the outcome of a running Drop. On Timer, the
test presses the shown disarm directly because the clock boundary hides
the current arm during suspension.

The routed engine checks exercise a timer, resource and mutation with the
invoking visit visible, covered and removed. A gate that stays true lets
the original work settle. A gate on the top visit disarms the task and
releases the read on cover or pop. An assignment in each authored exit
also clears the pending mutation. Uncover issues a fresh read and re-arms
the task. The original replies remain cancelled.

```sh
cargo test -p exact-explore-engine -- --nocapture
```

The method census parses the host-facing trait declarations, including the
optional drawing trait, and prints each mapped step and each named gap.
Durable reload and checkpoint import are contracted differences, pinned on
both sides by one test. The census requires review of those rows when a
boundary method, input variant or unmapped explorer step is added. A separate test opens a fresh engine at the same
URL and checks the state and work it publishes.

The ordering check drives eight schedules through the interim. It compares
journal writes, input verdicts and published text with the decided model.
A drive drains available runs and delivers any still-due wake through the
captured clock door. The writes show the time each handler observed via
`performanceNow()`. The replay takes the first of two equal-deadline
firings and checks the scene before applying the second. The clockless
carrier counts its calls to the plan classifier.

`findings.toml` holds the decided traces and both earlier alternatives.
A schedule that differs from the decided model needs an `awaited` entry
with the reason and the exact engine trace. Remove the entry when the
engine agrees with the model. The acknowledgement and reply cancellation
probes have their own recorded engine traces.

```sh
cargo test -p exact-explore-engine --test census --test ordering -- --nocapture
```

The search compares every driven press verdict with a model replay as it
checks fixture roots and generated schedules. It counts witness-only presses
by the reason the adapter could not drive them. The capacity record applies
when the model has eight queued inputs and returns `QueueFull` while the
engine has fewer than sixteen and returns `Queued`. Both queues execute
admitted input in FIFO order.
`no-synchronous-press-receiver` records that the M2 boundary takes every press
as posted input. The explorer's synchronous probe posts a shown press and,
if queued, uses the agent query as a barrier. At capacity the post answers
`QueueFull` whether running or suspended. With room during suspension the
post answers `Queued` and the query answers `Suspended`. The model's
synchronous member drains earlier input when running and answers `Queued`
when it retains the press for resume. The search attributes a shared
press-equivalence failure to this record when the same press has the recorded
verdict pair and a full engine queue. The method census checks the boundary
and the adapter's post-and-query path so a new receiver reopens the record.
