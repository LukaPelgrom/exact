//! Runs shell functions of `build.sh` with stand-in tools and files. Together the tests whose names
//! contain `packaged` exceed the 3.5 s measurement limit of a blocking unit, so they run hourly.

#[cfg(unix)]
#[test]
fn packaged_native_library_must_match_the_link_recipe() {
    let script = include_str!("../build.sh");
    let start = script.find("android_recipe() {").unwrap();
    let end = script[start..].find("\nout_apk=").unwrap();
    let helper = &script[start..start + end];
    let probe = format!(
        r#"set -eu
{helper}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
printf api > "$stage/jni.map"
printf original > "$stage/core-links.rs"
printf library > "$stage/libexact_android.so"
profile=host-dev
api_level=29
rustflags="--cfg exact_native"
cargo_feature_flags=app-modules
links="$stage/core-links.rs"
rec() {{ android_recipe "$stage/libexact_android.so"; }}
expected=$(rec)
test -n "$expected"
test "$expected" = "$(rec)"
test "$expected" != "$(profile=release rec)"
test "$expected" != "$(api_level=30 rec)"
test "$expected" != "$(rustflags=other rec)"
test "$expected" != "$(cargo_feature_flags=other rec)"
portable=$(links="" rec)
test "$portable" != "$expected"
printf other > "$stage/core-links.rs"
test "$portable" = "$(links="" rec)"
test "$portable" != "$(links="" rustflags=other rec)"
printf original > "$stage/core-links.rs"
mkdir -p "$stage/hosts/$expected" "$stage/hosts/other"
cp "$stage/libexact_android.so" "$stage/hosts/$expected/"
printf unrelated > "$stage/hosts/other/libexact_android.so"
select_android_library "$stage/hosts" "$stage/selected"
cmp "$stage/selected" "$stage/libexact_android.so"
if profile=release select_android_library "$stage/hosts" "$stage/wrong"; then exit 1; fi
printf changed > "$stage/hosts/$expected/libexact_android.so"
if select_android_library "$stage/hosts" "$stage/wrong"; then exit 1; fi
for file in jni.map core-links.rs libexact_android.so; do
    cp "$stage/$file" "$stage/save"
    printf changed > "$stage/$file"
    test "$expected" != "$(rec)"
    mv "$stage/save" "$stage/$file"
done
"#
    );
    assert!(std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .status()
        .unwrap()
        .success());
}

#[test]
fn apk_contract_build_selects_android_package_admission() {
    let script = include_str!("../build.sh").replace("\\\n", " ");
    let command = script
        .lines()
        .find_map(|line| line.split_once("host_tool contract"))
        .unwrap()
        .1;
    let args: Vec<_> = command.split_whitespace().collect();
    assert_eq!(args.first(), Some(&"build"));
    assert!(args.windows(2).any(|pair| pair == ["--target", "android"]));
}

