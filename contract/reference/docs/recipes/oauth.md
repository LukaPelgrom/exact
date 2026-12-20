# Recipe: sign in with OAuth

The `@exact/oauth` declaration lists `signIn` and `refresh`. On the web,
iOS, Android, macOS and Linux, both fail the target check with
`manifest-grant-scope-owed`. A standard package cannot yet scope its
`net.fetch` grant to an issuer. The package plan is in LLP 1209.003 D1.
The Exact 2 `oauth()` helper is absent from the declaration.

For an app that signs in to its own service, use the
[built-in account operations](../../../../docs/site/pages/sign-in.md)
(LLP 1172.009 E5).

- **iOS and single-window macOS** use OAuth with PKCE in the account collection build. The
  host keeps the token in the Keychain and fills the declared
  `Authorization` header when sending the request. For a standard bearer
  response, set `auth.userInfoEndpoint` to the URL that returns `sub`.
  Set `auth.resource` for an API audience and put public provider options
  such as `prompt` in `auth.authorizationParameters`. See the
  [manifest example](../../../../docs/site/pages/sign-in.md#what-the-token-endpoint-returns).
  On iOS that same app can use images and functions exported by `app.ts`.
  Build a standalone app with the account partition. Each login has a
  separate TypeScript runtime. macOS distribution remains unverified.
- **Web** uses a cookie session through `auth.web` on both single pages and routed sites.
  A static site can set [`auth.web.origin`](../../../../docs/site/pages/sign-in.md#sign-in-on-the-web)
  to its account server and enable credentialed CORS for the site.
  For a popup that returns a callback URL, the web also supports
  [`openAuthSession`](../../../../modules/PACKAGES.md#exactauth-session).
- **Linux** requires an account collection. The only permitted profile
  request is `GET /api/me` at the issuer with the declared bearer token.
- **Android** refuses account reads.

For provider credentials on the web, see [Sign in with Apple and Google](sign-in.md).
