# Recipe: native modules and device packages in Swift

Check the [standard package operations](../../../../modules/PACKAGES.md#where-packages-run)
before choosing a Swift implementation. The toolchain declares 14 packages
under `modules/registry/declarations/`. LLP 1209.003 D1 describes the beta
plan. Each host needs a working implementation for the operation it runs
(LLP 1172.008 E7).

On iOS, macOS, Android and Linux, Contract can call `writeText` from
`@exact/clipboard` as a statement. The
web also supports selected calls such as `getInfo` from `@exact/device`.
Check each target with `exact check <host>`. An import can pass a check
without a host even when no host can run the operation.

## Add a Swift implementation

If a [built-in](../../../../modules/BUILTINS.md) cannot handle the request,
declare an [app-owned module](../../../../modules/AUTHORING.md) under
`modules/<name>/module.contract` and list `local/<name>` in `packages` in
`app.json`. Put shared Swift in the module's `apple/` directory and
platform-specific files in `ios/` or `macos/`. Implement the generated
method on a subclass of `ExactModule`. Build each target to check that
the provider links (LLP 1172.008.003).

## Copy text

Add `"clipboard.write"` to `grants` in `app.json`. For the built-in
command, call `copyText(value)` in an action. If the app already lists
`@exact/clipboard` in `packages`, it can use the package operation on
all five targets.

**Targets** Web, iOS, Android, macOS, Linux

```contract
use writeText from "@exact/clipboard"

component App:
  action copy:
    writeText(text="Hello")
  view:
    button "Copy" press=copy
```