#[cfg(unix)]
#[test]
fn document_activity_selection_follows_the_staged_manifest() {
    let script = include_str!("../build.sh");
    let (_, cases) = script.split_once("case \"$base\" in").unwrap();
    let (cases, _) = cases.split_once("esac").unwrap();
    let stage = std::env::temp_dir().join(format!("exact-document-{}", std::process::id()));
    let probe = format!(
        r#"host_dir=host
base=ExactDocumentActivityStub.kt
f="$host_dir/$base"
case "$base" in{cases}esac
printf '%s' "$f""#
    );
    let select = || {
        let out = std::process::Command::new("/bin/sh")
            .args(["-eu", "-c", &probe])
            .env("nv_stage", &stage)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    std::fs::create_dir(&stage).unwrap();
    std::fs::create_dir(stage.join("src")).unwrap();
    let plain = select();
    std::fs::write(stage.join("src/document-activity"), "").unwrap();
    let document = select();
    std::fs::remove_dir_all(stage).unwrap();
    assert_eq!(plain, "host/ExactDocumentActivityStub.kt");
    assert_eq!(document, "host/window/ExactDocumentActivity.kt");
}

#[cfg(unix)]
#[test]
fn hybrid_link_keeps_the_version_script_path_in_one_argument() {
    let script = include_str!("../build.sh");
    let helper = &script[script.find("run_locked_cdylib_build() {").unwrap()..];
    let helper = &helper[..helper.find("\n}").unwrap() + 2];
    let play = &script[..script.find("\nrun_locked_cdylib_build()").unwrap()];
    let play = &play[play.rfind("\nif [ -n \"$play_input\" ]").unwrap()..];
    let flags = &script[script
        .find("rustflags=\"--cfg exact_android_canvas")
        .unwrap()..script.find("\nlink_extra_flags=").unwrap()];
    let builds = script
        .split("\n    (\n")
        .filter_map(|block| block.split_once("\n    )"))
        .filter(|(block, _)| block.contains("run_locked_cdylib_build "))
        .map(|(block, _)| block.replace("cargo build ", "python3 probe.py "))
        .collect::<Vec<_>>();
    assert_eq!(builds.len(), 3);
    let probe = format!(
        r#"set -e
{helper}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cd -P "$stage"
stage=$PWD
root="$stage/Project SDK, copy"
storage="$root/target/android"
mkdir -p "$storage" unstripped
has_native_views=0
has_local_calls=0
{flags}
set -u
android_lock="$storage/android.lock"
world_lock="$storage/world.lock"
pkg=test
clang=clang
ar_bin=ar
links=""
cat >probe.py <<'PY'
import json, os, sys
from pathlib import Path
encoded = os.environ.get("CARGO_ENCODED_RUSTFLAGS")
flags = encoded.split("\x1f") if encoded is not None else os.environ["RUSTFLAGS"].split()
play = bool(os.environ["play_input"])
if ("link-arg=-Wl,--build-id=sha1" in flags) != play or (
        os.environ.get("CARGO_PROFILE_RELEASE_DEBUG") == "line-tables-only") != play:
    sys.exit("Play needs build IDs and debug lines in both native libraries")
maps = [f for f in flags if "--version-script" in f]
if "--profile" in sys.argv:
    path = Path.cwd() / "Project SDK, copy/target/android/jni.map"
    arg = f"link-arg=--version-script={{path}}"
    if maps != [arg] or flags[-4:] != ["-C", "link-arg=-Xlinker", "-C", arg]:
        sys.exit(f"incorrect JNI map arguments: {{maps!r}}")
    web = sys.argv[sys.argv.index("--profile")+1] == "web"
    if (("panic=immediate-abort" in flags) != web or ("-Zunstable-options" in flags) != web
            or "exact_native" not in flags):
        sys.exit(f"incorrect Android flags: {{flags!r}}")
elif maps or "exact_baked_shaders" not in flags or "link-arg=-Wl,-z,max-page-size=16384" not in flags:
    sys.exit(f"incorrect surface flags: {{flags!r}}")
Path("library.so").touch()
print(json.dumps(dict(reason="compiler-artifact", target=dict(crate_types=["cdylib"]), filenames=["library.so"])))
PY
export play_input=""
profile=web
({})
export CARGO_ENCODED_RUSTFLAGS="--cfg=inherited"
profile=release
play_input="$stage/play"
use_core=1
allow_cleartext=0
origin_set=0
world_game=plant-life
{play}
({})
({})
"#,
        builds[0], builds[1], builds[2]
    );
    let out = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .args(["-c", &probe])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[test]
fn hybrid_build_script_handles_relative_out_paths_and_isolates_rustflags() {
    use std::process::Command;

    let script = include_str!("../build.sh");
    let stage = script[script.find("out_dir=$(dirname").unwrap()..]
        .split_once("\n\n")
        .unwrap()
        .0;
    let (_, publish) = script
        .rsplit_once("host_tool exact-android-tool \"$@\"\n")
        .unwrap();
    let tmp = std::env::temp_dir().join(format!("exact-hybrid-out-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let spaced = tmp.join("work dir");
    std::fs::create_dir_all(&spaced).unwrap();
    let expected = spaced.canonicalize().unwrap().join("rel/sub/app.apk");
    let probe = format!(
        r#"set -eu
root={tmp:?}
storage="$root/target/android"
export_kit=""
ln -s . alias
out_apk=alias/rel/sub/app.apk
{stage}
printf x > "$stage/classes/A.class"
(cd "$stage/classes" && zip -q -r "$stage/app-classes.jar" .)
test -f "$stage/app-classes.jar"
host_dex() {{ touch "$stage/attempted"; return 1; }}
touch "$stage/dex-key" "$stage/dex/classes.dex" "$stage/lib/arm64-v8a/libexact_android.so"
printf verified > "$stage/signed.apk"
{publish}
test -f "$stage/attempted"
test "$(cat "$out_apk")" = verified
printf '%s' "$out_apk"
"#
    );
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(&probe)
        .current_dir(&spaced)
        .output()
        .expect("run /bin/sh relative --out check");
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "a failed cache write must still publish to the relative output path: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.lines().last(), expected.to_str());

    // Verify every run_locked_cdylib_build block in build.sh runs in a subshell so exported
    // Android RUSTFLAGS do not leak into subsequent host cargo invocations under POSIX /bin/sh.
    let lines: Vec<&str> = script.lines().collect();
    let mut blocks = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("run_locked_cdylib_build ") {
            blocks += 1;
            let open = (0..idx)
                .rev()
                .find(|&i| lines[i].trim() == "(")
                .expect("run_locked_cdylib_build must sit inside a (...) subshell");
            let close = (idx + 1..lines.len())
                .find(|&i| lines[i].trim() == ")")
                .expect("subshell around run_locked_cdylib_build must close");
            let body: String = lines[open..=close]
                .iter()
                .map(|l| {
                    if l.trim().starts_with("run_locked_cdylib_build ") {
                        "        run_locked_cdylib_build"
                    } else if l.trim().starts_with("cargo build")
                        || l.trim().starts_with("--")
                        || l.trim().starts_with("-p ")
                        || l.trim().starts_with("-Z ")
                    {
                        ""
                    } else {
                        *l
                    }
                })
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let exports = |body: &str| {
                let probe = format!(
                    "set -eu\nroot=/tmp\npkg=org.exact.app\nclang=fake-clang\nar_bin=fake-ar\nrustflags='-C link-arg=-Wl,--gc-sections'\nrun_locked_cdylib_build() {{ :; }}\n{body}\nprintf '%s' \"${{RUSTFLAGS:-}}\"\n"
                );
                let out = Command::new("/bin/sh")
                    .env_remove("RUSTFLAGS")
                    .arg("-c")
                    .arg(probe)
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                out.stdout
            };
            assert!(
                exports(&body).is_empty(),
                "Android RUSTFLAGS leaked out of subshell block #{blocks}"
            );
            // Removing the subshell must leak the flags.
            let unisolated = body
                .lines()
                .filter(|l| !matches!(l.trim(), "(" | ")"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !exports(&unisolated).is_empty(),
                "seeded unisolated export must visibly leak RUSTFLAGS"
            );
        }
    }
    assert_eq!(
        blocks, 3,
        "expected 3 isolated run_locked_cdylib_build subshell blocks in android/hybrid/build.sh"
    );
}

#[cfg(unix)]
#[test]
fn kotlin_launchers_preserve_the_classpath_and_development_jvm_flags() {
    let script = include_str!("../build.sh");
    let function = |name: &str| {
        let body = &script[script.find(name).unwrap()..];
        &body[..body.find("\n}\n").unwrap() + 2]
    };
    let launch = function("app_java() {");
    let compile = function("compile_kotlin() {");
    let probe = format!(
        r#"set -eu
{launch}
{compile}
java() {{
    if [ "$3" = -version ]; then return "$unsupported"; fi
    printf '<%s>' "$@"
}}
installed() {{ printf '<%s>' kotlinc "$@"; }}
kotlinc=installed
kotlin_compiler_jar=""
args() {{ compile_kotlin "$1" -classpath 'library path' 'App file.kt'; }}
common='<-jvm-target><17><-no-stdlib><-no-reflect><-classpath><library path><App file.kt>'
test "$(args java)" = "<kotlinc>$common"
test "$(args app_java)" = "<kotlinc>$common"

kotlin_compiler_jar='compiler path'
kotlin_compiler_cp="$kotlin_compiler_jar:library path"
plain="<-cp><$kotlin_compiler_cp><org.jetbrains.kotlin.cli.jvm.K2JVMCompiler>$common"
test "$(args java)" = "$plain"
profile=host-dev
has_native_views=1
has_local_calls=0
unsupported=0
fast="<-XX:TieredStopAtLevel=1><-XX:+UseSerialGC>$plain"
test "$(args app_java)" = "$fast"
has_native_views=0
test "$(args app_java)" = "$plain"
has_local_calls=1
test "$(args app_java)" = "$fast"
unsupported=1
test "$(args app_java)" = "$plain"
unsupported=0
for profile in release web; do test "$(args app_java)" = "$plain"; done
"#
    );
    assert!(std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .status()
        .unwrap()
        .success());
}

#[cfg(unix)]
#[test]
fn android_build_selects_matching_tools_or_reports_the_install_command() {
    let script = include_str!("../build.sh");
    let start = script.find("require_build_tools() {").expect("tool checks");
    let end = start + script[start..].find("\nrequire_build_tools\n").unwrap();
    let checks = &script[start..end];
    let selection = script[script.find("\nkotlinc=").unwrap()..start]
        .replace("/Applications/Android Studio.app", "$root/Studio");
    let tmp = std::env::temp_dir().join(format!("exact-hybrid-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Use only paths in this fixture, even on hosts with Android Studio installed.
    let probe = format!(
        r#"set -eu
root=$(pwd -P)
sdk="$root/sdk"
api_level=29
build_tools="$sdk/build-tools"
clang="$sdk/ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang"
{checks}
refused() {{
    if ("$1") 2> err; then exit 1; else test $? = 2; fi
    if ! grep -qF "$2" err; then
        echo "$1 did not report '$2' on stderr" >&2
        exit 1
    fi
}}
refused require_build_tools "sdkmanager 'build-tools;37.0.0'"
refused require_ndk "sdkmanager 'ndk;27.1.12297006'"
api_level=36 refused require_ndk "host.android.minSdkVersion"
mkdir tools
for tool in aapt2 clang kotlinc; do printf '#!/bin/sh\n' > "tools/$tool"; chmod +x "tools/$tool"; done
build_tools="$root/tools"
refused require_build_tools "zipalign"
cp tools/aapt2 tools/zipalign
refused require_build_tools "apksigner"
cp tools/aapt2 tools/apksigner
require_build_tools
require_d8() {{ require_build_tools d8; }}
refused require_d8 "d8"
cp tools/aapt2 tools/d8
require_d8
clang="$root/tools/clang"
require_build_tools
require_ndk

select_kotlin() {{
    {selection}
}}
HOME="$root/cache only"
unset KOTLINC KOTLIN_STDLIB
studio="$root/Studio/Contents/plugins/Kotlin/kotlinc"
pinned="$root/pinned Kotlin"
for dist in "$studio" "$pinned"; do
    mkdir -p "$dist/bin" "$dist/lib"
    cp tools/kotlinc "$dist/bin/"
    touch "$dist/lib/kotlin-stdlib.jar"
done
select_kotlin
test "$kotlin_stdlib" = "$studio/lib/kotlin-stdlib.jar"
ln -s "$pinned/bin/kotlinc" pinned
KOTLINC="$root/pinned"
select_kotlin
test "$kotlin_stdlib" = "$pinned/lib/kotlin-stdlib.jar"
KOTLIN_STDLIB="$studio/lib/kotlin-stdlib.jar"
select_kotlin
test "$kotlin_stdlib" = "$KOTLIN_STDLIB"

cache="$HOME/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin"
compiler=kotlin-compiler-embeddable
cached_jar() {{
    mkdir -p "$cache/$1/$2/hash"
    touch "$cache/$1/$2/hash/$1-$2$3.jar"
}}
cached_jar "$compiler" 2.2.9 ""
cached_jar "$compiler" 2.2.10 ""
cached_jar "$compiler" 2.3.0 "-sources"
cached_jar kotlin-stdlib 2.2.10 "-sources"
cached_jar kotlin-stdlib 2.3.0 ""
mkdir bin
for tool in sort head grep mkdir touch dirname; do
    ln -s "$(command -v "$tool")" "bin/$tool"
done
PATH="$root/bin"
KOTLINC="$root/absent"
select_kotlin
require_kotlin
test "$kotlin_compiler_jar" = "$cache/$compiler/2.2.10/hash/$compiler-2.2.10.jar"
test "$kotlin_stdlib" = "$KOTLIN_STDLIB"
unset KOTLIN_STDLIB
select_kotlin
refused require_kotlin "put kotlinc on PATH"
PATH="$root/tools:$root/bin"
select_kotlin
refused require_kotlin "set KOTLINC and KOTLIN_STDLIB"

cached_jar kotlin-stdlib 2.2.9 ""
# A shim on PATH has no library of its own.
for PATH in "$root/bin" "$root/tools:$root/bin"; do
    select_kotlin
    require_kotlin
    test "$kotlin_compiler_jar" = "$cache/$compiler/2.2.9/hash/$compiler-2.2.9.jar"
    test "$kotlin_stdlib" = "$cache/kotlin-stdlib/2.2.9/hash/kotlin-stdlib-2.2.9.jar"
    test "$kotlin_compiler_cp" = "$kotlin_compiler_jar:$kotlin_stdlib"
done
# A shim can redirect compilation to a cache shared with older projects.
cached_jar kotlin-script-runtime 1.6.10 ""
cached_jar kotlin-reflect 1.0.0 ""
cached_jar kotlin-reflect 1.6.10 ""
cached_jar kotlin-reflect 2.2.9 "-sources"
select_kotlin
pair="$kotlin_compiler_jar:$kotlin_stdlib"
test "$kotlin_compiler_cp" = "$pair:$cache/kotlin-reflect/1.6.10/hash/kotlin-reflect-1.6.10.jar"
cached_jar kotlin-script-runtime 2.2.9 ""
cached_jar kotlin-reflect 2.2.9 ""
cached_jar kotlin-reflect 2.2.10 ""
select_kotlin
runtime="$cache/kotlin-script-runtime/2.2.9/hash/kotlin-script-runtime-2.2.9.jar"
test "$kotlin_compiler_cp" = "$pair:$runtime:$cache/kotlin-reflect/2.2.9/hash/kotlin-reflect-2.2.9.jar"
KOTLIN_STDLIB="$pinned/lib/kotlin-stdlib.jar"
select_kotlin
require_kotlin
test -z "$kotlin_compiler_jar"
test "$kotlinc" = "$root/tools/kotlinc"
test "$kotlin_stdlib" = "$KOTLIN_STDLIB"
"#
    );
    let result = std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .current_dir(&tmp)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(tmp);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(unix)]
#[test]
fn packaged_host_classes_reject_stale_or_damaged_products() {
    let script = include_str!("../build.sh");
    let start = script
        .find("host_product() {")
        .expect("host archive boundary");
    let end = script[start..].find("\n}\n").unwrap();
    let cache = &script[start..start + end + 2];
    let tmp = std::env::temp_dir().join(format!("exact-host-classes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Use the real shell function with stand-in files. No SDK or compiler runs in this test.
    let probe = format!(
        r#"set -eu
root=$PWD
stage="$root/with space"
nv_stage="$root/modules"
mkdir -p target/android android/hybrid "$stage" "$nv_stage" jdk/bin jdk/lib
export JAVA_HOME="$root/jdk" PATH="$root/jdk/bin:$PATH"
touch jdk/bin/java jdk/bin/javac jdk/lib/modules android/hybrid/build.sh
chmod +x jdk/bin/java jdk/bin/javac
world_game=""
kotlin_compiler_cp="$root/compiler.jar"
kotlinc=""
android_jar="$root/android.jar"
kotlin_stdlib="$root/kotlin.jar"
r8_jar="$root/r8.jar"
api_level=29
touch Host.kt compiler.jar android.jar kotlin.jar
printf '%s\0' "$root/Host.kt" > "$stage/kt-sources.list"
printf host > "$stage/app-classes.jar"
printf api > "$nv_stage/exact-native-api.jar"
{cache}
miss() {{
    if host_product classes load; then echo "unexpected reuse for $1" >&2; exit 1; fi
}}
miss cold
host_product classes save
mkdir -p "$stage/dex" android/hybrid/app
touch r8.jar android/hybrid/app/proguard-rules.pro android/hybrid/app/proguard-ibex.pro android/hybrid/app/proguard-hrefs.pro
printf dex > "$stage/dex/classes.dex"
if host_product dex load; then exit 1; fi
host_product dex save
host_product dex load
if api_level=30 host_product dex load; then echo "reused API 29 DEX" >&2; exit 1; fi
api_level=30 host_product classes load
printf modified > "$nv_stage/provider.kt"
printf shifted > "$nv_stage/R.jar"
printf old > "$stage/app-classes.jar"
printf old > "$nv_stage/exact-native-api.jar"
host_product classes load
test "$(cat "$stage/app-classes.jar")" = host
test "$(cat "$nv_stage/exact-native-api.jar")" = api
for file in Host.kt compiler.jar android.jar kotlin.jar jdk/lib/modules android/hybrid/build.sh; do
    printf changed > "$file"
    miss "$file"
    : > "$file"
    host_product classes load
done
(JAVA_TOOL_OPTIONS=-Xmx256m miss untracked)
touch World.java
printf '%s\0' "$root/World.java" > "$stage/java-sources.list"
miss java-added
host_product classes save
host_product classes load
printf changed > World.java
miss java-source
: > World.java
printf damaged >> target/android/host.classes
miss damaged
printf changed > Host.kt
if host_product classes save; then exit 1; fi
miss concurrent
"#
    );
    let result = std::process::Command::new("/bin/sh")
        .args(["-c", &probe])
        .current_dir(&tmp)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(tmp);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(unix)]
#[test]
fn product_selection_requires_complete_metadata_and_a_fixed_plan() {
    let build = include_str!("../build.sh");
    let section = |start, end| {
        build
            .split_once(start)
            .unwrap()
            .1
            .split_once(end)
            .unwrap()
            .0
    };
    let metadata = section("> \"$stage/providers.meta\"\n", "api_level=");
    let fonts = section("has_scene_admission=0\n", "if [ \"$has_clock\"");
    let selection = section("links=\"\"\nstub_gestures=0\n", "sysroot=\"\"");
    let probe = format!(
        r#"set -eu
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app_dir=$stage
use_core=1
has_ibc=0
has_pan=0
has_native_views=0
has_local_calls=0
has_color_scheme=0
has_accent_color=0
has_caret_color=0
has_images=0
has_image_events=0
case "$3" in
    image) has_images=1 ;;
    image-events) has_images=1; has_image_events=1 ;;
esac
has_fonts=0
has_font_typography=0
has_text_box=0
has_text_decoration=0
has_scene_admission=0
material_sp=0
has_tier2=0
force_tier2=0
has_markdown=0
host_tool() {{ :; }}
printf '%s\n' single_line_inputs=0 keyboard=0 child_order=0 field_length=0 viewport_scheme=0 "$1" "$2" "$4" > "$stage/providers.meta"
{metadata}
if [ "$3" = font ]; then
    mkdir -p "$stage/assets/fonts"
    touch "$stage/assets/fonts/Book.ttf"
fi
if [ "$3" = caret ]; then has_caret_color=1; fi
case "$3" in
    field|scoped) has_keyboard=1 ;;
esac
case "$3" in
    scheme|scoped) has_color_scheme=1 ;;
esac
{fonts}
links=""
stub_gestures=0
{selection}
echo "$stub_gestures $rustflags"
"#
    );
    let select = |profile, root, gestures, assets, backdrop| {
        std::process::Command::new("/bin/sh")
            .args(["-c", &probe, "build", root, gestures, assets, backdrop])
            .env("profile", profile)
            .output()
            .unwrap()
    };
    let plain = "material_backdrop=0";
    let glass = "material_backdrop=1";
    for (profile, assets, backdrop, expected) in [
        (
            "release",
            "",
            plain,
            [true, true, true, false, false, false, false, false],
        ),
        (
            "host-dev",
            "",
            plain,
            [false, false, false, false, false, false, false, true],
        ),
        (
            "release",
            "font",
            plain,
            [false, true, true, true, false, false, false, false],
        ),
        (
            "release",
            "caret",
            plain,
            [true, true, true, false, false, true, true, false],
        ),
        (
            "host-dev",
            "",
            glass,
            [false, false, false, false, true, false, false, true],
        ),
    ] {
        let out = select(profile, "text_root=1", "gestures=0", assets, backdrop);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let flags = String::from_utf8(out.stdout).unwrap();
        assert_eq!(flags.starts_with("1 "), expected[2], "{flags}");
        let names = [
            "exact_text_root",
            "exact_no_markdown",
            "exact_no_gestures",
            "exact_typography",
            "exact_material_backdrop",
            "exact_scene_admission",
            "exact_caret_color",
            "exact_field_length",
        ];
        assert_eq!(
            names.map(|name| flags.split_whitespace().any(|arg| arg == name)),
            expected,
            "{profile} {assets}"
        );
    }
    for assets in ["image", "image-events"] {
        let out = select("release", "text_root=0", "gestures=0", assets, plain);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let flags = String::from_utf8(out.stdout).unwrap();
        assert!(flags.contains("--cfg exact_core_product "));
        assert!(flags.contains("--cfg exact_canvas_images "));
        assert_eq!(
            flags.contains("--cfg exact_android_image_events "),
            assets == "image-events"
        );
    }
    for assets in ["field", "scheme", "scoped"] {
        let out = select("release", "text_root=1", "gestures=0", assets, plain);
        assert!(out.status.success());
        let flags = String::from_utf8(out.stdout).unwrap();
        assert_eq!(flags.contains("exact_field_scheme"), assets == "scoped");
    }
    for (root, gestures, backdrop, key) in [
        ("text_root=1", "", plain, "gestures"),
        ("", "gestures=0", plain, "text_root"),
        ("text_root=1", "gestures=0", "", "material_backdrop"),
    ] {
        let out = select("release", root, gestures, "", backdrop);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains(key));
    }
}
