//! Seeded defect witness for `rtl-and-bidi-composition-android` (`LLP 1207` D7):
//! builds a real Android hybrid ARM64 release APK (`org.exact.bidiprobe`) via
//! `android/hybrid/build.sh`, runs an Android `Instrumentation` driver on an attached Android
//! emulator against the real `ExactActivity`, `ExactFieldHost`, `ExactEditText`,
//! `InputConnectionWrapper`, and `libexact_android.so` JNI UTF-16 bridge, verifies mixed-direction
//! Arabic/Hebrew/Latin atomic batch composition, exact text and selection preservation across
//! authoritative engine updates, and outside-process accessibility rendering, and refuses an
//! out-of-band seeded `ExactFieldHost.kt` APK that leaks mid-batch commits and clobbers BiDi
//! selection.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PKG: &str = "org.exact.bidiprobe";

const BIDI_PROBE_APP: &str = r##"
component App:
  state draft = ""
  state limit = -1
  state edits = 0
  state firstEdit = ""
  action onEdit(v: string):
    if edits == 0:
      firstEdit = v
    draft = v
    edits = edits + 1
  action serverUpdate:
    draft = "مرحبا Exact 99 שלום"
  action limitDraft:
    draft = ""
    limit = 2
  view:
    column width="100%" height="100%" background-color="#f8fafc" padding=24 gap=16:
      text "BiDi Probe" role="heading" aria-level=1 font-size=22 testId="bidi-hdr"
      input value=draft input=onEdit maxlength=limit autocapitalize="none" placeholder="BiDi" aria-label="BiDi field" width=300 height=56 background-color="#ffffff" testId="bidi-field"
      button press=serverUpdate width=240 height=52 background-color="#e2e8f0" testId="btn-update":
        text "Server Update"
      text `State | v=${draft} | n=${edits} | first=${firstEdit}` font-size=16 testId="bidi-state"
      button press=limitDraft testId="btn-limit":
        text "Limit draft"
"##;

const INSTRUMENTATION_KT: &str = r##"
package exact.android

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection

