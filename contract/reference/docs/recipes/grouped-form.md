<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a grouped form

Build an entry or settings form in a grouped list, with Save disabled until the form is valid.

**Targets** iOS, Android, macOS

The form has a text field, a quantity, a switch and a date picker. The section's
footer says why Save is disabled.

```contract
routes nav:
  home "/"

component Profile:
  state name = ""
  state qty = "1"
  state reminders = true
  state birthday = ""
  state saved = false
  derive nameHint = name.trim() == "" ? "Enter your name to save." : ""
  action editName(v: string):
    name = v
  action editQty(v: string):
    qty = v
  action setReminders(on: bool):
    reminders = on
  action setBirthday(v: string):
    birthday = v
  action save:
    if nameHint == "":
      saved = true
  view:
    main navigationKey=`${top(nav).id}` testId="app" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`
          navigationScroll="form"
          position="absolute"
          inset=0
          display="flex"
          flex-direction="column"
          header display="flex" align-items="center" padding="8px 16px":
            text "Profile" role="heading" aria-level=1 flex=1
            button press=save buttonStyle="filled" disabled=(nameHint != "") testId="save":
              text "Save"
          list id="form" listStyle="inset-grouped" flex=1 min-height=0:
            section:
              row:
                input value=name
                  input=editName
                  submit=save
                  placeholder="Name"
                  aria-label="Name"
                  autocomplete="name"
                  autocapitalize="words"
                  testId="name"
                  flex=1
                  min-width=0
              footer:
                text nameHint testId="name-hint"
            section:
              row:
                text "Quantity"
                input type="number"
                  value=qty
                  input=editQty
                  min=1
                  max=99
                  step=1
                  inputmode="numeric"
                  aria-label="Quantity"
                  testId="qty"
              row:
                text "Reminders"
                input type="checkbox" switch
                  checked=reminders
                  change=setReminders
                  aria-label="Reminders"
                  testId="reminders"
              row:
                text "Birthday"
                input type="date"
                  value=birthday
                  change=setBirthday
                  aria-label="Birthday"
                  testId="birthday"
```

```contract-test
test "Save waits for a name, saying why; Enter saves":
  expect disabled "save"
  expect text "name-hint" == "Enter your name to save."
  type "name" "One"
  expect enabled "save"
  expect text "name-hint" == ""
  type "name" key "Enter"
  expect state saved == true
```

- Leave a field in a grouped row unsaid: iOS and macOS draw their own, as they do a switch, a
  date picker and a menu (`select` of `option "Metric" value="metric"`).
- Android draws the text fields but not the switch, date picker or `select` yet, although
  `exact check android` passes.
- On iOS and macOS, Quantity is an editable field without a stepper. To enforce
  the range, parse the text with `parseNumber` and check for a whole number from
  1 to 99. For plus and minus buttons, see `contract vocab stepper`.
- A `text` and a control in a row are a title and its accessory; any other is a flex row.
  Save is disabled until valid, the reason in the section's `footer`; red under a field is a
  refusal the data sent back ([after a write](after-a-write.md)), kept until a Save succeeds.
  `submit=save` makes Enter save (no `form`).
