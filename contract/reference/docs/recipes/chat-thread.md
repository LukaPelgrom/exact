<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a chat thread

Show a chat transcript that opens at its newest message, with a composer that stays above the keyboard.

**Targets** iOS, Android, macOS

```contract
routes nav:
  home "/"

type Message = {
  id: string,
  body: string,
  mine: bool,
}

type Reply = {
  error: string,
}

source loadThread() -> Message[]:
  url "https://chat.example/messages"

source sendMessage(body: string) -> Reply:
  url "https://chat.example/messages"
  method "POST"
  body json

component Chat:
  state draft = ""
  resource thread = loadThread() as shape Message[] else empty()
  mutation sent as shape Reply refreshes thread then toEnd
  derive lastId = match thread.at(-1) { case some(m) => m.id, case none => "" }
  action edit(v: string):
    draft = v
  action post:
    if draft.trim() != "" && !pending(sent):
      send sent = sendMessage(draft.trim())
      draft = ""
    focus("composer")
  action toEnd:
    scrollIntoView("transcript", lastId, block="end")
  view:
    main navigationKey=`${top(nav).id}` interactive-widget="resizes-content" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="transcript" position="absolute" inset=0:
          header:
            h2 "One"
          list id="transcript" listStyle="none" virtualized=true scroll-start="end" scrollFollowEnd=true flex=1 min-height=0:
            for m in thread key=m.id:
              row justify-content=(m.mine ? "flex-end" : "flex-start") padding="3px 12px":
                text m.body padding="8px 12px"
                  border-radius=18
                  max-width="75%"
                  white-space="pre-wrap"
                  overflow-wrap="break-word"
                  background-color=(m.mine ? "AccentColor" : "-exact-fill")
                  color=(m.mine ? "AccentColorText" : "-exact-label")
                  testId=`message-${m.id}`
          row align-items="flex-end"
            margin="6px 12px"
            padding="0 4px 0 12px"
            border-radius=20
            border="1px solid -exact-separator"
            textarea id="composer"
              value=draft
              input=edit
              rows=1
              field-sizing="content"
              max-height=140
              placeholder="Message"
              aria-label="Message"
              testId="composer"
              flex=1
              min-width=0
              padding="12px 0"
              border="none"
              background-color="transparent"
            button press=post
              disabled=(draft.trim() == "" || pending(sent))
              buttonStyle="filled"
              margin="4px 0"
              retainFocus=true
              aria-label="Send"
              testId="send"
              image "symbol:send"
```

Point both sources at your chat service. The GET returns an array of messages.
The POST sends `{"body":"…"}` and returns `{"error":""}`. The app then reads the
thread again.

```contract-test
answer fetch "https://chat.example/messages" method GET with 200 []
answer fetch "https://chat.example/messages" method POST with 200 { "error": "" }

test "a send lands":
  clock data
  type "composer" "Yes, at noon"
  answer fetch "https://chat.example/messages" method GET with 200 [{ "id": "1", "body": "Yes, at noon", "mine": true }]
  tap "send"
  clock data
  expect text "composer" == ""
  expect text "message-1" == "Yes, at noon"
```

- `interactive-widget` keeps the composer over the keyboard; Send keeps it up.
- A send scrolls to the end; `scrollFollowEnd` follows only from there.
- `pre-wrap` keeps line breaks; `break-word` breaks a URL. Yours: no name; groups name others'.
