# Recipe: stop a live feed when its reader closes

On the **web**, gate a resource with `when`. For a one-way feed,
[declare server-sent events](../../../../web/DATA.md#follow-a-declared-stream).
Closing the gate aborts the request and discards later events. Refresh
to reconnect after the stream ends (LLP 1016.000 D1–D3).

For a [trusted browser source](../../../../web/DATA.md#trusted-browser-sources)
that returns a `ReadableStream`, close the underlying connection in the
stream's `cancel()` method. Check that closing the gate releases the
connection and reopening it creates a new one. If the service uses
[single-use tickets](socket-ticket.md), request another ticket.

**iOS, Android, macOS and Linux** refuse `event_streams`. The Exact 2
`fetch` option `exactStream` cannot open a socket in an Exact 3 named
TypeScript source. WebSocket actors are planned for web, iOS and Android
(LLP 1209.001 D3).
