<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a component that needs a timer

Run a timer inside a child component, and stop it when the component's own condition turns false.

**Targets** Web, iOS, Android, macOS, Linux

Each use of a child component can run its own [timer](timers.md). Inside
an `if` or view `match` arm, an unkeyed child's timer runs only while the arm shows and
the task's own `when` holds. The child's state initializes at launch and
keeps its value while hidden.

An unkeyed child's timer runs at the root. Its schedule, action and the child's state
initializers cannot use a value bound by the arm or state that belongs
to the arm (`syntax-child-request-state`). Pass those values and actions
from outside the arm.

To restart a child's state and timer together, give its call a key.
With `Card(id=selected, title=title) key=selected`, a title edit keeps the
deadline of a `mount` task. Switching cards starts a fresh timer, even on a
return to the first card. This requires a child with local state and
`after`, `every` or `every(frame)` without scheduling options.

Here, the button starts the charge, and a second press pauses it. Android does not draw
the `progress` bar yet.

```contract
component App:
  view:
    column padding=16 gap=12:
      Capsule()

component Capsule:
  state charge = 0
  state charging = false
  task fill when charging:
    every(16, step)
  action step:
    charge = min(100, charge + 2)
  action toggle:
    charging = !charging
  view:
    column gap=8:
      button press=toggle testId="capsule":
        text (charging ? "Pause" : "Charge")
      text (charge < 100 ? `${charge}%` : "Charged") testId="status"
      progress value=charge max=100 aria-label="Charge"
```

```contract-test
test "the capsule charges until it is paused":
  tap "capsule"
  clock +400
  expect text "status" == "50%"
  tap "capsule"
  clock +500
  expect text "status" == "50%"
  tap "capsule"
  clock +1000
  expect text "status" == "Charged"
```

If any use sits in a `for` row, an optional `match` arm, a tab panel or a
route screen, the compiler refuses the child task
(`syntax-child-request-place`). Keep the task and its state in the root.
This example shows how to gate a root timer and pass state and actions
as props.

```contract
component App:
  state charge = 0
  state charging = false
  state open = true
  task fill when open && charging:
    every(16, step)
  action step:
    charge = min(100, charge + 2)
  action toggle:
    charging = !charging
  view:
    column padding=16 gap=12:
      if open:
        Gauge(charge=charge, charging=charging, toggle=toggle)

component Gauge:
  props:
    charge: number
    charging: bool
    toggle: action
  view:
    column gap=8:
      button press=toggle testId="gauge":
        text (charging ? "Pause" : "Charge")
      progress value=charge max=100 aria-label="Charge"
```
