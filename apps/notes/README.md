# Notes

The published guide is `docs/site/pages/notes.md`
([exact.expo.dev/docs/examples/notes](https://exact.expo.dev/docs/examples/notes)),
which describes the signed-in app in [release](release/app.contract) for
app authors.

The release keeps its existing bundle identifier and callback so an upgrade
reaches the same data.

The account tests start their own loopback identity provider. The command
below runs the release source against it, edits the same row after an offline
restart and checks a second account.

```sh
cargo test -p exact-apple-account-origin --test lifecycle notes_release_edits
```

## Test inputs

- [The remote benchmark](app.contract) drives the cross-host routing and
  request tests. Its `data/` replies and `slice.toml` cover Back, retry,
  draft ownership and PATCH. These fixtures stay independent of sign-in.
- [The local fixture](fixtures/local/app.contract) isolates persistence,
  ordering and restart tests on hosts without an account provider.