class BidiProbeInstrumentation : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        val results = Bundle()
        val errors = ArrayList<String>()
        fun reportErrors() {
            results.putString("error", errors.joinToString(" ; "))
            finish(Activity.RESULT_CANCELED, results)
        }
        try {
            val intent = Intent(targetContext, ExactActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            }
            val activity = startActivitySync(intent) as ExactActivity
            val canvas = awaitView<ExactCanvasView>(activity)
            val edit = awaitView<ExactFieldHost.ExactEditText>(activity)
            if (onUi { edit.textDirection } != View.TEXT_DIRECTION_FIRST_STRONG) {
                errors.add("EditText did not use TEXT_DIRECTION_FIRST_STRONG")
            }

            fun state() = onUi { node(canvas, "bidi-state")?.second?.text?.toString().orEmpty() }
            val empty = "State | v= | n=0 | first="
            val initial = await(::state) { it == empty }
            if (initial != empty) errors.add("initial state mismatch: $initial")

            // Android can replace the connection between main-thread turns.
            fun keyboard() = checkNotNull(edit.onCreateInputConnection(EditorInfo()))
            onUi { edit.requestFocus() }

            // An intermediate commit may be visible here or only in the next frame's first edit.
            onUi {
                val conn = keyboard()
                check(conn.beginBatchEdit() && edit.inImeBatchEdit)
                conn.setComposingText("\u0645\u0631\u062d\u0628", 1)
                conn.finishComposingText()
                conn.setComposingText(" Exact", 1)
                conn.endBatchEdit()
            }
            fun expectComposition(value: String, caret: Int, composing: Boolean, reason: String) = onUi {
                val text = checkNotNull(edit.text)
                val start = BaseInputConnection.getComposingSpanStart(text)
                if (text.toString() != value || edit.selectionStart != caret ||
                    edit.selectionEnd != caret || (start >= 0) != composing
                ) {
                    errors.add("$reason: live=$text sel=(${edit.selectionStart},${edit.selectionEnd}) comp=$start")
                }
            }
            expectComposition("\u0645\u0631\u062d\u0628 Exact", 10, true, "atomic BiDi batch corrupted live/selection/composing")
            val stateAfterBatch = state()
            if (stateAfterBatch != empty) {
                errors.add("unexpected state while composing: $stateAfterBatch")
            }

            // Journey 2: Commit mixed Arabic + Latin + digits + Hebrew in one atomic batch.
            val expectedMixed = "\u0645\u0631\u062d\u0628\u0627 Exact 42 \u05e9\u05dc\u05d5\u05dd"
            onUi {
                val conn = keyboard()
                check(conn.beginBatchEdit() && edit.inImeBatchEdit)
                conn.commitText(" Exact 42 ", 1)
                conn.setSelection(0, 4)
                conn.commitText("\u0645\u0631\u062d\u0628\u0627", 1)
                val endPos = edit.text?.length ?: 0
                conn.setSelection(endPos, endPos)
                conn.commitText("\u05e9\u05dc\u05d5\u05dd", 1)
                conn.endBatchEdit()
            }
            fun expectEdit(value: String, count: Int, reason: String): String {
                val prefix = "State | v=$value | n="
                val result = await(::state) { it.startsWith(prefix) }
                if (result != "$prefix$count | first=$expectedMixed") errors.add("$reason: $result")
                return result
            }
            expectEdit(expectedMixed, 1, "mixed-direction delivery mismatch")
            expectComposition(expectedMixed, expectedMixed.length, false, "mixed-direction commit wrong")

            fun expectSelection(start: Int, end: Int, reason: String) = onUi {
                val matches = edit.selectionStart == start && edit.selectionEnd == end
                if (!matches) errors.add("$reason: expected ($start,$end) got (${edit.selectionStart},${edit.selectionEnd})")
                matches
            }
            onUi {
                edit.restoreSelection(9, 6)
                val shorter = ExactFieldHost.ExactEditText(activity)
                shorter.setText("a\uD83D\uDE03")
                shorter.restoreSelection(9, 2)
                if (shorter.selectionStart != 3 || shorter.selectionEnd != 1) {
                    errors.add("shortened UTF-16 range: expected (3,1) got (${shorter.selectionStart},${shorter.selectionEnd})")
                }
            }
            expectSelection(9, 6, "restoring a backward selection collapsed it")

            // Journey 3: Mid-string selection across RTL/LTR boundary stays preserved across
            // authoritative engine update (draft = "مرحبا Exact 99 שלום").
            val expectedUpdated = "\u0645\u0631\u062d\u0628\u0627 Exact 99 \u05e9\u05dc\u05d5\u05dd"
            onUi { keyboard().setSelection(6, 11) }
            val selected = expectSelection(6, 11, "pre-update BiDi selection failed")
            val clicked = onUi {
                val button = node(canvas, "btn-update")?.first ?: return@onUi false
                canvas.accessibilityNodeProvider.performAction(button, AccessibilityNodeInfo.ACTION_CLICK, null)
            }
            if (!clicked) errors.add("failed to click btn-update via CanvasAccessibility")
            var updatedLive = ""
            val updated = await(::state) {
                updatedLive = onUi { edit.text.toString() }
                updatedLive == expectedUpdated && it.startsWith("State | v=$expectedUpdated | n=")
            }
            // A late edit can change the count or first value even after the server update.
            val expectedState = "State | v=$expectedUpdated | n=1 | first=$expectedMixed"
            if (updatedLive != expectedUpdated || updated != expectedState) {
                errors.add("authoritative BiDi update did not sync: field=$updatedLive state=$updated")
            }
            if (selected && clicked && updatedLive == expectedUpdated) {
                expectSelection(6, 11, "authoritative BiDi update clobbered mid-string selection")
            }
            if (errors.isNotEmpty()) return reportErrors()

            // Journey 4: Replace mid-string selection via composing span + finishComposingText.
            val expectedReplaced = "\u0645\u0631\u062d\u0628\u0627 App 99 \u05e9\u05dc\u05d5\u05dd"
            onUi {
                val conn = keyboard()
                conn.setComposingText("App", 1)
                conn.finishComposingText()
            }
            expectEdit(expectedReplaced, 2, "mid-string BiDi replacement delivery wrong")
            expectComposition(expectedReplaced, 9, false, "mid-string BiDi replacement wrong")

            // A closed connection may never balance its nested batch.
            onUi {
                val first = keyboard()
                first.setSelection(expectedReplaced.length, expectedReplaced.length)
                check(first.beginBatchEdit() && first.beginBatchEdit())
                check(first.commitText("!", 1))
                first.closeConnection()
                check(!edit.inImeBatchEdit)
            }
            expectEdit("$expectedReplaced!", 3, "lost edit on close")

            // Replacement alone releases committed text before the old connection closes.
            lateinit var old: InputConnection
            onUi {
                old = keyboard()
                check(old.beginBatchEdit())
                check(old.commitText("?", 1))
                keyboard()
                check(!edit.inImeBatchEdit)
            }
            expectEdit("$expectedReplaced!?", 4, "lost edit on replacement")

            // Neither a late end nor a late close can release the new batch.
            onUi {
                val next = keyboard()
                check(next.beginBatchEdit())
                old.endBatchEdit()
                check(edit.inImeBatchEdit)
                check(next.commitText(" ", 1))
                old.closeConnection()
                check(edit.inImeBatchEdit)
                check(next.commitText("日", 1))
                next.endBatchEdit()
            }
            val afterSwap = "$expectedReplaced!? 日"
            expectEdit(afterSwap, 5, "lost edit on swap")

            // Android can create the replacement before the old connection clears the span.
            fun composeAcrossSwap(text: String, end: (InputConnection) -> Unit) = onUi {
                val composing = keyboard()
                check(composing.beginBatchEdit())
                check(composing.setComposingText(text, 1))
                keyboard()
                check(BaseInputConnection.getComposingSpanStart(checkNotNull(edit.text)) >= 0)
                end(composing)
            }
            composeAcrossSwap("本") { it.closeConnection() }
            expectEdit("${afterSwap}本", 6, "lost composition on late close")
            composeAcrossSwap("語") {
                it.finishComposingText()
                it.endBatchEdit()
            }
            val finalText = "${afterSwap}本語"
            val finalState = expectEdit(finalText, 7, "lost composition on late finish")
            expectComposition(finalText, finalText.length, false, "wrong final text or selection")
            if (errors.isNotEmpty()) return reportErrors()
            onUi {
                val button = checkNotNull(node(canvas, "btn-limit")).first
                check(canvas.accessibilityNodeProvider.performAction(button, AccessibilityNodeInfo.ACTION_CLICK, null))
            }
            await(::state) { it.startsWith("State | v= | n=7") && onUi { edit.text.isNullOrEmpty() } }
            onUi {
                val conn = keyboard()
                for (word in listOf("n", "ni", "nihao")) {
                    check(conn.setComposingText(word, 1))
                    val text = checkNotNull(edit.text)
                    check(text.toString() == word && BaseInputConnection.getComposingSpanStart(text) == 0)
                }
                check(conn.commitText("你好啊", 1))
            }
            expectEdit("你好", 8, "wrong limited commit")
            expectComposition("你好", 2, false, "wrong limited text or selection")
            onUi {
                val conn = keyboard()
                check(conn.setSelection(0, 2))
                check(conn.setComposingText("hello", 1))
                check(edit.text.toString() == "hello")
                check(conn.finishComposingText())
            }
            expectEdit("he", 9, "wrong swipe commit")
            expectComposition("he", 2, false, "wrong swipe text or selection")
            onUi {
                val conn = keyboard()
                check(conn.setSelection(0, 2) && conn.commitText("a", 1))
            }
            expectEdit("a", 10, "wrong replacement")
            onUi {
                val conn = keyboard()
                check(conn.setComposingText("world", 1) && conn.deleteSurroundingText(1, 0))
                check(edit.text.toString() == "world")
                check(conn.finishComposingText())
            }
            expectEdit("wo", 11, "lost the limit after an edit beside the composition")
            onUi {
                val conn = keyboard()
                check(conn.setSelection(0, 2) && conn.setComposingText("later", 1))
                edit.clearFocus()
            }
            expectEdit("la", 12, "delivered an unlimited composition on blur")
            onUi {
                edit.requestFocus()
                val text = Bundle()
                text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "paste")
                check(edit.performAccessibilityAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text))
            }
            expectEdit("pa", 13, "lost the limit on text set through accessibility")
            onUi {
                val conn = keyboard()
                check(conn.setSelection(1, 2) && conn.setComposingText("bcd", 1))
                check(conn.setComposingRegion(0, 1) && conn.finishComposingText())
            }
            expectEdit("pb", 14, "deleted text from before the composition")
            if (errors.isNotEmpty()) return reportErrors()
            results.putString("final_state", finalState)
            results.putString("status", "ok")
            finish(Activity.RESULT_OK, results)
        } catch (t: Throwable) {
            results.putString("error", "${t.javaClass.simpleName}: ${t.message}")
            finish(Activity.RESULT_CANCELED, results)
        }
    }

    private fun <T> onUi(block: () -> T): T {
        var result: Result<T>? = null
        runOnMainSync { result = runCatching(block) }
        return checkNotNull(result).getOrThrow()
    }

    private fun <T> await(read: () -> T, ready: (T) -> Boolean): T {
        val deadline = android.os.SystemClock.uptimeMillis() + 10_000L
        while (true) {
            val value = read()
            if (ready(value) || android.os.SystemClock.uptimeMillis() >= deadline) return value
            Thread.sleep(100L)
        }
    }

    private fun descendants(view: View): Sequence<View> = sequence {
        yield(view)
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) yieldAll(descendants(view.getChildAt(i)))
        }
    }

    private inline fun <reified T : View> awaitView(activity: Activity): T {
        val read = { onUi { descendants(activity.window.decorView).filterIsInstance<T>().firstOrNull() } }
        return checkNotNull(await(read) { it != null }) { "${T::class.java.simpleName} did not mount" }
    }

    private fun node(canvas: ExactCanvasView, name: String): Pair<Int, AccessibilityNodeInfo>? {
        val provider = canvas.accessibilityNodeProvider
        provider.createAccessibilityNodeInfo(AccessibilityNodeProvider.HOST_VIEW_ID)
        val target = "${targetContext.packageName}:id/$name"
        for (id in 1..64) {
            val info = provider.createAccessibilityNodeInfo(id) ?: continue
            if (info.viewIdResourceName == target) return id to info
        }
        return null
    }
}
"##;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn adb(serial: &str, args: &[&str]) -> (bool, String, String) {
    let out = Command::new("adb")
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .expect("invoke adb");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn pick_available_device() -> String {
    if let Ok(serial) = std::env::var("EXACT_ANDROID_SERIAL") {
        let trimmed = serial.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let out = Command::new("adb")
        .arg("devices")
        .output()
        .expect("run adb devices");
    assert!(
        out.status.success(),
        "adb devices failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut online: Vec<String> = Vec::new();
    for line in stdout.lines().skip(1) {
        let mut parts = line.split_whitespace();
        if let (Some(serial), Some("device")) = (parts.next(), parts.next()) {
            online.push(serial.to_owned());
        }
    }
    if online.is_empty() {
        eprintln!(
            "Android emulator unavailable (exit 77): no online device in `adb devices`:\n{stdout}"
        );
        std::process::exit(77);
    }
    for serial in &online {
        let (ok, dump, _) = adb(serial, &["shell", "dumpsys", "accessibility"]);
        if ok && !dump.contains("Ui Automation[") {
            return serial.clone();
        }
    }
    eprintln!(
        "Android emulator unavailable (exit 77): every online device ({online:?}) holds a foreign UiAutomation connection"
    );
    std::process::exit(77);
}

struct TempStage(PathBuf);

impl TempStage {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp stage dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct InstalledApk {
    serial: String,
    pkg: String,
}

impl Drop for InstalledApk {
    fn drop(&mut self) {
        let _ = adb(&self.serial, &["shell", "am", "force-stop", &self.pkg]);
        let _ = adb(&self.serial, &["uninstall", &self.pkg]);
    }
}

fn resolve_android_sdk() -> PathBuf {
    if let Some(sdk) =
        std::env::var_os("ANDROID_HOME").or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
    {
        return PathBuf::from(sdk)
            .canonicalize()
            .expect("canonical ANDROID_HOME");
    }
    let home = std::env::var_os("HOME").expect("HOME set");
    let default = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Android/sdk")
    } else {
        PathBuf::from(home).join("Android/Sdk")
    };
    default
        .canonicalize()
        .expect("canonical default Android SDK")
}

fn latest_versioned_dir(parent: &Path, prefix: &str) -> PathBuf {
    let mut dirs: Vec<(Vec<u32>, String, PathBuf)> = fs::read_dir(parent)
        .expect("read sdk subdir")
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = e.file_name().to_str()?.to_owned();
            let trimmed = name.strip_prefix(prefix)?;
            let parts = trimmed
                .split('.')
                .map(|seg| seg.parse::<u32>().ok())
                .collect::<Option<Vec<u32>>>()?;
            Some((parts, name, p))
        })
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    dirs.pop()
        .unwrap_or_else(|| panic!("no versioned dir in {}", parent.display()))
        .2
}

