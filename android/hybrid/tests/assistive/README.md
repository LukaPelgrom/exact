# Android canvas accessibility

Run from the repository root with Kotlin 2, JDK 17 or newer and the Android 36 SDK.
Set `KOTLIN_HOME` to the compiler distribution and put the SDK build tools and
platform tools on `PATH`.

The JVM check exercises fractional offsets near the end of a page. The device
check uses the hybrid host's no-image selection. Its activity renders a small
shop scene in a separate process. The test reads Android's tree, presses through
a label's parent and scrolls through the containing panel. It also checks a
revealed item painted outside its row and status icon choices during height
changes, clipping and predictive Back. The shadow checks cover opacity,
spread at fitted corners and a scrolled box whose shadow stays visible.
A hardware frame checks the edge behind
tinted glass, its rounded clip and the foreground colour. Two more
panels check the solid fill with 80% opacity on the panel or its parent.
Run with blur enabled and disabled on API 37.2 or later to check both
paints. Older systems check the opaque fallback. The probe needs no native
library or network.

On a page and in a sheet, the probe taps the same point with a button above
and below a scrolled editor. It checks focus at a rounded pixel edge and
during layout motion. At five densities it measures text, hint and caret
positions and checks multiline text as the editor leaves content sizing.

On a fresh API 37.2 emulator with blur enabled, add `-e toggleGlass true`
after `am instrument -w` to detach and reattach the canvas, then toggle
window blur and high-contrast text on the same view. Android can recreate
the activity when display contrast changes. Run the probe separately with
raised display contrast to check that fallback.
The probe requires each setting to be unset and restores it after the check.
A paint update under blur must keep the same focused editor and leave the
sheet card transparent. A solid panel hides the button and unmounts the
field. Both must return when blur resumes. Each accessibility event must
see both panels in the same state.

```sh
set -eu
out=$(mktemp -d)
sdk=$ANDROID_HOME/platforms/android-36/android.jar
std=$KOTLIN_HOME/lib/kotlin-stdlib.jar
host=android/hybrid/app/src/main/java/exact/android
probe=android/hybrid/tests/assistive
set --
for file in "$host"/*.kt; do
    case "$file" in
        */GrowingFieldStub.kt|*/LayoutMotionStub.kt) continue ;;
        */MaterialBackdropStub.kt|*/ExactPredictiveBackStub.kt|*/BoxShadowStub.kt|*/StatusBarStub.kt|*/Tier2Shaper.kt|*/InlineControlsStub.kt|*/ParagraphStub.kt|*/VirtualHitTestStub.kt|*/ListRevealsStub.kt|*/RoundedClipsStub.kt|*/SceneOverflowStub.kt) continue ;;
    esac
    set -- "$@" "$file"
done
kotlinc -jvm-target 17 -no-stdlib -no-reflect -classpath "$sdk:$std" -d "$out/test.jar" "$@" \
    "$host"/predictiveback/*.kt \
    "$host/window/StatusBar.kt" "$host/paint/BoxShadow.kt" \
    "$host/fields/GrowingField.kt" "$host/layout/LayoutMotion.kt" \
    "$host/paragraph/Paragraph.kt" "$host/paragraph/InlineControls.kt" "$host/geometry/VirtualHitTest.kt" \
    "$host/lists/ListReveals.kt" "$host/scroll/SceneOverflow.kt" "$host/scroll/RoundedClips.kt" \
    "$host/glass/MaterialBackdrop.kt" "$host/dialogs/SheetDetentState.kt" "$probe/CanvasProbe.kt" android/hybrid/tests/jvm/AccessibilityScrollTest.kt
java -cp "$out/test.jar:$sdk:$std" exact.android.AccessibilityScrollTest
d8 --lib "$sdk" --min-api 29 --output "$out" "$out/test.jar" "$std"
aapt2 link -I "$sdk" --manifest "$probe/AndroidManifest.xml" -o "$out/probe.apk"
(cd "$out" && zip -q probe.apk classes.dex)
keytool -genkeypair -alias test -keyalg RSA -keystore "$out/keys" -storepass testonly -dname CN=Test
apksigner sign --ks "$out/keys" --ks-pass pass:testonly --out "$out/signed.apk" "$out/probe.apk"
adb install -t "$out/signed.apk"
trap 'adb uninstall org.exact.canvasprobe' EXIT
adb shell am instrument -w org.exact.canvasprobe/exact.android.CanvasProbe | tee "$out/result"
grep -q 'result=passed' "$out/result"
```
