<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: after a write

Save a form to a server, keep the draft when the save is refused, and clear it only when the reply accepts it.

**Targets** Web, iOS, Android, macOS, Linux

Clear fields and close forms only on `ok: true`. On refusal, keep the draft and
show its reason.

```contract
type Tag = {
  name: string,
}

type Reply = {
  ok: bool,
  error: string,
}

source loadTags() -> Tag[]:
  url "https://tags.example/tags"

source addTag(name: string) -> Reply:
  url "https://tags.example/tags"
  method "POST"
  body json

component App:
  state draft = ""
  resource tags = loadTags() as shape Tag[] else empty()
  mutation added as shape Reply refreshes tags then afterAdd
  derive addError = match added { case some(r) => r.error, case none => "" }
  derive shownError = pending(added) ? "" : failed(added) ? "Couldn't save the tag. Try again." : addError
  action edit(v: string):
    draft = v
  action add:
    if draft.trim() != "" && !pending(added):
      send added = addTag(draft.trim())
  action afterAdd:
    if match added { case some(r) => r.ok, case none => false }:
      draft = ""
  view:
    column:
      input value=draft
        input=edit
        submit=add
        disabled=pending(added)
        placeholder="New tag"
        aria-label="New tag"
        testId="draft"
      button press=add disabled=(draft.trim() == "" || pending(added)) testId="add":
        text "Add"
      if shownError != "":
        text shownError testId="add-error"
      for t in tags key=t.name:
        text t.name
```

Point both sources at your tag service. The GET returns an array such as
`[{"name":"Work"}]`. The POST sends `{"name":"Home"}`. On success the service
returns `{"ok":true,"error":""}`. For a duplicate, return HTTP 200 with
`{"ok":false,"error":"Work is taken. Try another name."}` so the form can
display the reason.

A shaped reply refreshes the list and runs `afterAdd`. Only an accepted tag
clears the draft. A transport failure sets `failed(added)` and leaves the draft
available to retry. The pending guard covers both Enter and the Add button. If
a successful write closes a form, check that its route is still open first.
See [a navigation stack](navigation-stack.md).

## Wait for a live read

For an observed list, keep the existing subscription. A successful write
can arrive before or after the observation. `current(page)` checks the
request arguments. To tell which writes the rows include, advance a counter
in the same transaction as the rename and return the committed revision.
Read the counter and rows together in each snapshot.

In the [Words example](../../../../docs/site/pages/platforms/macos.md#keep-a-rename-visible-until-the-live-query-catches-up),
the mutation returns the revision as a number. Each edit increments
`edits`. Save copies that number to `sent` and allows one write at a time.

```text
  derive committed = match saved { case some(r) => r, case none => 0 }
  derive caughtUp = current(page) && page.revision >= committed
  derive dirty = edits != sent || failed(saved)
  derive shown = dirty || pending(saved) || !caughtUp ? draft : observed
```

| Starting at revision 40 | When to show the observed name |
| --- | --- |
| Save returns 41 first | Keep the draft until a snapshot reaches 41. |
| Snapshot 41 arrives first | Keep the draft until Save returns 41. |
| A `latest-value` stream skips to 42 | Use 42 once Save returns 41. Waiting for equality could leave the draft on screen forever. |
| The write fails | Keep the draft, show the error and offer a retry. |
| Another edit starts during Save | Keep the newer draft even when the earlier write and observation both arrive. |

## Write to a collection

A collection write is a statement in an action. Check
[which hosts support collections](../../../../docs/site/pages/data.md#check-which-hosts-run-it)
before you use one.

| Collection write | Statement in an action |
| --- | --- |
| Insert with a generated key | `write collectionName.add(Shape(…))` with the key omitted. |
| Store a complete row | `write collectionName.put(Shape(…))` with every field supplied. |
| Change fields of a row | `write collectionName.set(key, field=value)` with the row's string key and each field that changes. An absent row is refused. |
| Remove a row | `write collectionName.remove(key)` with the row's string key. |
| Observe a write | Bind a distinct result name with `write result = …`. Read `pending(result)`, `failed(result)` or `failure(result)` in the component. |

A collection write reads state from the start of its turn and captures the
value when the action reaches it. Several writes in one action form one edit
and settle together. Split an action into separate turns if a path would write
more than eight points. Show a named write's failure and keep the draft
available for the next attempt. `pending(result)` stays true until the edit
settles.
