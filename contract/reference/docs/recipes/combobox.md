<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a combobox

Filter a list of options as the person types, and choose one with the keyboard or a tap while the field keeps focus.

**Targets** Web, Android

```contract
component Combobox:
  state query = ""
  state open = false
  state chosen = 0
  state picked = ""
  derive hits = ["Apricot", "Apple", "Pear", "Plum"].filter(name => name.toLowerCase().includes(query.toLowerCase()))
  action edit(value: string):
    query = value
    chosen = 0
    open = true
  action began:
    open = true
  action ended:
    open = false
  action choose(name: string):
    picked = name
    query = name
    open = false
    chosen = 0
  action searchKey(k: string, e: KeyboardEvent):
    if !e.isComposing:
      if hits.length > 0 && (k == "ArrowDown" || k == "ArrowUp" || k == "Home" || k == "End"):
        preventDefault()
        let next = k == "Home" ? 0 : k == "End" ? hits.length - 1 : k == "ArrowDown" ? min(chosen + 1, hits.length - 1) : max(chosen - 1, 0)
        chosen = next
        open = true
        match hits.at(next):
          some(name):
            scrollIntoView(`option-${name}`, block="nearest")
          none:
            chosen = 0
      elif k == "Enter" && open:
        match hits.at(chosen):
          some(name):
            preventDefault()
            choose(name)
          none:
            chosen = 0
      elif k == "Escape":
        preventDefault()
        open = false
        chosen = 0
  view:
    column:
      input id="query"
        testId="query"
        role="combobox"
        aria-label="Fruit"
        value=query
        input=edit
        keydown=searchKey
        focus=began
        blur=ended
        aria-expanded=(open && hits.length > 0)
        aria-controls="options"
        aria-activedescendant=(open ? (match hits.at(chosen) { case some(name) => `option-${name}`, case none => "" }) : "")
      if open && hits.length > 0:
        scroll max-height="50vh":
          column id="options" role="listbox" aria-label="Fruit" testId="options":
            for name, i in hits key=name:
              button id=`option-${name}` testId=`option-${name}` role="option" aria-selected=(i == chosen) tabindex=-1 retainFocus=true press=choose(name):
                text name
      text picked testId="picked"
      button "Continue"
```

```contract-test
test "filter, choose and close":
  type "query" "ap"
  expect tree has "option-Apple"
  expect tree missing "option-Plum"
  tap "option-Apple"
  expect text "picked" == "Apple"
  expect tree missing "options"
  type "query" "pl"
  expect tree has "option-Plum"
```

- Options use `tabindex=-1`; on the web, `retainFocus=true` keeps focus in the field after a click. Tab leaves; blur closes the list.
- `aria-controls` names the listbox; `aria-activedescendant` names the active option, or is empty for none. Only the web exposes it.
- The listbox mounts only while open and the active option's id is computed. On the web, set `"web_mounted_references": true` in `app.json` so both references resolve after mount.
- Use `next` after assigning state: actions read old state.
