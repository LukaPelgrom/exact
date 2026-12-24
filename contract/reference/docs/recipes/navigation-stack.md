<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a navigation stack

Build an app with a list, a detail screen, a sheet that adds an item and an alert that asks before a delete.

**Targets** Web, iOS, Android, macOS

Keyed screens go directly in the app's first element (navigation root) or its linked tabpanels.

A `header` with one heading becomes the route's bar when it comes first
(large at `aria-level=1`, inline at 2). A `head` can precede it. Its document
title can differ from the bar heading. `navigationBack="close"` names a control's `id`, not its action:
`button id="close" press=back`. A missing literal id warns
(`lower-navigation-back-id`); a control only on another route cannot handle Back.

<!-- check: app -->
```contract
routes nav:
  notes "/":
    note "/note/:id"
    add "/add"
  notfound render=build

type Note = {
  id: string,
  title: string,
}

type Reply = {
  ok: bool,
  error: string,
}

source loadNotes() -> Note[]:
  url "https://notes.example/notes"

source addNote(title: string) -> Reply:
  url "https://notes.example/notes"
  method "POST"
  body json

source removeNote(id: string) -> Reply:
  url "https://notes.example/notes/{id}"
  method "DELETE"

component App:
  state draft = ""
  resource lib = loadNotes() as shape Note[] else empty()
  mutation added as shape Reply refreshes lib then afterSave
  mutation removed as shape Reply refreshes lib
  derive saveError = match added { case some(r) => r.error, case none => "" }

  action openAdd:
    nav = push(nav, "/add")
  action back:
    nav = back(nav)
  action follow(url: string):
    nav = go(nav, url)
  action edit(v: string):
    draft = v
  action save:
    if draft.trim() != "" && !pending(added):
      send added = addNote(draft.trim())
  action afterSave:
    if saveError == "" && top(nav).name == "add":
      draft = ""
      nav = back(nav)
  action askRemove:
    showModal("remove")
  action remove:
    send removed = removeNote(top(nav).params.id)
    nav = back(nav)

  view:
    main navigationKey=`${top(nav).id}` navigationBack="close" navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "notes":
          // the list
        if e.name == "note":
          // the detail
        if e.name == "add":
          // the sheet
        if e.name == "notfound":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            header padding="8px 16px":
              text "Page not found" role="heading" aria-level=1
            link "Go to Notes" href=path("notes") padding=16 testId="not-found-home"
      dialog id="remove" role="alertdialog" aria-label="Delete Note?":
        text "This can't be undone."
        button press=remove destructive=true commandfor="remove" command="close" testId="remove-confirm":
          text "Delete"
        button commandfor="remove" command="close":
          text "Cancel"
```

Point the sources at your notes service. The GET returns an array such as
`[{"id":"1","title":"Milk"}]`, and each write returns `{"ok":true,"error":""}`.

The list: a row that only navigates is a `link` (`href=path(…)`, not a template) that `follow` pushes.

<!-- check: route notes -->
```contract
column navigationKey=`${e.id}` navigationScroll="notes-list" position="absolute" inset=0:
  header display="flex" align-items="center":
    text "Notes" role="heading" aria-level=1 flex=1
    button press=openAdd aria-label="Add Note" testId="add-note":
      image "symbol:add"
  list id="notes-list" listStyle="inset-grouped" flex=1 min-height=0:
    section:
      for n in lib key=n.id:
        link href=path("note", n.id) testId=`note-${n.id}`:
          text n.title
          image "symbol:forward-chevron"
```

<!-- check: route note -->
```contract
column navigationKey=`${e.id}` navigationScroll="note-list" position="absolute" inset=0:
  header display="flex" align-items="center":
    text "Note" role="heading" aria-level=2
  list id="note-list" listStyle="inset-grouped" flex=1 min-height=0:
    for n in lib.filter(x => x.id == e.params.id) key=n.id:
      section:
        text n.title testId="detail-title"
        button press=askRemove destructive=true testId="delete-note":
          text "Delete Note"
```

The sheet: `navigationPresentation="modal"`; its Cancel's `id` is the root's `navigationBack`,
which a swipe down presses. On the web it is a dialog with the same header row.

<!-- check: route add -->
```contract
column navigationKey=`${e.id}` navigationPresentation="modal" navigationScroll="add-form" position="absolute" inset=0:
  header display="flex" align-items="center" justify-content="space-between":
    button id="close" press=back aria-label="Cancel":
      image "symbol:close"
    text "New Note" role="heading"
    button press=save buttonStyle="bordered-prominent" aria-label="Save" testId="add-save":
      image "symbol:checkmark"
  list id="add-form" listStyle="inset-grouped" flex=1 min-height=0:
    section:
      row:
        input value=draft
          input=edit
          submit=save
          placeholder="Title"
          aria-label="Title"
          flex=1
          min-width=0
          testId="add-title"
```

```contract-test
answer fetch "https://notes.example/notes" method GET with 200 []
answer fetch "https://notes.example/notes" method POST with 200 { "ok": true, "error": "" }
answer fetch "https://notes.example/notes/1" method DELETE with 200 { "ok": true, "error": "" }

test "add, open, delete after asking":
  clock data
  tap "add-note"
  clock settle
  type "add-title" "Milk"
  answer fetch "https://notes.example/notes" method GET with 200 [{ "id": "1", "title": "Milk" }]
  tap "add-save"
  clock data
  clock settle
  tap "note-1"
  clock settle
  expect text "detail-title" == "Milk"
  tap "delete-note"
  clock settle
  answer fetch "https://notes.example/notes" method GET with 200 []
  tap "remove-confirm"
  clock data
  expect state lib == []
```

- An alert's `aria-label` is its title. Escape/Back chooses Cancel; only `closedby="any"`
  dismisses outside. Another modal is a sheet, closed on ok ([after a write](after-a-write.md)).
- Routes stay mounted: unique `testId`s. `clock settle` after a push, sheet or alert;
  `clock data` before reading a save.
- A run (a workout, a quiz) has one exit that ends it or asks; no Back leaves it running.
- An unmatched location offers home (`notfound`, which the web needs to build a page for
  an unknown URL); a missing detail says so.
- To jump to an element, call `scrollIntoView("tags")` in an action.

## Inline titles and menus on iOS

Use `h2 "Notes" text-align="start"` in a route header to put the title after
the leading buttons. Both `start` and `left` use the bar’s leading edge, which
is on the right in a right-to-left layout. A second line of text supplies the
subtitle. Leave off `text-align` for a centered title. A level-one heading
stays large.

A button in the header can open a menu directly under the route. A button
in the page can open a menu beside it, even without a navigation stack.
Give each menu a unique ID and `popover="auto" role="menu"`. Set the opener's
`popovertarget` to that ID. Each action button needs the same target,
`popovertargetaction="hide"` and a press handler. Put a symbol image before
the action title, a second line of text after it and an `hr` between sections.
UIKit reads the visible title and subtitle unless you give the action an
`aria-label` or name it with `aria-labelledby`.

## A screen open twice

A screen as a component, `component Finder(entry: Entry):` used as `Finder(entry=e)`, has
`state` per entry, gone when it pops. In this loop, resources, mutations and tasks belong
to the root.
