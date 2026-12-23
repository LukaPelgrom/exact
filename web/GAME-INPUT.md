<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Retrying game inputs

To retry a refused input, give the send a string ID such as `sendGameMessage("world", "edit", patch, revision.toString())`. Keep the value in app state. The canvas’s `message=` action receives these JSON messages for tagged sends.

- `{"type":"inputBlocked","topic":"edit","requestId":"3","limit":"messages"}` identifies a send that would exceed 64 outstanding messages. The limit is `"bytes"` when the outstanding payloads would exceed 65,536 bytes.
- `{"type":"inputReady"}` arrives once when the worker frees space. Retry the values you retained. A large send can still block again. A closed canvas cannot wake its replacement.
- `{"type":"inputRefused","topic":"edit","requestId":"3"}` accompanies a non-capacity error. Check the canvas error before sending a corrected value.

The host never replays messages automatically. A preview can retain just the newest revision per file. A command log can keep each refused command in order. Three-argument sends keep the ordinary canvas error path.

## Waiting for acceptance

Set `"input_outcomes": true` on a surface in `app.json`, for example
`{"web_worlds":{"world":{"dir":"preview","input_outcomes":true}}}`.
Give each attempt a distinct fourth argument. While the mount stays live, each
tagged send produces one of `inputAccepted`, `inputBlocked` or `inputRefused`.
A mounted canvas still waiting for its handle reports `inputRefused` and the
usual world status. With no canvas, only the world status is available.
Closing or replacing the canvas drops outstanding notifications.

For example, on `{"type":"inputAccepted","topic":"edit","requestId":"3"}`,
remove row 3 from your queue and send the next row. On `inputBlocked`, retain
the row and retry it after `inputReady` with a fresh ID. On `inputRefused`,
check readiness or correct the input before retrying.

The generated embed resolves `send` when the worker queues the input. A tick,
a rendered frame and free capacity can all come later. Custom mounts must
return a promise that resolves only on acceptance and rejects on refusal.
Returning synchronously signals immediate acceptance. Without the option,
successful sends stay silent.

## Example: retry when the game catches up

This counter sends one input for each press and shows what happened to it. It
needs `"input_outcomes": true` on the surface. The button stays disabled until
the send settles and while the game's queue is full. When the game has room,
the app sends the input again with a new ID.

```contract
type Delta = { amount: number }

component App:
  state attempt = 0
  state busy = false
  state retry = false
  state status = "Ready"
  state errorText = ""

  action add:
    let next = attempt + 1
    attempt = next
    busy = true
    errorText = ""
    status = "Sending"
    sendGameMessage("world", "add", Delta(amount=5), next.toString())
  action heard(message: string):
    if message.startsWith("{\"type\":\"inputAccepted\""):
      busy = false
      status = "Sent"
    elif message.startsWith("{\"type\":\"inputRefused\""):
      busy = false
      status = "Not sent"
    elif message.startsWith("{\"type\":\"inputBlocked\""):
      retry = true
      status = "Waiting for the game"
    elif message == "{\"type\":\"inputReady\"}" && retry:
      let next = attempt + 1
      retry = false
      attempt = next
      status = "Sending"
      sendGameMessage("world", "add", Delta(amount=5), next.toString())
  action problem(value: string):
    errorText = value

  view:
    column:
      button "Add 5" press=add disabled=busy
      canvas surface=world() message=heard error=problem width=320 height=180 aria-label="Counter"
      text status
      text errorText
```

`message` is the JSON text of one notification. The host writes `type` first.
The game's own events start with `topic`, and their `payload` can contain a
`type` of its own. Check the start of the message to tell them apart.
`error=` receives canvas errors such as the reason behind an `inputRefused`.
This example keeps one input at a time. To keep several, hold the rows in a
list and remove a row when `inputAccepted` names its ID.
