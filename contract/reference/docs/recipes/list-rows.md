<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: list rows: search, swipe, filter and long-press

Build a searchable list whose rows open a detail screen and swipe to delete, then add a long-press menu.

The list sits under a large title and the bar's search. Each row is a `link` to its
detail screen, and a swipe deletes it.

**Targets** iOS, Android, macOS

```contract
routes nav:
  home "/":
    note "/note/:id"

type Note = {
  id: string,
  title: string,
}

component Notes:
  state query = ""
  state notes = [Note(id="1", title="Groceries"), Note(id="2", title="Ideas")]
  derive shown = notes.filter(n => n.title.toLowerCase().includes(query.trim().toLowerCase()))
  action follow(url: string):
    nav = go(nav, url)
  action search(v: string):
    query = v
  action remove(id: string):
    notes = notes.filter(n => n.id != id)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow testId="app" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationScroll="notes-list" position="absolute" inset=0:
            header display="flex" flex-wrap="wrap" align-items="center" gap=8 padding="8px 16px":
              text "Notes" role="heading" aria-level=1 flex=1
              input type="search"
                value=query
                input=search
                placeholder="Search"
                aria-label="Search notes"
                testId="search"
                width="100%"
            list id="notes-list" listStyle="inset-grouped" flex=1 min-height=0:
              section:
                for n in shown key=n.id:
                  link href=path("note", n.id) delete=remove(n.id) testId=`note-${n.id}`:
                    text n.title
                    image "symbol:forward-chevron"
        if e.name == "note":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            header padding="8px 16px":
              text "Note" role="heading" aria-level=2
            for n in notes.filter(x => x.id == e.params.id) key=n.id:
              text n.title padding=16 testId="detail-title"
```

```contract-test
test "search, open a note, swipe to delete":
  type "search" "gro"
  expect tree missing "note-2"
  type "search" ""
  tap "note-1"
  clock settle
  expect text "detail-title" == "Groceries"
  back
  clock settle
  tap "note-2-delete"
  expect tree missing "note-2"
```

- `delete=` on a row is its swipe to delete; `disabled` keeps the row from
  deleting. A test taps `"<row testId>-delete"`; other actions: `contract vocab swipe`.
- The swipe deletes without asking (as Mail); a detail screen's Delete asks first
  (`contract vocab confirm`).
- On iOS the search field stays visible while the list scrolls. Querying a server:
  `contract vocab search`.
- A filter: a `row role="radiogroup"` of `button role="radio"`
  ([a remembered setting](persisted-setting.md)): a segmented control on iOS and macOS,
  unless you paint them.
- The list runs under the bar and under a row of only controls pinned beside it (a
  composer), blurred as iOS does. A caption or a filled row there stops the rows in a hard
  line (`lower-list-beside-fixed`): put it in a section's `header` or `footer`.

## Add a long-press menu

One menu serves every row. The row notes which one was pressed (`aim`), and each item
acts on `aimed` and hides the menu.

**Targets** Web, Android, macOS

```contract
type Note = {
  id: string,
  title: string,
}

component Notes:
  state notes = [Note(id="1", title="Groceries"), Note(id="2", title="Ideas")]
  state aimed = ""
  action aim(id: string):
    aimed = id
  action remove(id: string):
    notes = notes.filter(n => n.id != id)
  view:
    column:
      list listStyle="inset-grouped":
        section:
          for n in notes key=n.id:
            row contextmenu=aim(n.id) contextPopover="menu" testId=`note-${n.id}`:
              text n.title
      column id="menu" popover="auto" role="menu":
        button press=remove(aimed) destructive=true popovertarget="menu" popovertargetaction="hide" testId="menu-delete":
          image "symbol:delete"
          text "Delete"
```

```contract-test
test "delete from the long-press menu":
  tap "note-1" contextmenu
  tap "menu-delete"
  expect tree missing "note-1"
```
