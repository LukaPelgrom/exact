<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: content design

Give a screen a clear focal point with native controls and the parts in `exact:content`, such as round buttons, answer tiles and badges.

- **Chrome is the platform's** (bars, sheets, alerts, tabs, a form's controls: unsaid, native,
  dark-aware); **the content is yours:** rows, grouping, where actions sit. The screen's
  purpose gets a focal point: large type, a fill (the accent or a system colour), room.
- **Emphasis is a part, not paint on a control.** A `background-color`, `border` or
  `border-radius` on a `button` makes it your own box. `RoundButton` and `AnswerTile` keep a
  button's semantics, a target over 44 points and legible ink. `contract vocab <Part>` gives a
  part's props and a call to paste, and [the controls reference](../../../../docs/site/pages/controls.md)
  lists the hosts that accept each part. `RoundButton` keeps an 80 px circle (about 7
  characters) and its title the default body size at every text size, as the Clock's. For more
  words or a width that grows with text, use `button buttonStyle="filled"`.
- **A status is a `Badge`** ("Full" beside the title). **An action that can't be taken is
  disabled with its reason** under it (`disabled=full`; in a grouped list, the section's
  `footer`), never left enabled to refuse after the tap.
- **A wide window gets the composition the content wants.** One number and its actions (a
  tracker, a timer): a focused column, centred, with a `max-width`. A list and its detail, or a
  dashboard of cards: two columns (`flex="1 1 320px"` in a
  wrapping row).
- **A value is shown once:** a card with a number and a second, larger copy beside it is a slip.

The centred column
grows with the root font. A long [readout](numeric-readout.md) ends in an
ellipsis. The row uses `align-self="stretch"` to spread the buttons apart.

**Targets** iOS, Android, macOS

```contract
use RoundButton from "exact:content"

component Stopwatch:
  state running = false
  state laps = 0
  action toggle:
    running = !running
  action lapOrReset:
    laps = running ? laps + 1 : 0
  view:
    column align-items="center" gap=32 padding=24 max-width="22.5rem" margin-left="auto" margin-right="auto":
      text "00:12.40" font-size="4.5rem"
        font-variant-numeric="tabular-nums"
        max-width="100%"
        white-space="nowrap"
        overflow="hidden"
        text-overflow="ellipsis"
        testId="readout"
      row align-self="stretch" justify-content="space-between":
        RoundButton(
          label=(running ? "Lap" : "Reset"),
          tint=none,
          press=lapOrReset,
          disabled=(!running && laps == 0),
          testId="lap"
        )
        RoundButton(
          label=(running ? "Stop" : "Start"),
          tint=some(running ? "-exact-system-red" : "-exact-system-green"),
          press=toggle,
          disabled=false,
          testId="start"
        )
```

A quiz: one tile an answer, told in place.

**Targets** Web, iOS, Android, macOS

```contract
use AnswerTile from "exact:content"

component Quiz:
  state picked = ""
  action pick(a: string):
    picked = a
  view:
    column gap=12 padding=16:
      for a in ["Mars", "Jupiter", "Venus"] key=a:
        AnswerTile(
          label=a,
          status=(picked == "" ? "idle" : a == "Jupiter" ? "correct" : a == picked ? "wrong" : "dimmed"),
          press=pick(a),
          testId=`answer-${a}`
        )
```
