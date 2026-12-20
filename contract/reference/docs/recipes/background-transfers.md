# Recipe: transfers the system finishes

Exact 3 has no `@exact/background-transfer` package. The
[`@exact/background`](../../../../modules/PACKAGES.md#exactbackground)
declaration includes `enqueueTransfer`, but no target of `exact check`
can run it from Contract.

- **Web and Android** exclude this operation with
  `contract-module-target-unsupported`.
- **iOS, macOS and Linux** report `manifest-grant-scope-owed`. The
  manifest cannot scope this package's network grant to the transfer
  origin.

The [background task](background-work.md) plan in LLP 1266.003 covers
scheduling work. Do not rely on it to finish a transfer after suspension.
