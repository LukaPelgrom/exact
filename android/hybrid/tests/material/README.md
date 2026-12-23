# Android platform controls

The Material controls in `android/hybrid/app/src/material/controls` replace
`ExactControlsStub.kt` in a host that selects them. This Gradle project compiles
them with the canvas host and runs their tests on APIs 29, 36 and 37. It needs
JDK 21, Gradle 9.4 or newer and the Android 36 SDK in `ANDROID_HOME`. Run from
the repository root:

```sh
gradle -p android/hybrid/tests/material \
    --project-cache-dir "$PWD/target/android/gradle" testDebugUnitTest
```

`build.sh` always uses the stub. A host that selects the controls also needs
these inputs:

- the `material-tabs` feature of `exact-android`, which marks the projected
  navigation bar. Without it, every tab list stays drawn;
- Material Components, with the version in `build.gradle`;
- `android:supportsRtl="true"` in the manifest to show tabs from right to left
  and switches that are on at the left. Without it, both stay drawn.
