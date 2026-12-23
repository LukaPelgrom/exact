<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: columns that wrap on a phone

Lay out columns side by side on a wide window and stack them on a phone, with items that wrap at a minimum width.

The columns are flex items that wrap at a minimum width, as in CSS. The title and
button restack the same way at the largest text size.

**Targets** Web, iOS, Android, macOS

```contract
type Task = {
  id: string,
  title: string,
  column: string,
}

component Board:
  state tasks = [Task(id="1", title="Write the brief", column="todo"), Task(id="2", title="Review the plan", column="doing")]
  action add():
    tasks = tasks.concat([Task(id=`${tasks.length + 1}`, title="New", column="todo")])
  view:
    scroll height="100%":
      row flex-wrap="wrap" align-items="center" gap=8 padding=16:
        text "Sprint 12" role="heading" flex="1 1 12rem"
        button press=add() buttonStyle="bordered" testId="add-task":
          text "Add task"
      row flex-wrap="wrap" align-items="flex-start" gap=16 padding=16:
        for col in ["todo", "doing", "done"] key=col:
          column flex="1 1 280px" min-width=0 gap=8 testId=`column-${col}`:
            text (col == "todo" ? "To Do" : col == "doing" ? "Doing" : "Done") role="heading"
              aria-level=3
            for c in tasks.filter(x => x.column == col) key=c.id:
              text c.title padding-top=6 padding-bottom=6 testId=`task-${c.id}`
```

```contract-test
test "three columns sit side by side on a wide window":
  size 1000x700
  expect layout "column-done" left == 672

test "they stack on a phone":
  size 390x844
  expect layout "column-done" left == 16

test "adding two tasks gives each one its own row":
  tap "add-task"
  tap "add-task"
  expect tree has "task-3"
  expect tree has "task-4"
```

- `flex="1 1 280px"`: as many 280-point columns as fit share the width; a phone
  shows one per line. Else read `exactViewport`'s `width`.
- A list beside its detail when wide: the [list and detail starter](../patterns/list-detail/app.contract) (`contract vocab list-detail`).
  iOS and Linux refuse it as written.
- Sideways on a phone: a `scroll overflow-x="scroll"` of fixed-width columns, never
  squeezed ones.
- `flex="1 1 12rem"`: a `rem` basis grows with the text size, so at the largest the
  button wraps under the title.

## Paging columns

For paging on iOS, Android and Linux, group cards into rows and put `reachend=` on a
`list virtualized=true` with one direct keyed `for`. See the
[long list recipe](long-lists.md). A plain scroller has no collection edges.
Use `scroll=` on it to read offsets.

The web and macOS deliver `intersect`. The other hosts refuse it. Put one marker after the columns, inside
their scroller. The bottom margin below starts the next page when the marker
comes within 800 pixels of the visible area.

**Targets** Web, macOS

```contract
component Feed:
  state cards = [0, 1, 2]
  action loadMore(entry: IntersectionObserverEntry):
    if entry.isIntersecting && cards.length < 12:
      let next = cards.length
      cards = cards.concat([next, next + 1, next + 2])
  view:
    scroll height="100%":
      row align-items="flex-start" gap=16:
        for col in [0, 1, 2] key=col:
          column flex=1 min-width=0 gap=8:
            for card in cards.filter(n => n % 3 == col) key=card:
              text `Card ${card + 1}` padding=16 testId=`card-${card}`
      if cards.length < 12:
        for boundary in [cards.length] key=boundary:
          view intersect=loadMore intersect-margin="0px 0px 800px 0px"
            height=1 testId="load-more"
```

Both hosts report the marker's initial visibility and each entry and exit.
Ignore exits. Remount the keyed marker after appending to fill a short page.
Remove it at the end. A server feed also skips while a request is pending
and rekeys only after appending its answer.
