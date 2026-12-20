# exact-engine-worker

`Worker<E: Engine>` owns no engine on the host. `start(capacity, construct, wake)`
starts one thread, calls the `Send` constructor there, and drops the engine there.
The engine and its `Platform` may contain non-`Send` values. Only the capability
must be `Send + 'static`; the constructor and engine types must be `'static`.
The crate's only runtime dependency is `exact-engine-api`.

The interface is asynchronous and does not implement `Engine`:

- `post(Event)`, `deliver(E::Capability, Reply)`, `resize(Viewport)`,
  `acknowledge(Acknowledgement)`, `refuse(Acknowledgement)` and `open(impl Into<String>)`
  return `Result<Sequence, Verdict>`. Each accepted call joins one bounded FIFO.
  A full queue returns `QueueFull` without enqueuing or allocating a sequence;
  retry after the worker releases capacity. Calls after termination return `Ended`:
  construct a new worker. Zero capacity is an error with its fix.
  `post_reserving_slot(Event)` counts the active call and reserves one slot for
  settlement. Completed calls release capacity while their verdicts await drain.
- `Notification::Verdict { sequence, verdict }` reports the engine's result;
  for `post`, this is its executed turn's result, or its admission refusal.
  `Notification::Opened { sequence, result: Result<String, Refusal> }` reports
  navigation. Sequence numbers identify accepted calls and order their results,
  including acknowledgements beside inputs. Concurrent callers are ordered at admission.
- `take_revision() -> Result<Option<Revision>, String>`,
  `take_work() -> Vec<Work<E::Capability>>`, `take_cancelled() -> Vec<Ticket>` and
  `url() -> Option<String>` read the mailbox. `None` for URL means construction
  has not published. These methods are also available on `Mailbox<C>`.
- `drain() -> Published<C>` atomically takes the revision, released work,
  cancellations and notifications and rearms the wake. Individual takes do not
  rearm: finish the host turn with a drain, consuming everything it returns.
- `mailbox() -> Mailbox<E::Capability>` clones publication access, including
  after dropping the worker. `Mailbox<C>` is cloneable and exposes only reads.
- `sync(Question) -> Result<Answered, Verdict>` and
  `turns(from: u64) -> Result<Vec<Turn>, Verdict>` are the closed waiting set for
  tools and tests. They wait for capacity and drain every earlier call in order.
  A presenter must never call either on a thread that must stay live.

The mailbox lock covers transfers only. No engine call, platform measurement or
wake callback holds it. Nothing in the engine is shared or locked. The input bound
counts waiting calls, excluding the turn in progress; synchronous tool queries wait
for capacity instead of bypassing the bound. Publications wait for the host to drain:
there is no output eviction or hidden loss, so a host must consume its notifications.
The published URL is the engine's projection, never a host navigation model.

A wake is a `Send + Sync + 'static` callback that schedules a host turn and returns
promptly, without waiting for that turn. At most one wake is outstanding between
atomic drains, no matter how many publications accumulate. Revisions, work,
cancellations, navigation results, terminal reports and actionable verdicts wake.
`Delayed` wakes for retry. `Accepted`, `Queued`, `Idle` and `Dropped` stay quiet on
their own. Rearming and publication share the same short lock, so neither can clear
the other's wake. The callback runs outside the lock; a drain can precede its invocation.

The worker normally takes a revision when the queue empties. On AppKit,
a continuous scroll can keep the queue busy across many turns. A refill
can pass compatible offsets for that view, one run of repeatable wheel
ticks, deliveries, pointer moves, hover changes and geometry reports.
A completed scroll can still publish its final refill past those reports
and deliveries on acknowledgement. Each frame covers only processed
calls. Queued input keeps its own sequences.
Consecutive AppKit viewport reports share one slot until another call
arrives. The latest complete report runs before that call (LLP 1250.001 D2).
An unread revision keeps its mailbox slot even if a settlement runs before
the host drains it. One revision handed over by the engine is in flight even while
it is still in the mailbox. Present the revision, keep its immutable data for
platform callbacks, then post its acknowledgement. Until that acknowledgement runs, further changes coalesce
inside the engine. Post `refuse` when application fails; recovery is the engine's.
`exact_engine_slice::run_presented` exercises this presenter schedule over all 45 notes
steps, applied scene tables and whole/delta flags against the directly driven
engine; its deferred `run` remains available to tools.

An Apple host adopts this by constructing the engine and its platform inside the
constructor closure, and by having `wake` enqueue a main-queue turn. That turn drains,
applies revisions, starts work, cancels released tickets, reads verdicts, and posts
acknowledgement after presentation. It keeps using the last applied revision for
synchronous platform callbacks. It must stop assuming a post, resize, open or
acknowledgement has finished when the handle returns; the identified notification
settles that call. Queue overload requires an explicit retry or host refusal policy.

`Platform::measure` is called synchronously on the worker's thread during layout.
A host's text measurement must be callable off its main thread and must not wait for
its main thread. Construct any thread-bound measurer there. A main-only measurement
implementation cannot be installed behind this worker. The worker imposes no other
measurement requirement and performs no main-queue dispatch itself.

Dropping the handle requests stop without joining. The current call and its publication
finish; queued input is not executed. Retain `mailbox()` and the wake receiver until
`Notification::Stopped { unrun, panicked }` arrives: it names every admitted sequence
that did not finish, in order. Queued payloads are detached under the mailbox lock
and destroyed after the terminal report is available, outside that lock. A caught
engine or constructor panic closes admission and includes the interrupted call. Process aborts cannot produce an in-process report.
A wake callback must not panic. No process-wide state or async runtime is used.

Acceptance is `cargo test -p exact-engine-worker`. Test-only retained mutations run
through the same latency, ordering, wake and bound acceptance paths. They introduce a
waiting post, per-item wakes, a stale drain that suppresses a competing publication's
wake, an acknowledgement overtaking input, and an unbounded queue. The deliberate
slow turn sleeps 300 ms; all condition waits use channels or the wake.
