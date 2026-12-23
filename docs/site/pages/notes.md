# Notes

The Notes app (`apps/notes/release`) signs a person in and keeps each
account's notes on the device. A person can add a note, open a row at
`/notes/:id`, edit its title and save it in the account's local collection.
Signing out closes that account's partition, and signing in again reopens it.

Start in [`app.contract`](../../@main/apps/notes/release/app.contract). The
`auth` block in [`app.json`](../../@main/apps/notes/release/app.json) points
at an OAuth 2.0 provider on `http://127.0.0.1:8787`. To use your own
provider, follow [Configure sign-in](sign-in.md#configure-sign-in).

## Keep notes per account

The collection keeps the notes on the device, most recently updated first,
and gives each account its own partition:

```contract
collection notes: Note key id origin:
  order (updatedAt desc)
  partition account keep-sealed
```

The `Notes` component reads the account with
`resource account = exactAccount()`. Its **Sign in** and **Sign out** buttons
send `exactSignIn()` and `exactSignOut()`. [Keep records per
account](sign-in.md#keep-records-per-account) explains the partition.

The `whoAmI` source reads the signed-in profile and sends the access token in
a header. The host adds the token as the request leaves, so the app never
holds it:

```contract
source whoAmI() -> Profile:
  url "http://127.0.0.1:8787/api/me"
  header "Authorization" "Bearer {secret:auth.access_token}"
```

## Hosts

`exact check` admits the app on iOS, macOS and Linux. From the root of an
Exact checkout:

```sh
exact check ios apps/notes/release/app.contract
exact check macos apps/notes/release/app.contract
exact check linux apps/notes/release/app.contract
```

A macOS account app has one window, and its sign-in is [unverified for
distribution](sign-in.md#try-sign-in-on-macos). Android and the static web
build refuse the origin collection.

Opening a detail URL on launch can show the list and ask the person to
choose the note again. The app does not open a row by key on launch or sync
edits to a service.
