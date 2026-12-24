# Sign-in and secrets

An app can sign a person in to its own service and send that person's access token with its requests. Contract reads who is signed in and starts sign-in and sign-out, but it never holds the token: the host keeps the token and adds it to a request as the request leaves.

The sign-in flow depends on the host.

- **iOS** signs in with OAuth 2.0 and PKCE, in an app that keeps its records per account (see [Keep records per account](#keep-records-per-account)). The host stores the tokens in the Keychain.
- **The web** can use a public OAuth client on a static site or a server-managed cookie session. The page never sees a token (see [Sign in on the web](#sign-in-on-the-web)).
- **Linux** supports a local provider for testing with an account-partitioned collection. Use `http://127.0.0.1:<port>` as the issuer, `/oauth/authorize` and `/oauth/token` on that issuer as the endpoints and `<app.id>:/oauth` as the callback. The only API request allowed is `GET <issuer>/api/me` with `Authorization: Bearer {secret:<auth.secret>}`.
- **macOS** can build a [single-window account app](#try-sign-in-on-macos). The AppKit flow is **unverified for distribution**.
- **Android** can [sign in and read an account](#sign-in-on-android) for the current activity using a browser Auth Tab.

## Configure sign-in

The `auth` block in `app.json` describes the provider. This one is for an iOS app:

```json app.json
{
  "name": "Books",
  "app": { "id": "com.example.books", "name": "Books" },
  "auth": {
    "kind": "oauth2-pkce",
    "issuer": "https://id.example.com",
    "authorizationEndpoint": "https://id.example.com/oauth/authorize",
    "tokenEndpoint": "https://id.example.com/oauth/token",
    "clientId": "books-ios",
    "scopes": ["openid", "profile"],
    "callback": "com.example.books:/oauth",
    "secret": "auth.access_token"
  }
}
```

The `auth` block requires all the keys shown above and refuses unknown keys.

| Key | Value |
| --- | --- |
| `kind` | `"oauth2-pkce"`, the only kind. |
| `issuer` | The provider's HTTPS issuer URL (or loopback HTTP URL for `localhost` or `127.0.0.1`), with no user name, password or fragment. A provider-supplied issuer must match it exactly (see [What the token endpoint returns](#what-the-token-endpoint-returns)). |
| `authorizationEndpoint`, `tokenEndpoint` | HTTPS URLs with no user name, password or fragment, and no reserved OAuth parameters in their query (`response_type`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method` on the authorization URL; `grant_type`, `code`, `client_id`, `redirect_uri`, `code_verifier`, `refresh_token` on the token URL). HTTP is accepted for `localhost` and `127.0.0.1` (manifest checks also accept `[::1]`, which native OAuth rejects). |
| `clientId` | The app's client ID at the provider. |
| `scopes` | A non-empty list of non-empty strings without whitespace or control characters. |
| `callback` | The redirect URI registered with the provider: a private scheme in reverse-DNS form, such as `com.example.books:/oauth` or `com.example.books://oauth`. Its query cannot name `code`, `state`, `iss`, `error`, `error_description` or `error_uri`. |
| `secret` | The name that requests use for the access token, such as `auth.access_token`: 1 to 64 lowercase letters, digits, `.`, `_` or `-`, without a leading `.`. |

Public clients on iOS, macOS, Android and the web can set these fields in `auth`. Android and static web clients require `userInfoEndpoint`.

```json
{
  "resource": "https://api.example.com/books",
  "authorizationParameters": { "prompt": "select_account", "ui_locales": "en fr" },
  "userInfoEndpoint": "https://id.example.com/userinfo"
}
```

- `resource` gives the API's absolute HTTPS URL for [RFC 8707](https://www.rfc-editor.org/rfc/rfc8707). The host sends it on authorization, code exchange and refresh. Use one resource per client.
- `authorizationParameters` adds public string values to the authorization request only. Give the original values and let the host encode them. Avoid secrets, repeated names and fields the host controls, including state, scope, redirect and PKCE parameters.
- `userInfoEndpoint` selects the provider's [UserInfo endpoint](https://openid.net/specs/openid-connect-core-1_0.html#UserInfo). Choose a provider that accepts this API's access token there. See [What the token endpoint returns](#what-the-token-endpoint-returns).

An optional `web` entry adds sign-in on the web (see [Sign in on the web](#sign-in-on-the-web)). Using the account without an `auth` block is refused with `app-auth-required`.

## Read the account

`exactAccount()` is a source that the host answers with the signed-in account. Declare a record type with any of the fields `state`, `subject` and `error`, all strings, and read it with a resource:

```contract
type Account = {
  state: string,
  subject: string,
  error: string,
}

component Books:
  resource account = exactAccount() as shape Account
  derive signedIn = account.state == "signed-in"
```

- `state` is `"signed-out"`, `"signed-in"`, `"locked"` or `"unavailable"` on iOS, macOS and Linux. Android and static web clients report `"signed-in"` or `"signed-out"`. With a [cookie session](#sign-in-on-the-web), the server answers it.
- `subject` is the account's identifier at the provider, or `""` when no one is signed in.
- `error` gives the error code if the host cannot read the account store.
- Another field is refused with `type-account-shape`, so a token never reaches a Contract value. The resource takes no arguments and no `keep` (`type-account-keep`).

## Sign in and out

`exactSignIn()` and `exactSignOut()` are sources that an action sends into a mutation. The reply has any of the fields `ok`, `code`, `message` and `retryable`:

```contract
type AuthOutcome = {
  ok: bool,
  code: string,
  message: string,
  retryable: bool,
}

component Books:
  mutation signInAttempt as shape AuthOutcome
  mutation signOutAttempt as shape AuthOutcome
  action signIn:
    send signInAttempt = exactSignIn()
  action signOut:
    send signOutAttempt = exactSignOut()
```

On iOS and macOS, `exactSignIn()` opens the provider's sign-in page in a system sheet (`ASWebAuthenticationSession`) and exchanges the code for tokens with PKCE. `exactSignOut()` clears the stored tokens.

Both answer with a reply, whether they succeed or not. A sign-in that succeeds has `ok` true and the code `signed_in`, and a sign-out `signed_out`. One that does not has `ok` false, a code such as `access_denied` when the person cancels or `invalid_token_response` when the token endpoint's answer is not what Exact expects, a `message` to show, and `retryable`. The mutation holds an option until the first reply, so read it with `match`:

```contract
derive signInWhy = match signInAttempt { case some(r) => r.ok ? "" : r.message, case none => "" }
```

## Send the token with a request

With a single client, a source adds the access token to a request with a `{secret:<name>}` placeholder in a header:

```contract
type Profile = {
  name: string,
}

source me() -> Profile:
  url "https://api.example.com/me"
  header "Authorization" "Bearer {secret:auth.access_token}"
```

- Use the name from `auth.secret` in `app.json` for the access token. It needs no separate grant.
- A placeholder works only in a header, never in the URL.
- On iOS and macOS the host fills the placeholder from the Keychain as the request leaves. With no token stored, as when no one is signed in, the request is refused before anything is sent. The Keychain item stays on the device and can be read only after the device is first unlocked.
- When a request gets a 401, or the token has expired, the host refreshes the token once and sends the request again. A refusal of the refresh token (`invalid_grant`) signs the person out.
- The web refuses a `{secret:…}` header with `web.static-required`. A public client sends the token to the configured API origin. With a cookie session the server adds it (see [Sign in on the web](#sign-in-on-the-web)).

### Sign in to two APIs on Apple hosts

Register two public clients with the same provider, callback and scopes.
Set `auth.clientId` and `auth.resource` for the first API. Add the second
client in `auth.apple.additionalClients`. For example, add these fields
inside the existing `auth` block.

```json
{
  "resource": "https://api.example.com/books",
  "userInfoEndpoint": "https://id.example.com/userinfo",
  "apple": {
    "additionalClients": [
      { "clientId": "catalog", "resource": "https://catalog.example.com/items" }
    ]
  }
}
```

Use the same `Authorization` header with `{secret:auth.access_token}` for
both sources. Exact selects the token by the HTTPS origin of each request.
The two resources must have different origins. Requests with that header
to any other origin fail before they leave the device.

One `exactSignIn()` opens two authorization sheets in sequence. UserInfo
must accept each API's token and return the same `sub`. Exact saves both
tokens together in the Keychain. Cancelling either sheet leaves the
previous login intact. Sign out before switching an installed app to a
different client configuration.

The pair requires a new sign-in when either token expires or an API
rejects it. Exact discards both refresh tokens so it cannot refresh only
half of the login. Configure [web clients](#sign-in-from-a-static-site)
separately.

### Use another secret in a header

On iOS, a request can use a second header such as `header "X-Device-Key" "{secret:device.key}"`. Declare `secret.keep device.key` in the app's data module. If you put the grant only in `app.json`, the compiler reports `app-auth-source-secret`. The grant lets the host read the secret. The value must already be in the Keychain when the request leaves.

In `app.ts`, export the grants as a single string literal, with one grant per line.

```ts app.ts
export const grants = "secret.keep device.key";
```

If the app has no `app.ts` and uses a Rust data crate (`data/Cargo.toml`), return the literal from `grants()` in `data/src/lib.rs`.

```rust data/src/lib.rs
pub fn grants() -> &'static str {
    "secret.keep device.key"
}
```

### What the token endpoint returns

The token endpoint answers with JSON of at most 32 KiB, with these fields:

| Field | Value |
| --- | --- |
| `access_token` | The bearer token. |
| `token_type` | `"Bearer"`. |
| `subject` or `sub` | The account's identifier. Optional with `userInfoEndpoint`. |
| `issuer` or `iss` | The same issuer as `auth.issuer`. Optional with `userInfoEndpoint`. |
| `refresh_token` | Optional. Without one, an expired token means signing in again. |
| `expires_in` | Optional. The token's lifetime in whole seconds, zero or greater. |

With `userInfoEndpoint`, a standard bearer response is enough. After both sign-in and refresh the host sends a GET to the configured endpoint with the new bearer token. It requires HTTP 200 and a JSON object of at most 32 KiB containing a nonempty string `sub`. The host refuses redirects. The subject must agree with any subject in the token response and stay the same on refresh.

The host pairs that subject with `auth.issuer`. Any [authorization response issuer](https://www.rfc-editor.org/rfc/rfc9207) in the callback, token response issuer or UserInfo `iss` must match. The host ignores `id_token`. If you see `invalid_userinfo`, check that the endpoint accepts the access token issued for this resource and returns the same subject on refresh. Without UserInfo, include both identity fields in the token response.

### Test UserInfo in the iOS simulator

From a source checkout, run the local provider with your callback scheme.

```sh
cargo run --locked -p exact-auth-test-idp --bin exact-auth-idp -- \
  --port 8787 --callback-scheme com.example.books
```

For the simulator build, use `http://127.0.0.1:8787` as the issuer, with
`/oauth/authorize`, `/oauth/token` and `/userinfo` on that issuer.
Register `com.example.books:/oauth` as the callback in `app.json`.
Choose the same test account on both sheets, then repeat with different
accounts. Only the matching pair should sign in. The provider checks
PKCE and the bearer for UserInfo. It does not serve your resource APIs.

## Keep records per account

On iOS and macOS, sign-in works only in an app whose collection keeps separate records for each account, with `partition account keep-sealed`. [Keep data on the device](data.md#keep-records-in-a-collection) covers collections. This app signs in, shows the account's name from the API above, and keeps each account's books apart:

```contract
type Book = {
  id: string,
  title: string,
}

collection books: Book key id origin:
  order (title)
  partition account keep-sealed

component Books:
  state draft = ""
  resource account = exactAccount() as shape Account
  resource profile = me() when account.state == "signed-in" as shape Profile else empty(name="")
  mutation signInAttempt as shape AuthOutcome
  mutation signOutAttempt as shape AuthOutcome
  derive signedIn = account.state == "signed-in"
  derive signInWhy = match signInAttempt { case some(r) => r.ok ? "" : r.message, case none => "" }
  action signIn:
    send signInAttempt = exactSignIn()
  action signOut:
    send signOutAttempt = exactSignOut()
  action typeTitle(v: string):
    draft = v
  action add:
    if signedIn && draft.trim() != "":
      write books.add(Book(title=draft))
      draft = ""
  view:
    column gap=8:
      if !signedIn:
        button "Sign in" press=signIn disabled=pending(signInAttempt)
        if signInWhy != "":
          text `Sign-in failed: ${signInWhy}` role="status"
      if signedIn:
        text `Signed in as ${profile.name}`
        button "Sign out" press=signOut
        input value=draft input=typeTitle aria-label="Title"
        button "Add book" press=add
        list virtualized=true height=384 estimated-item-height=48:
          for b in books:
            row height=48:
              text b.title
```

With the `Account`, `AuthOutcome` and `Profile` types and the `me()` source from the sections above, and the `app.json` from [Configure sign-in](#configure-sign-in), `exact check ios app.contract` accepts this app.

- The collection opens only while an account is signed in. Signed out, it is closed and writes are refused.
- Signing out, or signing in as another account, closes the collection. The records stay on the device, in a folder for each account, and open again when that account signs in.
- `partition account keep-sealed` without an `auth` block is refused at the collection's declaration.

For an iOS app with an account partition, keep text fields simple. Use `value` and one `input` handler. Omit `submit`, `keycapture`, `keydown` and `hover`, and avoid combining `input` and `change` on one field.

The same standalone app can display images and call TypeScript sources.
Put the exported functions in `app.ts` beside `app.contract`. The build
compiles them into `app.ibc`. Each login starts a fresh runtime, so keep
offline data in the account collection. Use the declared request header
for credentials. TypeScript receives only the arguments you pass it.
Include both `origin.plan` and `app.ibc` when signing a release.

For files, run `exact module install storage` and add `storage.files` to
`grants`. Call `local/storage` from `app.ts` while signed in. On this iOS
host, file access follows the account partition. A second account cannot
open the first account's files. Signing out retains the files for the next
login to that account. Delete them before sign-out if required.

The standalone iOS account host supports SVG, alerts, dialogs, gestures,
drag handles, reorder lists and `share`. For `copyText`, declare
`@exact/clipboard` in `packages` and `clipboard.write` in `grants`.
For a sign-out confirmation, call `showModal("confirm")` from the first
button. Call `exactSignOut()` only in the dialog's confirmation action.

Back guards, `orientationlock`, wake lock, list placement and
`-exact-control-size` remain unavailable. Run `exact check ios app.contract` to find unsupported features.

## Sign in on Android

Configure a public native client in `auth`. Use HTTPS endpoints, set
`userInfoEndpoint` and register a private scheme callback without a query.
Use a browser with [Auth Tab support](https://developer.chrome.com/docs/android/custom-tabs/guide-auth-tab).
Call `exactSignIn()` from a button press. The browser returns the callback
to that activity. The host exchanges the code, reads UserInfo and keeps
the subject in memory. `exactAccount()` updates after sign-in and sign-out.
If sign-in returns `invalid_userinfo`, check the bearer and the returned
subject. For `userinfo_unavailable`, retry when the service recovers.

This supports displaying the current identity. The host discards the
access token after UserInfo. It cannot fill secret headers, open account
collections or restore a login after activity recreation. Use
`exactSignOut()` to clear the local identity. The browser may still
have a provider session.

## Try sign-in on macOS

Start with `apps/notes/release`. Its `host.macos` block sets the minimum system version and window size. The app uses the same account partition, callback and provider as on iOS. Configure [UserInfo or identity fields](#what-the-token-endpoint-returns) for both sign-in and refresh.

Run `exact check macos` in the app directory. Use one window, plain fields with one `input` handler and a virtualized list. The checker refuses a second window and features the account archive cannot serve, including images, gestures, dialogs and bundled bytecode. Leave out `app.ts`, native stores and `delivery.json`.

Run one copy of the app. A second process launched with `open -n` shares the login and the account directory. Each account has a single writer. If the first copy has the collection open, the second cannot open it. Quit the first copy before reopening the app.

`exact dev macos --once` builds the app. Launching an ad hoc build shows **Sign-in unavailable** before any sheet opens. The builder refuses `--sign-identity` for account apps because it cannot embed the required profile. To test with a signing identity, run `exact build macos --release --unsigned`. Embed the matching provisioning profile in `Contents/embedded.provisionprofile` and sign the app with its authorized `com.apple.application-identifier`. Leave `keychain-access-groups` absent or specify only that identifier. See [Apple’s Keychain access groups](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps) and [macOS keychains](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains).

We tested Notes against the loopback provider with stand-ins for the system sheet and Keychain. Sign-in remains **unverified for distribution**. Before shipping, test a hardened, notarized Developer ID build on a second Mac.

- Check a clean signed-out launch for an account directory and Keychain writes. The shared store currently writes a one-byte `lease.mark` to distinguish a locked Keychain from a storage error. It holds no credentials. The zero-item launch check is still open. Verify that the signature satisfies `anchor apple generic` and the embedded profile authorizes the app identifier. Check this device’s data protection Keychain after first unlock, the app’s private group, refusal without access, and no login Keychain item or prompt. An update with the same identity must retain access and a differently signed copy must fail.
- Try the system sheet on the requesting window, close it to cancel, then sign in and fetch the profile. Test both loopback and a real HTTPS provider. Relaunch online and offline with a saved note. Offline, show the note without contacting the provider. Force a 401 and check for one refresh, a rotated token pair and one retry.
- Sign out and relaunch. Check that the signed-out marker replaces the token slots, that drafts disappear and that another account cannot see the first account’s rows. Sign back in to recover those rows. Check a second process with `open -n` and scan files and logs for tokens, including after a failed request.
- Recheck the size, launch time and absence of sign-in code in Hello and ordinary Notes on macOS and iOS. Keep second windows disabled until signing out refuses pending requests exactly once, blocks further use of the old token and clears both windows.

## Sign in on the web

Use the same `exactAccount()`, `exactSignIn()` and `exactSignOut()` operations on a single page or a routed site. Choose one of these two entries for `auth.web`.

### Sign in from a static site

Register a public browser client with the provider. For a site at
`https://app.example.org`, register the exact redirect URI
`https://app.example.org/exact-oauth.html`. Keep the native callback and
the provider settings in `auth`. Set `auth.userInfoEndpoint` and add this
`web` entry beside it.

```json
"web": {
  "kind": "oauth2-pkce",
  "clientId": "books-browser",
  "origin": "https://api.example.org"
}
```

Set `origin` to the API origin that should receive the bearer token.
Use absolute URLs there for private Contract sources. Omit the
`Authorization` header. The worker adds it for signed-in requests.
Keep the client public. Never put a client secret in the site.

- The provider must accept authorization code grants with S256 PKCE from
  this browser client. Allow the site's origin through CORS at the token,
  UserInfo and API endpoints, including preflights for `Authorization`.
  UserInfo must accept **the API's access token** and return its owner's
  `sub`. If a resource-specific token fails there, check its audience
  and scopes with the provider.
- Publish at the origin root over HTTPS. Serve `/exact-oauth-worker.js`
  as JavaScript and `/exact-oauth.html` as its own document. Preserve
  the callback query and exclude it from logs. Start sign-in on a press.
  Allow popups and keep the popup in the same browsing context group.
- A dedicated worker holds the access token in memory for that document.
  Moving between routes in the same document keeps the login. A reload,
  a new tab or an expired token needs a fresh sign-in. Sign-out clears
  this tab. The provider can still have a browser session. For a login
  that survives reloads, use a cookie session.

### Request two resources from one issuer

For a second public client, set `auth.resource` for the first one and add
`additionalClients` inside `auth.web`. Give each API a distinct origin.
Both clients must register the same browser callback.

```json
"web": {
  "kind": "oauth2-pkce",
  "clientId": "books-browser",
  "origin": "https://api.example.org",
  "additionalClients": [
    {
      "clientId": "editor-browser",
      "resource": "https://editor.example.org/edits",
      "origin": "https://editor.example.org"
    }
  ]
}
```

One press starts the authorizations in order in the same popup. The
provider must return the same UserInfo `sub` for each client. A provider
that assigns different subject identifiers per client cannot use this
flow. If sign-in fails, read the [sign-in reply](#sign-in-and-out).
Its `message` distinguishes a failed UserInfo request, a missing or
empty `sub` and different subjects. Try the same account in both prompts
before checking the provider's subject settings.

The worker publishes a login only after every exchange succeeds. Each
origin receives only its own token. Sign-out or the first token expiry
ends the whole login, even on an idle page. Exact clears private replies
and closes access to [account files](../../@main/web/DATA.md#trusted-browser-sources).
Signing back in to the same account reopens those files.

### Use an account server

The account server keeps the tokens and the browser holds only an
`HttpOnly` session cookie. Add this `web` entry to the `auth` block.

```json
"web": {
  "kind": "cookie-session",
  "session": "/auth/session",
  "signIn": "/auth/sign-in",
  "signOut": "/auth/sign-out"
}
```

Each path starts with a single `/`. Omit fragments and percent escapes.
By default the server shares the page’s origin. A static site can set
`"origin": "https://api.example.org"` inside `auth.web` and publish
the page at `https://app.example.org`. Use absolute URLs on that API
origin for sources that need the session. Other origins receive neither
the login generation nor credentials on declared requests.

For a separate origin, use a same-site, HTTPS account server. Check the
request’s `Origin` against the exact site origin before serving the request.
Allow only that origin in `Access-Control-Allow-Origin`, set
`Access-Control-Allow-Credentials: true` and expose `Exact-Login` with
`Access-Control-Expose-Headers`. Handle OPTIONS preflights for the methods
and headers you use, including `Exact-Login`, `X-Exact-Account` and
`Content-Type`. Keep the session cookie host-only. See the
[CORS guide](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/CORS).
Cross-site cookie restrictions can prevent sign-in across unrelated sites.

- The page sends a `GET` to `session`. The server returns JSON with the string fields `state`, `subject` and `error`. Only `"signed-in"` counts as signed in.
- `exactSignIn()` and `exactSignOut()` post to `signIn` and `signOut` with an `X-Exact-Account` header (`"exactSignIn"` or `"exactSignOut"`). The server returns JSON in the `AuthOutcome` shape. If sign-in returns `ok` true and a `location` string, the page opens that URL only if it belongs to the account origin or the issuer’s.

Keep private APIs behind the account server. The server checks the session and adds the bearer token when it calls the API. [Calling an API after web sign-in](../../@main/web/DATA.md#calling-an-api-after-web-sign-in) shows such a source.

Declare an account operation such as `exactAccount()` in Contract to enable the cookie session. Configuring `auth.web` alone leaves API requests anonymous.

All visits in one live document share an account. Direct entry waits for confirmation before starting API reads. The publisher refuses snapshots, split regions, embedding, fragments, `keep`, `event_streams` and a source that declares the reserved `Exact-Login` header. Routed account pages also refuse `persist`.

The same [cookie session protocol](../../@main/contract/reference/APP-JSON.md#web-cookie-sessions) applies with and without routes. Update existing backends before publishing.

1. Mint a fresh generation at every login, even for the same subject. Encode at least 128 random bits as unpadded base64url. Keep it on token refresh and use `none` when signed out.
2. Return the generation in `Exact-Login` with `Cache-Control: no-store` on the session GET. Without either header the page reports `error`, names the header in the console and sends no API request.
3. Before handling any API request on the account origin or either account POST, compare `Exact-Login` with the cookie's login. On mismatch or a missing or malformed header, do nothing and return an empty `409` with `Exact-Login: changed` and `Cache-Control: no-store`.
4. Confirm every accepted response with the generation from the incoming cookie, including ordinary application conflicts. Never log it.

The page checks this header before displaying a reply. A change in this tab or another clears private answers and drafts and cancels outstanding work. Queued writes fail with `login-changed`. Web Locks and BroadcastChannel coordinate the tabs. A tab that opens under the same login leaves other tabs' drafts and answers in place. If a provider callback replaces the cookie directly, a tab may still show the previous account's local files until its next request or a peer's announcement.

### Continue sign-out at the provider

Signing out of the app can leave the browser signed in at the identity provider.
To continue there, the account server can add `"location": "/logout"` to a
successful `signOut` reply. Use a URL on the **account origin**, even if the
issuer is elsewhere. Exact resolves relative URLs from the root of that
origin. Use HTTPS or loopback HTTP and omit URL credentials.

The initiating tab checks `session` for `Exact-Login: none` and
`{"state":"signed-out","subject":"","error":""}`. It updates the page and
notifies the other tabs before opening the URL without a referrer. Other tabs
stay in the app. The tab discards the destination on every account change
it observes, on a failed or superseded check and on `pagehide`. Local sign-out
is complete even if the server omits `location`, the client ignores it or
the provider never returns. Development builds explain why a sign-out URL
was rejected.

A provider callback in another tab can set a new login cookie before its
returning document runs. If the session server already sent its signed-out
answer, the initiating tab cannot see the new login in that reply and may
still visit `/logout`. **Your server must refuse stale visits.** If a login
session is live, return the browser to the app without signing out of the
provider.

If the sign-out POST returns a `location`, it must create a short-lived,
single-use continuation bound to this browser and to the signed-out state
that POST produced. You can use a separate `HttpOnly`, `Secure` cookie.
Invalidate the continuation on a new login. Require and consume it at
`/logout` so a link alone cannot force a provider logout.
Choose the provider endpoint and the registered return URL
on the server. Keep tokens, the subject, the login generation and other
secrets out of URLs. Never send an ID token hint to the app page. See
[OpenID Connect RP-Initiated Logout](https://openid.net/specs/openid-connect-rpinitiated-1_0.html#RPLogout).

## Standard sign-in packages

Built-in sign-in needs no [standard package](../../@main/modules/PACKAGES.md).

- On the web, `@exact/auth-session` opens a sign-in page in a popup. Native hosts refuse the package.
- On the web, [`@exact/sign-in`](../../@main/modules/PACKAGES.md#exactsign-in) passes each configured client ID to the corresponding provider. Load the provider's browser SDK before calling `signInWithApple` or `signInWithGoogle`. Native hosts refuse the package.
- Every host refuses `@exact/oauth` (`manifest-grant-scope-owed`) and `@exact/local-auth` (a biometric or passcode check).
