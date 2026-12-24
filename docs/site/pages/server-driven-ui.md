# Build a server-driven screen

With server-driven UI, your server sends a screen as data and the app draws it. You can change the screen's text, order and buttons without publishing the app again. It suits a feed, a promotion or a dashboard. It does not suit a screen with links, images or text fields of its own: the format has none.

**It works on the web only, and it is a preview.** iOS, macOS and Android accept the element below in `exact check`, but an app built with `exact build` shows only its placeholder there. Linux refuses it. The [server-driven UI demo](sdui.md) also has iOS and Android apps, which are written by hand around the same library.

This guide builds a news page with a Save button and a note field. Start with three directories side by side. Use `exact/` for a clone of Exact, `newsroom/` for the page and `newsroom-server/` for the Rust server.

## Reserve a place for the screen

`remote-surface` marks where the server's screen goes. What you put inside it is the placeholder:

```contract
routes nav:
  home "/":
    section "/section/:section"
  notfound render=build

component Newsroom:
  action follow(to: string):
    nav = go(nav, to)
  view:
    view navigationKey=`${top(nav).id}` navigate=follow:
      main:
        column gap=16 padding=16:
          h1 "Newsroom"
          nav aria-label="Sections":
            row gap=16:
              link href=path("home"):
                text "Top"
              link href=path("section", "sport"):
                text "Sport"
          remote-surface testId="today-screen" aria-label="Today" width="100%" min-height=320:
            text "This screen needs a connection." testId="placeholder"
```

Save it as `app.contract`. An app with a `remote-surface` also publishes the client library, as eight files under `/sdui/`. An app without one publishes none of them.

Contract also has `source name() as remote X3RS`, which declares a screen's address. It does not fill a `remote-surface` yet. On the web, the page requests that address and reads the reply as JSON, which fails for a real screen, so leave it out.

## Draw the screen

A script of your own asks the server for the screen and draws it in the surface. Save this as `assets/surfaces.js`:

```js
import("exact-sdui/surface-host").then(({ mountRemoteSurface, observeSduiSurfaces }) => {
  const section = () => location.pathname.match(/^\/section\/([^/]+)/)?.[1] ?? "top";
  const screenUrl = () => `/screens/today?section=${section()}`;

  observeSduiSurfaces(document, [["today-screen", mountToday]]);

  function mountToday(host, entry) {
    let screen, shown;
    let loading = false;
    function showScreen(visible) {
      host.hidden = !visible;
      entry.surface.hidden = visible;
    }

    const options = {
      envelopeDigest: 1n,
      allowedActions: ["save_story"],
      islands: { ReadingNote: mountReadingNote },
      async onAction(name, digest, { headers, signal }) {
        const reply = await fetch(`/actions/${name}`, { method: "POST", headers, signal })
          .catch(() => null);
        if (reply?.ok) return reply;
        if (!signal.aborted) showScreen(false);
      },
    };

    entry.onRoute = refresh;
    entry.cleanup = () => screen?.cancel();
    return refresh();

    async function refresh() {
      if (!host.isConnected) entry.surface.after(host);
      if (loading) return;
      while (!entry.cancelled && shown !== screenUrl()) {
        shown = screenUrl();
        loading = true;
        try {
          if (screen) await screen.reload(shown);
          else screen = await mountRemoteSurface(host, shown, options);
          showScreen(true);
        } catch {
          showScreen(false);
        } finally {
          loading = false;
        }
      }
    }
  }

  function mountReadingNote(host) {
    const slot = document.createElement("div");
    slot.setAttribute("data-exact-island-slot", "");
    const note = document.createElement("textarea");
    note.setAttribute("aria-label", "Your note");
    host.append(slot, note);
  }
});
```

Name the script in `app.json`. It must be a local `.js` file with `defer`:

```json
{
  "app": { "id": "com.example.newsroom", "name": "Newsroom" },
  "host": { "web": { "head": [{ "script": { "src": "assets/surfaces.js", "defer": true } }] } }
}
```

