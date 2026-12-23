#![cfg(target_os = "macos")]
//! Compare the worker with fresh Core Text measurements across width changes.
//! Count misses at the Mac label hook and exercise the default worker when it declines.

use std::{fs, path::PathBuf, process::Command};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn worker_single_line_cache_matches_uncached_coretext_bit_for_bit() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!(
        "exact-coretext-single-line-test-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    let ctm = fs::read_to_string(root.join("apple/worker/CoreTextMeasure.swift"))
        .expect("read CoreTextMeasure.swift");
    let cut1 = ctm
        .find("private final class WorkerHostAssocKey")
        .expect("WorkerHostAssocKey marker");
    let cut2 = ctm
        .find("func createWorkerCoreTextContext")
        .expect("createWorkerCoreTextContext marker");
    fs::write(
        dir.join("CoreTextMeasure.swift"),
        format!("{}\n{}", &ctm[..cut1], &ctm[cut2..]),
    )
    .expect("write CoreTextMeasure.swift");

    let txt =
        fs::read_to_string(root.join("host/macos/swift/Text.swift")).expect("read Text.swift");
    let cut3 = txt
        .find("struct MacLabelText")
        .expect("MacLabelText marker");
    fs::write(dir.join("TextMeasure.swift"), &txt[..cut3]).expect("write TextMeasure.swift");

    fs::write(dir.join("bridge.h"), exact_scene::TYPOGRAPHY_C_HEADER).unwrap();

    fs::write(dir.join("Scene.swift"), exact_scene::TYPOGRAPHY_SWIFT).unwrap();
    fs::copy(
        root.join("host/macos/swift/TextBox.swift"),
        dir.join("TextBox.swift"),
    )
    .unwrap();
    let harness = r#"import AppKit
import CoreText
import Foundation

final class SessionView: NSView {}
class MacTextBase: NSView {
  var bitmapHeight: CGFloat { bounds.height }
  func invalidateDisplay() {}
  func clearDisplay() {}
}
@inline(__always) func macWhitespaceIsPre(_ raw: UInt32) -> Bool {
  raw == SceneKernelWhiteSpace.pre.rawValue || raw == SceneKernelWhiteSpace.prewrap.rawValue
}
@inline(__always) func macWhitespaceIsPreLine(_ raw: UInt32) -> Bool {
  raw == SceneKernelWhiteSpace.preline.rawValue
}
@inline(__always) func macWhitespaceIsNowrap(_ raw: UInt32) -> Bool {
  raw == SceneKernelWhiteSpace.nowrap.rawValue
}
@inline(__always) func macWhitespaceWraps(_ raw: UInt32) -> Bool {
  !macWhitespaceIsNowrap(raw) && raw != SceneKernelWhiteSpace.pre.rawValue
}
@inline(__always) func resolveMacCustomFont(
  _: SessionView?, _: UInt32, _: CGFloat, _: UInt32, _: UInt32, _: UInt32
) -> NSFont? { nil }

let genericPreview = String(repeating: "a", count: 257)
let genericTitle = "日本語の見出し"
var macLabelCalls = 0
var normalized = 0
func workerTextAdvance(_: WorkerCoreTextMeasurer, _ width: CGFloat) -> CGFloat { width }
func workerLabelText(_: WorkerCoreTextMeasurer, _ text: String, _ whitespace: UInt32) -> String? {
  normalized += 1
  return text == genericPreview || text == genericTitle ? nil : normalizeMacWhitespace(text, whitespace: whitespace)
}
func workerSingleLabel(
  _: WorkerCoreTextMeasurer, _ text: String, _ label: CFAttributedString, _ font: CTFont,
  _ spacing: Float, _ width: CGFloat, _ clamp: Int, _ lineHeight: CGFloat?, _ alphabetic: Bool
) -> (metrics: ExactSceneMetrics, singleLineAdvance: CGFloat?)? {
  macLabelCalls += 1
  if text == genericPreview || text == genericTitle { return nil }
  return measureMacLabel(
    text, label as NSAttributedString, font: font, spacing: spacing, width: width, clamp: clamp,
    lineHeight: lineHeight, alphabetic: alphabetic)
}
func workerTextFrame(
  _: WorkerCoreTextMeasurer, _ text: CFAttributedString, _ width: CGFloat, _ clamp: Int
) -> CTFrame {
  macTextFrame(text as NSAttributedString, width: width, clamp: clamp).0
}

func bitsEq(_ a: ExactSceneMetrics, _ b: ExactSceneMetrics) -> Bool {
  a.width.bitPattern == b.width.bitPattern
    && a.height.bitPattern == b.height.bitPattern
    && a.baseline.bitPattern == b.baseline.bitPattern
}

let cached = WorkerCoreTextMeasurer()

func runOne(
  _ measurer: WorkerCoreTextMeasurer, _ text: String, size: Float, weight: UInt32, family: UInt32,
  slant: UInt32, spacing: Float, lh: Float?, ws: UInt32, clamp: UInt32, offer: Float, trim: Bool = false
) -> ExactSceneMetrics {
  let utf8 = Array(text.utf8)
  var style = ExactSceneResolvedStyle()
  style.size = size
  style.weight = weight
  style.family = family
  style.slant = slant
  style.spacing = spacing
  if let lh {
    style.line_height = lh
    style.line_height_set = 1
  }
  var run = ExactSceneMeasureRun()
  run.style = style
  run.text_offset = 0
  run.text_count = UInt32(utf8.count)
  var para = ExactSceneMeasureParagraph()
  if trim {
    para.trim = SceneKernelTextBoxTrim.trimend.rawValue
    para.edge = SceneKernelTextBoxEdge.textalphabetic.rawValue
  }
  para.strut = style
  para.whitespace = ws
  para.clamp = clamp
  return utf8.withUnsafeBufferPointer { buf in
    withUnsafePointer(to: run) { rp in
      measurer.measure(UnsafeBufferPointer(start: rp, count: 1), para, buf, offer)
    }
  }
}

func caption(_ trim: Bool, _ text: String = "Daily goal") -> ExactSceneMetrics {
  runOne(cached, text, size: 40, weight: 400, family: 0, slant: 0, spacing: 0,
    lh: 56, ws: 0, clamp: 0, offer: 160, trim: trim)
}
precondition(caption(true, "").height == 0)
let plain = caption(false)
let trimmed = caption(true)
precondition(plain.height == 112 && bitsEq(plain, caption(false)))
precondition(abs(trimmed.height - trimmed.baseline - 56) < 0.01)

let texts = [
  "Short label",
  "Inspect the layout cache and measure the sidebar heading",
  "Trailing spaces   ",
  "Line one\nLine two",
  "🚀 Emoji prefix title",
  "ASCII prefix longer than sixty four bytes before adding an emoji 🚀 at the tail",
  "مرحبا بكم في اختبار قياس النص العربي mixed 123",
  "日本語のタイトル 12345",
  "Short paragraph that fits in one line at 1248px but wraps cleanly onto two lines when narrowed to 400px.",
]

var checked = 0
let styles: [(Float, UInt32, UInt32, UInt32, Float, Float?)] = [
  (13, 400, 0, 0, 0, nil),
  (15, 600, 5, 0, 0.4, 22),
  (14, 500, 0, 1, 0, nil),
]
for (ti, text) in texts.enumerated() {
  let (size, weight, family, slant, spacing, lh) = styles[ti % styles.count]
  for ws in [UInt32(0), 2, 4] {
    for clamp in [UInt32(0), 1, 2] {
      let uncachedMax = runOne(
        WorkerCoreTextMeasurer(), text, size: size, weight: weight, family: family, slant: slant,
        spacing: spacing, lh: lh, ws: ws, clamp: clamp, offer: 0)
      let intrinsic = uncachedMax.width
      for offer in [
        Float(1024), 1280, intrinsic + 1, intrinsic, max(1, intrinsic - 0.5),
        max(1, intrinsic * 0.5), 0,
      ] {
        let got = runOne(
          cached, text, size: size, weight: weight, family: family, slant: slant,
          spacing: spacing, lh: lh, ws: ws, clamp: clamp, offer: offer)
        let ref = runOne(
          WorkerCoreTextMeasurer(), text, size: size, weight: weight, family: family,
          slant: slant, spacing: spacing, lh: lh, ws: ws, clamp: clamp, offer: offer)
        if !bitsEq(got, ref) {
          fputs(
            "MISMATCH text=\(text.debugDescription) ws=\(ws) clamp=\(clamp) offer=\(offer) got=\(got) ref=\(ref)\n",
            stderr)
          exit(1)
        }
        checked += 1
      }
    }
  }
}
// Also cover pre-wrap (1) and pre-line (3) across multiline + wrapping inputs.
for text in ["Line one\nLine two", "Short paragraph that fits in one line at 1248px but wraps cleanly onto two lines when narrowed to 400px."] {
  for ws in [UInt32(1), 3] {
    for offer in [Float(0), 1280, 400, 1280] {
      let got = runOne(
        cached, text, size: 14, weight: 400, family: 0, slant: 0, spacing: 0, lh: nil, ws: ws,
        clamp: 0, offer: offer)
      let ref = runOne(
        WorkerCoreTextMeasurer(), text, size: 14, weight: 400, family: 0, slant: 0, spacing: 0,
        lh: nil, ws: ws, clamp: 0, offer: offer)
      if !bitsEq(got, ref) {
        fputs("MISMATCH ws=\(ws) offer=\(offer) got=\(got) ref=\(ref)\n", stderr)
        exit(1)
      }
      checked += 1
    }
  }
}

// Verify single-line width-invariant cache hits across distinct widths >= advance.
let hitMeasurer = WorkerCoreTextMeasurer()
macLabelCalls = 0
let m1 = runOne(
  hitMeasurer, "Sidebar pane heading", size: 14, weight: 500, family: 0, slant: 0, spacing: 0,
  lh: nil, ws: 0, clamp: 0, offer: 960)
assert(macLabelCalls == 1, "initial call must invoke measureMacLabel")
let m2 = runOne(
  hitMeasurer, "Sidebar pane heading", size: 14, weight: 500, family: 0, slant: 0, spacing: 0,
  lh: nil, ws: 0, clamp: 0, offer: 1216)
assert(macLabelCalls == 1, "wider offer must hit singleLine cache without re-invoking CoreText")
assert(bitsEq(m1, m2))
let m3 = runOne(
  hitMeasurer, "Sidebar pane heading", size: 14, weight: 500, family: 0, slant: 0, spacing: 0,
  lh: nil, ws: 0, clamp: 0, offer: m1.width)
assert(macLabelCalls == 1, "exact intrinsic width must hit singleLine cache")
assert(bitsEq(m1, m3))
let m4 = runOne(
  hitMeasurer, "Sidebar pane heading", size: 14, weight: 500, family: 0, slant: 0, spacing: 0,
  lh: nil, ws: 0, clamp: 0, offer: max(1, m1.width - 10))
assert(macLabelCalls == 2, "narrower offer below intrinsic advance must miss and re-wrap")
assert(m4.height > m1.height)

// A hit compares the normalized bytes before constructing another host string.
for label in ["A clean label longer than inline storage", String(repeating: " \t月\r\nB ", count: 96)] {
  for ws in UInt32(0)...4 {
    func read(_ text: String) -> ExactSceneMetrics {
      runOne(hitMeasurer, text, size: 14, weight: 400, family: 0, slant: 0, spacing: 0,
             lh: 18, ws: ws, clamp: 2, offer: 320)
    }
    let first = read(label)
    let before = normalized
    precondition(bitsEq(first, read(label)) && bitsEq(first, read(normalizeMacWhitespace(label, whitespace: ws))))
    precondition(before == normalized, "a cache hit rebuilt the host string")
  }
}

// A preview too long for the single-line cache still has a width-specific entry.
func measurePreview(_ offer: Float) -> ExactSceneMetrics {
  runOne(hitMeasurer, genericPreview, size: 14, weight: 400, family: 0, slant: 0, spacing: 0,
         lh: nil, ws: 0, clamp: 0, offer: offer)
}
macLabelCalls = 0
let preview = measurePreview(4096)
assert(preview.width < 4096)
assert(bitsEq(preview, measurePreview(4096)))
assert(macLabelCalls == 1, "identical preview offers must hit the generic cache")
assert(bitsEq(preview, measurePreview(4097)))
assert(macLabelCalls == 2, "long previews must stay out of the short-label cache")

// The default worker measures the whole line even for a non-ASCII title.
// When a narrow offer clips its advance it needs a width-specific entry.
func measureTitle(_ width: Float) -> ExactSceneMetrics {
  runOne(hitMeasurer, genericTitle, size: 14, weight: 400, family: 0, slant: 0, spacing: 0,
         lh: nil, ws: 0, clamp: 1, offer: width)
}
macLabelCalls = 0
let title = measureTitle(320)
assert(bitsEq(title, measureTitle(360)))
assert(macLabelCalls == 1, "a fitting title should reuse the default worker measurement")
assert(measureTitle(10).width == 10 && macLabelCalls == 2)
assert(bitsEq(title, measureTitle(320)) && macLabelCalls == 2)

func measureRange(_ offset: UInt32, _ count: UInt32) -> ExactSceneMetrics {
  var run = ExactSceneMeasureRun()
  run.style.size = 14
  run.text_offset = offset
  run.text_count = count
  var paragraph = ExactSceneMeasureParagraph()
  var metrics = ExactSceneMetrics()
  let bytes = Array("a.b".utf8)
  measureStyledTextMac(&run, 1, &paragraph, bytes, bytes.count, 320, &metrics)
  return metrics
}
let empty = measureRange(0, 0)
assert(empty.width == 0 && measureRange(1, 1).width > 0)
assert(bitsEq(empty, measureRange(.max, 1)), "an invalid range must remain empty")

// Fitted labels and width-specific labels share the 4,096-entry limit.
let mixed = WorkerCoreTextMeasurer()
func fillLabels() {
  for index in 0...4096 {
    _ = runOne(mixed, "Label \(index)", size: 14, weight: 400, family: 0, slant: 0, spacing: 0,
               lh: nil, ws: 0, clamp: 1, offer: index.isMultiple(of: 2) ? 320 : 10)
  }
}
fillLabels()
macLabelCalls = 0
fillLabels()
assert(macLabelCalls > 0, "retained more than 4,096 short labels")

print("Verified \(checked) CoreText width-toggle parity cases + cache hit invariants")
"#;
    fs::write(dir.join("main.swift"), harness).expect("write main.swift");

    let bin = dir.join("parity");
    let compile = Command::new("swiftc")
        .args([
            "-Onone",
            "-import-objc-header",
            dir.join("bridge.h").to_str().unwrap(),
            "-framework",
            "AppKit",
            "-framework",
            "CoreText",
            "-framework",
            "Foundation",
            dir.join("CoreTextMeasure.swift").to_str().unwrap(),
            dir.join("TextMeasure.swift").to_str().unwrap(),
            dir.join("TextBox.swift").to_str().unwrap(),
            dir.join("Scene.swift").to_str().unwrap(),
            dir.join("main.swift").to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ])
        .output()
        .expect("spawn swiftc");
    assert!(
        compile.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let run = Command::new(&bin).output().expect("run parity binary");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "parity test failed with {}\n{}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    print!("{}", String::from_utf8_lossy(&run.stdout));
}
