<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a timer that survives a relaunch

Keep a stopwatch running across a quit and relaunch by saving its start as a date.

**Targets** Web, iOS, Android, macOS, Linux. Linux resets the timer on relaunch because it does not save `persist` values.

`performanceNow()` restarts at 0 on every launch, so a start mark that outlives it is a date,
`time.epochAtZero + performanceNow()`. It is a small number: a root `state … persist` keeps it, with
no data module ([a remembered setting](persisted-setting.md)).

```contract
type Time = {
  epochAtZero: number,
}

fn pad2(n: number) -> string = n < 10 ? `0${n}` : `${n}`
fn clock(ms: number) -> string = `${floor(ms / 60000)}:${pad2(floor(ms / 1000) % 60)}`

component Stopwatch:
  state startedAt = 0 persist
  state banked = 0 persist
  state now = 0
  resource time = exactTime() as shape Time
  derive running = startedAt > 0
  derive elapsed = banked + (running ? max(0, time.epochAtZero + now - startedAt) : 0)
  task tick when running:
    every(250, step)
  action step:
    now = performanceNow()
  action toggle:
    let at = time.epochAtZero + performanceNow()
    now = performanceNow()
    banked = running ? banked + at - startedAt : banked
    startedAt = running ? 0 : at
  action reset:
    banked = 0
  view:
    column align-items="center" gap=16 padding=32:
      text clock(elapsed) font-size="4.5rem"
        font-variant-numeric="tabular-nums"
        max-width="100%"
        white-space="nowrap"
        overflow="hidden"
        text-overflow="ellipsis"
        testId="elapsed"
      row gap=12:
        button press=toggle testId="start-stop":
          text (running ? "Stop" : "Start")
        button press=reset disabled=(running || elapsed == 0) testId="reset":
          text "Reset"
```

```contract-test
test "a running timer keeps its start mark across a relaunch":
  epoch "2026-10-10T09:30:00Z"
  tap "start-stop"
  clock +5000
  expect text "elapsed" == "0:05"
  reload
  expect state startedAt == 1791624600000
  clock +5000
  expect text "elapsed" == "0:05"

test "stop banks the time, and reset clears it":
  epoch "2026-10-10T09:30:00Z"
  tap "start-stop"
  clock +65000
  tap "start-stop"
  reload
  expect text "elapsed" == "1:05"
  tap "reset"
  expect text "elapsed" == "0:00"
```

- Store dates (`time.epochAtZero + performanceNow()`), never `performanceNow()`: after a relaunch
  a stored one counts from the wrong moment and the timer shows decades. Time spent before a pause
  is a duration (`banked`), safe to keep.
- Read `performanceNow()` in the action itself, not the `now` the timer last wrote, which can be
  250 ms old.
- Set a positive `epoch` in each test. The default is zero, which this timer
  uses to mean stopped. A hostless `reload` reuses the epoch and restarts
  `performanceNow()` at zero. Advance the clock to the same instant to check
  the running timer again.
- The readout is deliberate design: its size in `rem`, which grows with Dynamic Type as a bare
  number would not, with `tabular-nums` ([a numeric readout](numeric-readout.md)).