- `observeSduiSurfaces` finds the surface by its `testId`, hides it and gives your function an empty element beside it.
- If a load fails or the server cannot answer a press, `showScreen(false)` brings the placeholder back. Following a link to another section tries again.
- Moving to another route can remove the drawn screen from the page. `entry.surface.after(host)` puts it back. The loop checks the address again after each reply in case the reader changed sections while waiting.
- The screen appears only when the whole reply has arrived, so a reader never sees half of one.

## Send the screen

In `newsroom-server/`, run `cp ../exact/rust-toolchain.toml .` so rustup selects the compiler that Exact uses. Save this as `Cargo.toml`. Both crates come from the clone.

```toml
[package]
name = "newsroom-server"
version = "0.1.0"
edition = "2021"

[dependencies]
exact-sdui-server = { path = "../exact/sdui/server" }
exact-sdui-wire = { path = "../exact/sdui/wire" }
```

Save this as `src/main.rs`. This small local server answers both sections with the same story and counts saves across all readers.

```rust
use exact_sdui_server::{PushHub, ScreenSession, ScreenTemplate, StyleSpec, TemplateError};
use exact_sdui_wire::ScalarValue;
use std::io::{BufRead, BufReader, Error, Write};
use std::net::{TcpListener, TcpStream};

const ENVELOPE: u64 = 1;

fn today() -> Result<ScreenSession, TemplateError> {
    let mut screen = ScreenTemplate::new("today", "Today", ENVELOPE);
    screen.column(StyleSpec::default(), |column| {
        column.text(StyleSpec::default(), "Rain clears by noon");
        column.slot_kpi("saved", StyleSpec::default(), "Saved", "0");
        column.button(StyleSpec::default(), "Save story", "save_story");
        column.island("ReadingNote", "note", None, |note| {
            note.text(StyleSpec::default(), "Notes stay on this device");
        });
    });
    Ok(ScreenSession::new(screen.compile(1)?))
}

fn main() -> std::io::Result<()> {
    let hub = PushHub::new();
    hub.attach_session("today", today().map_err(Error::other)?);
    let mut saved = 0;
    for stream in TcpListener::bind("127.0.0.1:8790")?.incoming() {
        if let Err(error) = stream.and_then(|stream| answer(&hub, &mut saved, stream)) {
            eprintln!("{error}");
        }
    }
    Ok(())
}

fn answer(hub: &PushHub, saved: &mut u32, mut stream: TcpStream) -> std::io::Result<()> {
    let head: Vec<String> = BufReader::new(&stream)
        .lines()
        .take_while(|line| line.as_ref().is_ok_and(|line| !line.is_empty()))
        .collect::<Result<_, _>>()?;
    let request = head.first().map_or("", String::as_str);
    let number = |name: &str| {
        head.iter().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name).then(|| value.parse().ok())?
        })
    };
    let reply = if request.starts_with("GET /screens/today") {
        hub.snapshot_stream_for_channel("today", None, None, None, None)
    } else if request.starts_with("POST /actions/save_story ") {
        *saved += 1;
        let value = ScalarValue::Str(saved.to_string());
        let (_, change) = hub
            .update_session("today", &[("saved", value)])
            .map_err(Error::other)?;
        hub.snapshot_stream_for_channel(
            "today",
            number("x-exact-push-epoch"),
            number("x-exact-skeleton-id"),
            number("x-exact-last-seq"),
            change.as_ref().map(|(_, bytes)| bytes.as_slice()),
        )
    } else {
        None
    };
    let Some((epoch, body)) = reply else {
        return write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.exact.x3rs+stream\r\nX-Exact-Push-Epoch: {epoch}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}
```

- A `ScreenTemplate` describes the screen. The names in `slot_kpi` and the other `slot_` methods mark values that can change later. To change anything else, compile the screen again.
- `attach_session` keeps the screen's current values in a channel. Everyone who loads the channel gets the same values, so give each person a channel of their own for a personal screen.
- `snapshot_stream_for_channel` sends only the change to a page that is one step behind, and the whole screen to any other. Pass it the three request headers and let it choose.