fn locate_kotlin_tools() -> (Option<PathBuf>, Option<PathBuf>, PathBuf) {
    let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
    let mut kotlinc: Option<PathBuf> = std::env::var_os("KOTLINC")
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    for cand in [
        PathBuf::from(
            "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
        ),
        home.join(".local/kotlinc/bin/kotlinc"),
    ] {
        if kotlinc.is_none() && cand.is_file() {
            kotlinc = Some(cand);
        }
    }
    if kotlinc.is_none() {
        if let Ok(out) = Command::new("which").arg("kotlinc").output() {
            if out.status.success() {
                let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
                if p.is_file() {
                    kotlinc = Some(p);
                }
            }
        }
    }

    let find_gradle_jar = |group_pkg: &str, prefix: &str| -> Option<PathBuf> {
        let base = home
            .join(".gradle/caches/modules-2/files-2.1")
            .join(group_pkg);
        let mut found = Vec::new();
        for ver in fs::read_dir(base).ok()?.flatten() {
            for hash in fs::read_dir(ver.path()).ok()?.flatten() {
                for f in fs::read_dir(hash.path()).ok()?.flatten() {
                    let name = f.file_name().to_string_lossy().into_owned();
                    if name.starts_with(prefix)
                        && name.ends_with(".jar")
                        && !name.ends_with("-sources.jar")
                        && !name.ends_with("-javadoc.jar")
                    {
                        found.push(f.path());
                    }
                }
            }
        }
        found.sort();
        found.pop()
    };

    let compiler_jar = if kotlinc.is_none() {
        find_gradle_jar(
            "org.jetbrains.kotlin/kotlin-compiler-embeddable",
            "kotlin-compiler-embeddable-",
        )
    } else {
        None
    };

    let stdlib = std::env::var_os("KOTLIN_STDLIB")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            kotlinc
                .as_ref()
                .and_then(|k| k.parent()?.parent())
                .map(|root| root.join("lib/kotlin-stdlib.jar"))
                .filter(|p| p.is_file())
        })
        .or_else(|| {
            let p = PathBuf::from(
                "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/lib/kotlin-stdlib.jar",
            );
            p.is_file().then_some(p)
        })
        .or_else(|| find_gradle_jar("org.jetbrains.kotlin/kotlin-stdlib", "kotlin-stdlib-"))
        .expect("locate kotlin-stdlib.jar");

    (kotlinc, compiler_jar, stdlib)
}

