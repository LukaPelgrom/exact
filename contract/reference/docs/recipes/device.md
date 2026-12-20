# Recipe: read device and network details

On the **web**, add `@exact/device` to `packages` in `app.json`. Neither
operation needs a grant. Import the operation and its result type from
Contract, then send the request from an action.

- `getInfo()` returns `DeviceInfo` with `os` set to `"web"`, an architecture
  name and a logical CPU count.
- `getNetwork()` returns `NetworkState`. Allow for `"unknown"` as the
  connection type and a missing `isInternetReachable` value.

See the [Contract example](../../../../modules/PACKAGES.md#call-an-operation).
The package has no `getBattery`, `connection` or `powerState` operation.

**iOS, Android, macOS and Linux** refuse both package calls. Mobile
device information is planned in LLP 1209.003 D1. For the platform
alone, all five targets support the built-in
[`exactPage()`](../../../../modules/BUILTINS.md#read-the-time-the-screen-and-the-page).
