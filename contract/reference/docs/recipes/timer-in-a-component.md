# Recipe: a component that needs a timer

A child component can own a [timer](timers.md) when every use is outside
`if` and `match` arms, `for` rows, tab panels and route screens. Each use
runs a separate timer and updates its own state. Here, holding the button
charges the capsule. Releasing it stops the timer.

```contract
component App
  view
    column padding=16 gap=12
      Capsule()

component Capsule
  state charge = 0
  state holding = false
  task charging when holding
    every(16, step)
  action step
    charge = min(100, charge + 2)
  action hold(on: bool)
    holding = on
  view
    column gap=8
      button pointerdown=hold(true) pointerup=hold(false) testId="capsule"
        text (charge < 100 ? `Hold to charge (${charge}%)` : "Charged") testId="status"
      progress value=charge max=100
```

```contract-test
test "a hold charges the capsule, and letting go stops it"
  tap "capsule" drag 0 0 hold 400
  expect text "status" == "Hold to charge (50%)"
  clock +500
  expect text "status" == "Hold to charge (50%)"
  tap "capsule" drag 0 0 hold 1000
  expect text "status" == "Charged"
```

Inside a region, a timer cannot reach the state that belongs to the region
(`syntax-child-request-place`). Keep the task and its state in the root.
Gate the task on the condition that shows the child and pass the state and
actions as props.

```contract
component App
  state charge = 0
  state holding = false
  state open = true
  task charging when open && holding
    every(16, step)
  action step
    charge = min(100, charge + 2)
  action hold(on: bool)
    holding = on
  view
    column padding=16 gap=12
      if open:
        Gauge(charge=charge, down=hold(true), up=hold(false))

component Gauge
  props
    charge: number
    down: action
    up: action
  view
    button pointerdown=down pointerup=up testId="gauge"
      text (charge < 100 ? "Hold to charge" : "Charged")
```
