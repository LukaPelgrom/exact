# Recipe: a tip that teaches a control

Declare a tip that names a control's use and says when its lesson is done.

**Targets** iOS, Android, macOS

No Exact 3 host shows a tip yet. `exact check` checks the attributes for iOS, Android and
macOS, and the app runs without the tips. The web and Linux refuse them. Put anything the
person needs in the screen itself.

```contract
routes nav:
  stations "/"

component App:
  state filtered = false
  state saved = 0
  action filter:
    filtered = !filtered
  action save:
    saved = saved + 1
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0:
          header padding="8px 16px":
            text "Stations" role="heading" aria-level=1
            button id="filter-tip" press=filter aria-label="Filter" tip="Filter stations" tipMessage="Show only the stations near you." tipImage="symbol:filter" tipDone=filtered testId="filter":
              image "symbol:filter"
          column padding=16 gap=12 align-items="flex-start":
            button id="save-tip" press=save tip="Save a station" tipDone=(saved > 0) testId="save":
              text "Save"
```

- **`tip` is the title, and the element's `id` names it.** Give each tipped element an `id`
  that stays the same across versions; the build refuses a `tip` without one. `tipMessage` is
  the line under the title and `tipImage` a symbol beside it (`symbol:<role>` or
  `symbol:sf/<name>`). Write the words with `t()` to translate them, as any other text.
- **`tipDone` is the lesson done.** Here pressing Filter is what its tip teaches, so the
  pressed state is its `tipDone`.
- Bind `tip` to `""` until it should be offered at all: an empty title is no tip.
