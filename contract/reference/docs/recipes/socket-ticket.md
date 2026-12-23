<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a WebSocket with a single-use ticket

Choose a live-data transport for Exact 3, and open a WebSocket with a single-use ticket from a trusted browser source.

Exact 3 has no built-in ticket-to-WebSocket flow. The Exact 2
`fetch(url, { exactStream })` example and its reconnect fixture do not
ship with Exact 3. A `net.websocket` grant describes allowed destinations.
It cannot add a socket client to an app source.

## Choose a transport

- **Web, server to app.** For a one-way feed, use a declared HTTP GET
  with [`event_streams`](../../../../web/DATA.md#follow-a-declared-stream).
  It reads server-sent events. Refresh explicitly
  to reconnect. A WebSocket endpoint needs a different client.
- **Web, two-way.** The default `app.ts` build refuses `fetch` and
  `WebSocket`. A [trusted browser source](../../../../web/DATA.md#trusted-browser-sources)
  can use the browser's APIs with the page's full privileges. Opt in with
  `"modules": ["app-sources"]` in `app.json`. Return a `ReadableStream`
  from an ordinary read and close the socket when the reader cancels.
- **iOS, Android, macOS and Linux.** Named TypeScript sources have no
  built-in WebSocket client. These hosts also refuse `event_streams`.
  Use declared HTTP requests if the service supports them.

## Use a ticket in a trusted browser source

Request a short-lived ticket from your authenticated HTTPS endpoint.
Keep the ticket inside the source. Use it once to open the WSS connection
and request a fresh one for every reconnect. If the read has been
cancelled while the request was pending, discard the reply.

Bind the ticket to the authenticated user and the intended socket.
Have the server consume it atomically before upgrading. If the service
takes a `?ticket=` query, redact it from logs. Keep access tokens out of
URLs, protocol names and Contract answers. A server echoes the chosen
protocol name.

Test the browser integration against your service. Check that a second
upgrade with the same ticket fails and a reconnect gets a fresh ticket.