Choose styles by name. A `StyleSpec` can set a `surface` such as `card`, a `tone` such as `muted`, an `emphasis` such as `title`, and a `padding`, `gap` and `align`. An unknown name is a `TemplateError` with a suggested fix.

## Run the page locally

The script asks the page's own server for `/screens/today` and `/actions/save_story`. To try it locally, save this as `newsroom/serve.mjs`. It serves the built page and forwards those requests to Rust.

```js
import { createServer, request } from "node:http";
import { serveStatic } from "../exact/web/serve/serve.mjs";

createServer((req, res) => {
  if (!/^\/(screens|actions)\//.test(req.url)) return serveStatic("dist", req, res);
  const api = request({
    host: "127.0.0.1", port: 8790, path: req.url, method: req.method, headers: req.headers
  }, reply => {
    res.writeHead(reply.statusCode, reply.headers);
    reply.pipe(res);
  });
  api.on("error", () => res.writeHead(503).end());
  req.pipe(api);
}).listen(8791, "127.0.0.1");
```

Run `cargo run` in `newsroom-server/`. In another terminal, run these commands in `newsroom/` with Node.js 24.

```sh
exact --static-web build . --out dist
node serve.mjs
```

Open `http://127.0.0.1:8791/`, type a note and press **Save story**. The count goes up by one. Follow **Sport** and check that the note stays in the field. Stop the Rust server and reload the page to see the placeholder.

## Handle a button

A button names an action. To send the current section along with it, add `?section=${section()}` to the action URL in the script.

The page sends an action only when both of these hold:

- Its name is in `allowedActions`.
- `envelopeDigest` matches the number the server gave `ScreenTemplate::new`. The number says that the page and the server agree on what the app can draw. Change it on both sides when you add or rename a component. In a real app, send it to the page as a string and convert it with `BigInt`, because a JavaScript number cannot hold every value.

While an action runs, its button is disabled and other presses in the screen are dropped.

Each action request has an `Idempotency-Key`. Every new mount starts again at `x3-act-1`, including a reload or a second tab. If you use the key to ignore a repeat, pair it with an identifier unique to that mount.

## Put your own component in the screen

An island is a component that the page ships and the server places by name. On the web it is a JavaScript function, such as `mountReadingNote` in the script. It receives an element to fill and the slot name (`"note"` here). Text that the server puts inside the island goes into the element marked `data-exact-island-slot`.

What a reader types survives an action and a new version of the screen while the surface stays mounted and both the component name and slot name stay the same. Reloading the page clears the note.

A page can be older than the server. Pass a node as the third argument of `island` to show it to a page that does not have the component. Without one, the space is empty.

## Limits

| | A screen | A widget |
| --- | --- | --- |
| One reply | 2 MiB | 256 KiB |
| One frame of it | 1 MiB | 128 KiB |
| Elements | 4,096 | 512 |
| Nesting | 32 | 16 |
| Values changed at once | 64 | |
| An event sent to the page | | 4,096 bytes |

The page refuses a reply that is cut short, too large or made for another version of the format, and draws nothing from it. The screen loader tries to decode the body even on an HTTP error, so an HTML error page can produce a format error.

The format has one version and no promise that the next release can read it. Build the server and the site from the same checkout, and deploy them together.

## What a server can do to the page

A server can set text, pick from the named styles, place the islands you registered and offer the actions you allowed. The format has no field for code, CSS, HTML, links or image addresses.

Nothing is signed. The page trusts whatever answers at that address, so serve it over HTTPS. The list of allowed actions protects the page, not the server: check who is asking on every action.

The build writes a content security policy for each page to `sdui-csp.json`. Your web server has to send it as a header.

## Widgets and web artifacts

`widget-surface` draws a widget: values, formulas, tables and charts that the page calculates with no JavaScript of yours, such as a mortgage calculator. Draw one with `mountWidgetSurface` from the same library.

A web artifact is a page of HTML on another origin, in a sandboxed frame. Run the [server-driven UI demo](sdui.md) to see both.