fn build_shipping_apk(root: &Path, stage: &Path) -> PathBuf {
    let app_dir = stage.join("bidi-probe-app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("app.contract"), BIDI_PROBE_APP).unwrap();
    fs::write(
        app_dir.join("app.json"),
        format!(r#"{{"name":"BiDiProbe","app":{{"name":"BiDiProbe","id":"{PKG}"}}}}"#),
    )
    .unwrap();
    let apk_path = stage.join("bidi-shipping.apk");
    let status = Command::new(root.join("android/hybrid/build.sh"))
        .arg(&app_dir)
        .args(["--out"])
        .arg(&apk_path)
        .args(["--pkg", PKG, "--name", "BiDiProbe", "--profile", "release"])
        .current_dir(root)
        .status()
        .expect("run android/hybrid/build.sh");
    assert!(status.success(), "android/hybrid/build.sh failed: {status}");
    apk_path
}

/// Repackage a signed probe APK reusing `libexact_android.so` and `assets/app.plan` from
/// `shipping_apk`, adding test-only `BidiProbeInstrumentation`, and optionally applying an
/// out-of-band seeded mutation to `ExactFieldHost.kt`.
fn repackage_instrumented_apk(
    root: &Path,
    sdk: &Path,
    stage: &Path,
    shipping_apk: &Path,
    label: &str,
    mutate_field_host: Option<&dyn Fn(&str) -> String>,
) -> PathBuf {
    let bt = latest_versioned_dir(&sdk.join("build-tools"), "");
    let platform = latest_versioned_dir(&sdk.join("platforms"), "android-");
    let android_jar = platform.join("android.jar");
    let (kotlinc, compiler_jar, stdlib) = locate_kotlin_tools();

    let work = stage.join(format!("repack-{label}"));
    let src_dir = work.join("src");
    let classes_dir = work.join("classes");
    let dex_dir = work.join("dex");
    let assets_dir = work.join("assets");
    let lib_dir = work.join("lib/arm64-v8a");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();
    fs::create_dir_all(&dex_dir).unwrap();
    fs::create_dir_all(&assets_dir).unwrap();
    fs::create_dir_all(&lib_dir).unwrap();

    // Extract assets/app.plan and lib/arm64-v8a/libexact_android.so from the shipping APK.
    let unzip_ok = Command::new("unzip")
        .current_dir(&work)
        .args(["-q", "-o"])
        .arg(shipping_apk)
        .args(["assets/app.plan", "lib/arm64-v8a/libexact_android.so"])
        .status()
        .expect("run unzip")
        .success();
    assert!(unzip_ok, "unzip failed extracting plan and .so");

    // Copy plain-app Kotlin sources out-of-band, applying optional seeded mutation.
    let kt_root = root.join("android/hybrid/app/src/main/java/exact/android");
    let mut kt_sources = Vec::new();
    for entry in fs::read_dir(&kt_root).expect("read kotlin dir") {
        let entry = entry.expect("kotlin dir entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".kt") || name == "Tier2Shaper.kt" {
            continue;
        }
        let dst = src_dir.join(&name);
        if name == "FieldLengthStub.kt" {
            fs::copy(kt_root.join("fields/FieldLength.kt"), &dst).expect("copy field limits");
        } else if name == "ExactFieldHost.kt" {
            let orig = fs::read_to_string(&path).expect("read ExactFieldHost.kt");
            let content = match mutate_field_host {
                Some(f) => f(&orig),
                None => orig,
            };
            fs::write(&dst, content).expect("write ExactFieldHost.kt");
        } else {
            fs::copy(&path, &dst).expect("copy kotlin source");
        }
        kt_sources.push(dst);
    }
    let instr_kt = src_dir.join("BidiProbeInstrumentation.kt");
    fs::write(&instr_kt, INSTRUMENTATION_KT).expect("write BidiProbeInstrumentation.kt");
    kt_sources.push(instr_kt);

    let cp = format!("{}:{}", android_jar.display(), stdlib.display());
    let compile_ok = if let Some(bin) = kotlinc {
        Command::new(bin)
            .args([
                "-jvm-target",
                "17",
                "-no-stdlib",
                "-no-reflect",
                "-classpath",
                &cp,
                "-d",
            ])
            .arg(&classes_dir)
            .args(&kt_sources)
            .status()
            .expect("run kotlinc")
            .success()
    } else {
        let cjar = compiler_jar.expect("kotlinc or kotlin-compiler-embeddable jar required");
        let kcp = format!("{}:{}", cjar.display(), stdlib.display());
        Command::new("java")
            .args(["-cp", &kcp, "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler"])
            .args([
                "-jvm-target",
                "17",
                "-no-stdlib",
                "-no-reflect",
                "-classpath",
                &cp,
                "-d",
            ])
            .arg(&classes_dir)
            .args(&kt_sources)
            .status()
            .expect("run K2JVMCompiler")
            .success()
    };
    assert!(compile_ok, "Kotlin compilation failed for {label}");

    let app_jar = work.join("app-classes.jar");
    let jar_ok = Command::new("jar")
        .args(["cf"])
        .arg(&app_jar)
        .args(["-C"])
        .arg(&classes_dir)
        .arg(".")
        .status()
        .expect("run jar")
        .success();
    assert!(jar_ok, "jar packaging failed for {label}");

    let d8_ok = Command::new(bt.join("d8"))
        .args(["--release", "--min-api", "29", "--lib"])
        .arg(&android_jar)
        .args(["--output"])
        .arg(&dex_dir)
        .arg(&app_jar)
        .arg(&stdlib)
        .status()
        .expect("run d8")
        .success();
    assert!(d8_ok, "d8 failed for {label}");

    let manifest_tmpl =
        fs::read_to_string(root.join("android/hybrid/app/src/main/AndroidManifest.xml"))
            .expect("read AndroidManifest.xml");
    let manifest_xml = manifest_tmpl
        .replace("EXACT_PACKAGE", PKG)
        .replace("EXACT_APP_NAME", "BiDiProbe")
        .replace(
            "</manifest>",
            &format!(
                "    <instrumentation\n        android:name=\"exact.android.BidiProbeInstrumentation\"\n        android:targetPackage=\"{PKG}\" />\n</manifest>"
            ),
        );
    let manifest_path = work.join("AndroidManifest.xml");
    fs::write(&manifest_path, manifest_xml).expect("write probe manifest");

    let unsigned = work.join("unsigned.apk");
    let aligned = work.join("aligned.apk");
    let signed = stage.join(format!("bidi-{label}.apk"));
    let aapt_ok = Command::new(bt.join("aapt2"))
        .args(["link", "-I"])
        .arg(&android_jar)
        .args(["--manifest"])
        .arg(&manifest_path)
        .args(["-A"])
        .arg(&assets_dir)
        .args(["-0", ".plan", "-o"])
        .arg(&unsigned)
        .status()
        .expect("run aapt2 link")
        .success();
    assert!(aapt_ok, "aapt2 link failed for {label}");

    let mut dex_names = Vec::new();
    for entry in fs::read_dir(&dex_dir).expect("read dex dir") {
        let entry = entry.expect("dex entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("classes") && name.ends_with(".dex") {
            fs::copy(entry.path(), work.join(&name)).expect("copy dex");
            dex_names.push(name);
        }
    }
    assert!(!dex_names.is_empty(), "d8 emitted no classes.dex");
    let mut zip_cmd = Command::new("zip");
    zip_cmd
        .current_dir(&work)
        .args([
            "-q",
            "-0",
            "-u",
            "unsigned.apk",
            "lib/arm64-v8a/libexact_android.so",
        ])
        .args(&dex_names);
    assert!(
        zip_cmd.status().expect("run zip").success(),
        "zip failed for {label}"
    );

    let align_ok = Command::new(bt.join("zipalign"))
        .args(["-f", "-P", "16", "4"])
        .arg(&unsigned)
        .arg(&aligned)
        .status()
        .expect("run zipalign")
        .success();
    assert!(align_ok, "zipalign failed for {label}");

    let keystore = root.join("target/android/debug.keystore");
    let sign_ok = Command::new(bt.join("apksigner"))
        .args(["sign", "--v1-signing-enabled", "false", "--ks"])
        .arg(&keystore)
        .args([
            "--ks-pass",
            "pass:android",
            "--ks-key-alias",
            "exact",
            "--key-pass",
            "pass:android",
            "--out",
        ])
        .arg(&signed)
        .arg(&aligned)
        .status()
        .expect("run apksigner")
        .success();
    assert!(sign_ok, "apksigner failed for {label}");
    signed
}

fn run_bidi_instrumentation(serial: &str, apk: &Path) -> (i32, String) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let _ = adb(serial, &["uninstall", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", apk.to_str().unwrap()]);
    assert!(ok, "adb install failed on {serial}: {out} {err}");
    let (ok, out, err) = adb(
        serial,
        &[
            "shell",
            "am",
            "instrument",
            "-w",
            &format!("{PKG}/exact.android.BidiProbeInstrumentation"),
        ],
    );
    assert!(
        ok,
        "am instrument invocation failed on {serial}: {out} {err}"
    );
    let code = out
        .lines()
        .find_map(|line| line.strip_prefix("INSTRUMENTATION_CODE:"))
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or_else(|| panic!("missing INSTRUMENTATION_CODE in output:\n{out}"));
    (code, out)
}

fn parse_bounds_center(xml: &str, resource_id: &str) -> Option<(i32, i32)> {
    let needle = format!("resource-id=\"{resource_id}\"");
    let at = xml.find(&needle)?;
    let tail = &xml[at..];
    let end = tail.find('>')?;
    let tag = &tail[..end];
    let b_at = tag.find("bounds=\"[")?;
    let b_rest = &tag[b_at + 9..];
    let b_end = b_rest.find('"')?;
    let raw = b_rest[..b_end].strip_suffix(']')?;
    let (lt, rb) = raw.split_once("][")?;
    let (l, t) = lt.split_once(',')?;
    let (r, b) = rb.split_once(',')?;
    let (l, t, r, b): (i32, i32, i32, i32) = (
        l.parse().ok()?,
        t.parse().ok()?,
        r.parse().ok()?,
        b.parse().ok()?,
    );
    Some(((l + r) / 2, (t + b) / 2))
}

// A busy device can report success without writing a dump. Never reuse an old screen.
fn await_screen<T>(serial: &str, label: &str, read: impl Fn(&str) -> Option<T>) -> T {
    let dump = r#"f=$(mktemp /data/local/tmp/exact-bidi.XXXXXX) || exit 1
trap 'rm -f "$f"' EXIT
uiautomator dump "$f" >&2 && test -s "$f" && cat "$f""#;
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let (ok, xml, err) = adb(serial, &["shell", dump]);
        if let Some(value) = ok.then(|| read(&xml)).flatten() {
            return value;
        }
        assert!(
            Instant::now() < until,
            "missing {label} on {serial}: {err} {xml}"
        );
        thread::sleep(Duration::from_millis(100));
    }
}

fn verify_outside_process_shipping_bidi(serial: &str, shipping_apk: &Path) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let _ = adb(serial, &["uninstall", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", shipping_apk.to_str().unwrap()]);
    assert!(ok, "shipping APK install failed on {serial}: {out} {err}");
    let (ok, out, err) = adb(
        serial,
        &[
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            &format!("{PKG}/exact.android.ExactActivity"),
        ],
    );
    assert!(ok, "shipping APK launch failed on {serial}: {out} {err}");

    let btn_id = format!("{PKG}:id/btn-update");
    let (bx, by) = await_screen(serial, &btn_id, |xml| parse_bounds_center(xml, &btn_id));
    let (ok, out, err) = adb(
        serial,
        &["shell", "input", "tap", &bx.to_string(), &by.to_string()],
    );
    assert!(ok, "adb input tap failed: {out} {err}");

    let bidi = "مرحبا Exact 99 שלום";
    let state = format!("text=\"State | v={bidi} | n=0 | first=\"");
    let field = format!("text=\"{bidi}\"");
    await_screen(serial, &state, |xml| {
        (xml.contains(&state) && xml.contains(&field)).then_some(())
    });
}

const FIRST_PREFIX: &str = "\u{0645}\u{0631}\u{062d}\u{0628}";
const MIXED_COMMIT: &str =
    "\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} Exact 42 \u{05e9}\u{05dc}\u{05d5}\u{05dd}";
const COLLAPSED: &str =
    "authoritative BiDi update clobbered mid-string selection: expected (6,11) got (19,19)";

fn caught_bidi_seed(output: &str) -> bool {
    let delivery = format!("mixed-direction delivery mismatch: State | v={MIXED_COMMIT} | n=");
    output.lines().any(|line| {
        let Some(errors) = line.strip_prefix("INSTRUMENTATION_RESULT: error=") else {
            return false;
        };
        let mut failures = errors.split(" ; ");
        failures.clone().any(|error| error == COLLAPSED)
            && failures.any(|error| {
                error
                    .strip_prefix(&delivery)
                    .and_then(|state| state.split_once(" | first="))
                    .is_some_and(|(count, first)| {
                        first == FIRST_PREFIX && count.parse::<u32>().is_ok_and(|n| n > 1)
                    })
            })
    })
}

#[test]
fn the_seed_requires_both_the_partial_edit_and_the_collapsed_selection() {
    let observed = format!("INSTRUMENTATION_RESULT: first_edit={FIRST_PREFIX}\nINSTRUMENTATION_RESULT: selection_after_update=19,19");
    assert!(!caught_bidi_seed(&observed));
    let prefix = "INSTRUMENTATION_RESULT: error=";
    let leak = format!(
        "mixed-direction delivery mismatch: State | v={MIXED_COMMIT} | n=4 | first={FIRST_PREFIX}"
    );
    let both = format!("{prefix}{leak} ; {COLLAPSED}");
    assert!(caught_bidi_seed(&both));
    assert!(!caught_bidi_seed(&format!("{prefix}{leak}")));
    assert!(!caught_bidi_seed(&format!("{prefix}{COLLAPSED}")));
    assert!(!caught_bidi_seed(&both.replace("n=4", "n=1")));
    assert!(!caught_bidi_seed(&both.replace("19,19", "6,11")));
    let complete = both.replace(
        &format!("first={FIRST_PREFIX}"),
        &format!("first={MIXED_COMMIT}"),
    );
    assert!(!caught_bidi_seed(&complete));
}

#[test]
#[ignore = "requires an attached Android emulator and Android SDK"]
fn android_rtl_bidi_composition_and_selection_witnesses() {
    let serial = pick_available_device();
    let root = repo_root();
    let sdk = resolve_android_sdk();
    let stage = TempStage::new("exact-android-bidi-defect");
    let _cleanup = InstalledApk {
        serial: serial.clone(),
        pkg: PKG.to_owned(),
    };

    // 1. Build real shipping ARM64 release APK via android/hybrid/build.sh (passing verify-hybrid)
    //    and verify outside-process uiautomator observes mixed Arabic/Latin/Hebrew text live.
    let shipping_apk = build_shipping_apk(&root, stage.path());
    verify_outside_process_shipping_bidi(&serial, &shipping_apk);

    // 2. Unseeded probe APK: verify mixed Arabic/Hebrew/Latin atomic batch composition, exact
    //    JNI UTF-16 delivery count, and mid-string BiDi selection preservation across engine
    //    updates through the real ExactEditText InputConnection on the live emulator.
    let unseeded_apk =
        repackage_instrumented_apk(&root, &sdk, stage.path(), &shipping_apk, "unseeded", None);
    let (code, output) = run_bidi_instrumentation(&serial, &unseeded_apk);
    assert_eq!(
        code, -1,
        "unseeded RTL/BiDi instrumentation failed (code={code}):\n{output}"
    );
    let replaced =
        "\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} App 99 \u{05e9}\u{05dc}\u{05d5}\u{05dd}";
    let expected_final = format!(
        "INSTRUMENTATION_RESULT: final_state=State | v={replaced}!? 日本語 | n=7 | first={MIXED_COMMIT}"
    );
    assert!(
        output.lines().any(|line| line == expected_final),
        "unseeded instrumentation output missing final BiDi state {expected_final:?}:\n{output}"
    );

    // 3. Seeded probe APK (out-of-band ExactFieldHost.kt mutation): re-introduce the mid-batch
    //    commit leak and unconditional end-of-field selection clobbering, then confirm the same
    //    live Android emulator probe catches and refuses both regressions.
    let seeded_apk = repackage_instrumented_apk(
        &root,
        &sdk,
        stage.path(),
        &shipping_apk,
        "seeded",
        Some(&|src: &str| {
            let a = "if (edit is ExactEditText && edit.inImeBatchEdit) return true";
            let b = "if (!inImeBatchEdit) onCompositionChanged?.invoke()";
            let c = "edit.inImeBatchEdit || (s != null";
            let d = "edit.setSelection(selection.first, selection.second)";
            assert!(src.contains(a), "anchor a missing");
            assert!(src.contains(b), "anchor b missing");
            assert!(src.contains(c), "anchor c missing");
            assert!(src.contains(d), "anchor d missing");
            src.replacen(a, "", 1)
                .replace(b, "onCompositionChanged?.invoke()")
                .replacen(c, "(s != null", 1)
                .replacen(d, "edit.setSelection(value.length)", 1)
        }),
    );
    let (seeded_code, seeded_output) = run_bidi_instrumentation(&serial, &seeded_apk);
    assert_eq!(
        seeded_code, 0,
        "seeded RTL/BiDi regression unexpectedly passed (code={seeded_code}):\n{seeded_output}"
    );
    assert!(
        caught_bidi_seed(&seeded_output),
        "seeded failure did not catch both BiDi batch leak and selection clobber:\n{seeded_output}"
    );

    eprintln!();
    eprintln!(
        "seed refused: android-rtl-bidi-composition :: mixed-direction composition leaked mid-batch commit and clobbered BiDi selection"
    );
}
