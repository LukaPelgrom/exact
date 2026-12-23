<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a numeric readout

Show a large number that changes in place, such as a total or a timer, on one line at a size that follows the reader's text size.

**Targets** Web, iOS, Android, macOS, Linux

Use tabular digits for numeric columns and values that change in place, such as
a timer or a running total. Keep the default spacing for labels and prose.
A size in `rem` follows the reader's text size, including Dynamic Type on iOS.

Keep the number on one line with `white-space="nowrap"`. If it is too wide,
`overflow="hidden"` and `text-overflow="ellipsis"` truncate it at the preferred
font size.

Contract recognizes `-exact-fit="shrink"`. No app target supports it yet.

```contract
component Water:
  state ml = 750
  state goal = 2000
  action drink(amount: number):
    ml = ml + amount
  view:
    column align-items="center" gap=4 padding=24:
      text `${ml}` font-size="4.5rem"
        font-variant-numeric="tabular-nums"
        max-width="100%"
        white-space="nowrap"
        overflow="hidden"
        text-overflow="ellipsis"
        testId="total"
      text `of ${goal} ml today` color="-exact-secondary-label"
      row gap=12 margin-top=16:
        button press=drink(250) testId="add-250":
          text "+250 ml"
        button press=drink(500) testId="add-500":
          text "+500 ml"
```

```contract-test
test "the total grows":
  expect text "total" == "750"
  tap "add-250"
  expect text "total" == "1000"
```

- `max-width="100%"` keeps the readout within the centred column. Put the unit
  and goal on their own line so they stay visible when the number is truncated.
- Use the default colour or `color="AccentColor"` for the number and
  `color="-exact-secondary-label"` for its label. Both adapt to dark mode.
- Tabular digits keep the same width as the value changes from `98` to `99`.
  The jump to `100` needs room for another digit. If every digit matters, check
  the widest value at the largest text size and give it enough space.
