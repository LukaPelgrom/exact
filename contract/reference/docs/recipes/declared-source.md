<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a request declared in Contract

Read JSON from one endpoint, or run a GraphQL query, by declaring the request in `app.contract` with no TypeScript.

**Targets** Web, iOS, Android, macOS, Linux

JSON from one endpoint needs no data module: declare the request as a `source` in
`app.contract`. With no `app.ts`, the native build links no JavaScript engine.

```contract
type Current = {
  temperature_2m: number,
  is_day: number?,
}

source weather(latitude: number, longitude: number) -> Current:
  url "https://api.open-meteo.com/v1/forecast?latitude={latitude}&longitude={longitude}&current=temperature_2m"
  pointer "/current"

component Now:
  resource now = weather(52.52, 13.41) as shape Current
  action again:
    refresh now
  view:
    column padding=20 gap=8:
      if failed(now):
        text "The forecast couldn't be reached." testId="error"
        button press=again testId="retry":
          text "Try Again"
      elif pending(now):
        progress aria-label="Loading" testId="loading"
      text `${round(now.temperature_2m)}°` testId="temp"
```

- **`{param}`** is the argument as text, percent-encoded: `"a b & c"` goes as
  `a%20b%20%26%20c`. In the URL or a header it is a `string`, `number` or `bool`.
- **The origin is the grant.** An absolute URL names its HTTP(S) origin before the first `{…}`. For an API served alongside the web app, pair `origin serving` with a root-relative URL such as `url "/api/items/{id}"`. The same publication uses the host and port that served it. Browser requests refuse redirects, and omit credentials unless they go to the account origin of [web sign-in](../../../../docs/site/pages/sign-in.md). On a host without a serving origin, declare an absolute URL.
- **The answer** is the JSON at `pointer` (`/data/items/0`), read field by field: other
  fields are left out, an absent `option` is `none`, anything else missing is `shape`.
  Rename in a `derive`.
- **Android** does not draw the `progress` spinner yet. Show a line of text beside it if the
  app ships there.
- **A failure** can be `offline`, `timeout` or `refused`. Only successful replies use `pointer`.

## Read a refusal code

If your server returns `{"status":"error","error":"not_available"}` on HTTP 409,
add `refusal "error"` to the source. Both `failure(x).code` and `failure(x).reason`
then read `"not_available"`. Set the line on an `api` to share it. A source can
override it with another field or clear it with `refusal none`. Clear the
default on event streams because they never read an error body. Omit
`refusal` on `remote X3RS` sources, which stream binary frames.

A nonempty top-level string `reason` always wins, even when `error` holds a
message. Exact ignores nested values, empty strings and other JSON types.
If neither field supplies a code, `code` is `"error"` and `reason` is `""`.

## GraphQL through your backend

Replace `https://api.example.com/graphql` with your backend's endpoint.
The backend keeps the provider token and adds the `Authorization` header
when it sends the query upstream. Allow only the query and repositories
the caller may read. The app needs no account or secret grant for this
public lookup.

```contract
type Repo = {
  name: string,
}

source repo(owner: string, name: string) -> Repo:
  url "https://api.example.com/graphql"
  graphql "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { name } }"
  pointer "/data/repository"

component App:
  resource r = repo("example", "project") as shape Repo else empty()
  view:
    text r.name testId="repo"
```

A nonempty `errors` list in an HTTP 2xx reply fails the read or write even if
the reply includes `data`. The first error supplies the message. In `case some(f)`
of `match failure(r)`, both `f.reason` and `f.code` take the first nonempty string
from that error's `extensions.code` and `extensions.errorCode`, in that order.
If neither qualifies, `f.reason` is empty and `f.code` is `"error"`.

A `send` can use a GraphQL mutation as written. A `graphql` source takes no
`method` or `body`.

To show a proposed value while a write is in flight, use a Contract `derive`
such as `derive shown = pending(saved) ? proposed : item`. A mutation that
`refreshes item` asks for a new answer after the write settles. Named
TypeScript sources have no automatic `overlay` hook.
