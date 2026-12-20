import CoreText
import Foundation
import ObjectiveC
import UIKit

/// Session-scoped custom font stack resolver and bundled `.ttf`/`.otf` registrar (`LLP 1019`, `P9`, `P12`).
///
/// Compiled ONLY when the app declares custom font stacks (`Plan.stacks.len() > 8`) or ships
/// bundled fonts under `assets/fonts/`, or in resident development hosts. Zero bytes in `apps/hello`.
/// Loads `font-stacks.json` (stack ordinal -> ordered CSS family list) and registers bundled
/// `.ttf`/`.otf` fonts via `CTFontManagerRegisterFontsForURL(.process)` so both Tier-1 UIKit
/// (`UILabel` / `TextMeasurement.swift`) and Tier-2 CoreText (`CoreTextShaper`) resolve custom
/// bundled faces before first layout.
final class CustomFontsHost {
  private struct DeclaredFace {
    let source: String
    let weight: UInt32
    let weightMax: UInt32
    let italic: Bool
  }

  private let stacks: [UInt32: [String]]
  private let declaredFaces: [String: [DeclaredFace]]
  private let sourcePostScript: [String: String]
  private let familyPostScript: [String: String]
  private let lock = NSLock()
  private var uiFontCache: [FontKey: UIFont] = [:]
  private var ctFontCache: [FontKey: CTFont] = [:]

  private struct FontKey: Hashable {
    let family: UInt32
    let sizeBits: UInt32
    let weight: UInt32
    let slant: UInt32
    let tabular: Bool
  }

  private static let ctWeightStops: [CGFloat] = [
    -0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62,
  ]
  private static let uiWeightStops: [CGFloat] = [
    UIFont.Weight.ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
  ].map(\.rawValue)
  private static let genericFamilies: [String: UInt32] = [
    "serif": 4, "ui-serif": 4, "system-ui": 0, "monospace": 6, "sans-serif": 0,
    "ui-rounded": 7, "ui-monospace": 6, "-apple-system": 0, "ui-sans-serif": 0,
  ]

  private init(stacks: [UInt32: [String]], declaredFaces: [String: [DeclaredFace]]) {
    self.stacks = stacks
    self.declaredFaces = declaredFaces
    (sourcePostScript, familyPostScript) = Self.registerBundledFonts(declaredFaces)
  }

  /// Session-scoped instance attached to a `SessionView` (or lazily loaded from `Bundle.main`
  /// on `StyledTextMeasurer` / `WorkerCoreTextMeasurer` without global mutable state).
  static func loadFromBundle() -> CustomFontsHost {
    guard let url = Bundle.main.url(forResource: "font-stacks", withExtension: "json"),
      let data = try? Data(contentsOf: url),
      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else { return CustomFontsHost(stacks: [:], declaredFaces: [:]) }
    var parsedStacks: [UInt32: [String]] = [:]
    var parsedFaces: [String: [DeclaredFace]] = [:]
    let rawStacks = (obj["stacks"] as? [String: [String]]) ?? (obj as? [String: [String]]) ?? [:]
    for (k, v) in rawStacks where !v.isEmpty {
      if let id = UInt32(k) { parsedStacks[id] = v }
    }
    for (famName, list) in (obj["faces"] as? [String: [[String: Any]]]) ?? [:] {
      let faces: [DeclaredFace] = list.compactMap { entry in
        guard let source = entry["source"] as? String, !source.isEmpty else { return nil }
        let weight = (entry["weight"] as? NSNumber)?.uint32Value ?? 400
        let weightMax = (entry["weightMax"] as? NSNumber)?.uint32Value ?? weight
        return DeclaredFace(
          source: source, weight: weight, weightMax: weightMax,
          italic: (entry["italic"] as? Bool) ?? false)
      }
      if !faces.isEmpty { parsedFaces[Self.normalize(famName)] = faces }
    }
    return CustomFontsHost(stacks: parsedStacks, declaredFaces: parsedFaces)
  }

  private static func registerBundledFonts(
    _ declaredFaces: [String: [DeclaredFace]]
  ) -> ([String: String], [String: String]) {
    var sourcePostScript: [String: String] = [:]
    var familyPostScript: [String: String] = [:]
    var entries: [(String, URL)] = []
    var seen = Set<URL>()
    func add(_ rel: String) {
      if let url = Bundle.main.resourceURL?.appendingPathComponent(rel),
        FileManager.default.fileExists(atPath: url.path), seen.insert(url).inserted
      {
        entries.append((rel, url))
      }
    }
    if let plistFonts = Bundle.main.object(forInfoDictionaryKey: "UIAppFonts") as? [String] {
      for rel in plistFonts { add(rel) }
    }
    for (_, list) in declaredFaces {
      for face in list { add(face.source) }
    }
    if let fontsDir = Bundle.main.resourceURL?.appendingPathComponent("assets/fonts"),
      let enumerator = FileManager.default.enumerator(
        at: fontsDir, includingPropertiesForKeys: nil)
    {
      for case let url as URL in enumerator {
        let ext = url.pathExtension.lowercased()
        if (ext == "ttf" || ext == "otf") && seen.insert(url).inserted {
          let rel =
            "assets/fonts/"
            + url.path.replacingOccurrences(of: fontsDir.path + "/", with: "")
          entries.append((rel, url))
        }
      }
    }
    entries.sort { $0.0 < $1.0 }
    for (rel, url) in entries {
      CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
      guard
        let descs = CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor]
      else { continue }
      let stem = url.deletingPathExtension().lastPathComponent
      for desc in descs {
        let ps = CTFontDescriptorCopyAttribute(desc, kCTFontNameAttribute) as? String ?? ""
        guard !ps.isEmpty else { continue }
        let fam = CTFontDescriptorCopyAttribute(desc, kCTFontFamilyNameAttribute) as? String ?? ""
        if sourcePostScript[rel] == nil { sourcePostScript[rel] = ps }
        for key in [ps, fam, stem] where !key.isEmpty {
          let norm = Self.normalize(key)
          if familyPostScript[norm] == nil { familyPostScript[norm] = ps }
        }
      }
    }
    return (sourcePostScript, familyPostScript)
  }

  private static func normalize(_ s: String) -> String {
    if s.utf8.allSatisfy({ $0 < 0x80 }) {
      return String(unsafeUninitializedCapacity: s.utf8.count) { buf in
        var n = 0
        for b in s.utf8 {
          if (b >= 48 && b <= 57) || (b >= 97 && b <= 122) {
            buf[n] = b
            n += 1
          } else if b >= 65 && b <= 90 {
            buf[n] = b | 0x20
            n += 1
          }
        }
        return n
      }
    }
    var out = ""
    out.reserveCapacity(s.count)
    for scalar in s.unicodeScalars where CharacterSet.alphanumerics.contains(scalar) {
      out.append(String(scalar).lowercased())
    }
    return out
  }

  func resolveUIFont(
    family: UInt32, size: CGFloat, weight: UInt32, slant: UInt32, tabular: Bool = false
  ) -> UIFont? {
    guard family >= 3 else { return nil }
    let key = FontKey(
      family: family, sizeBits: Float(size).bitPattern, weight: weight, slant: slant,
      tabular: tabular)
    lock.lock()
    let hit = uiFontCache[key]
    lock.unlock()
    if let hit { return hit }
    var resolved =
      family < 8
      ? resolveGenericUIFont(family: family, size: size, weight: weight, slant: slant)
      : stacks[family].flatMap {
        resolveStackUIFont(members: $0, size: size, weight: weight, slant: slant)
      }
    if tabular, let base = resolved {
      let feature: [UIFontDescriptor.FeatureKey: Int] = [
        .type: kNumberSpacingType, .selector: kMonospacedNumbersSelector,
      ]
      let desc = base.fontDescriptor.addingAttributes([.featureSettings: [feature]])
      resolved = UIFont(descriptor: desc, size: size)
    }
    if let resolved {
      lock.lock()
      if uiFontCache.count >= 128 { uiFontCache.removeAll(keepingCapacity: true) }
      uiFontCache[key] = resolved
      lock.unlock()
    }
    return resolved
  }

  func resolveCTFont(family: UInt32, size: CGFloat, weight: UInt32, slant: UInt32) -> CTFont? {
    guard family >= 3 else { return nil }
    let key = FontKey(
      family: family, sizeBits: Float(size).bitPattern, weight: weight, slant: slant,
      tabular: false)
    lock.lock()
    let hit = ctFontCache[key]
    lock.unlock()
    if let hit { return hit }
    let resolved =
      family < 8
      ? Self.resolveGenericCTFont(family: family, size: size, weight: weight, slant: slant)
      : stacks[family].flatMap {
        resolveStackCTFont(members: $0, size: size, weight: weight, slant: slant)
      }
    if let resolved {
      lock.lock()
      if ctFontCache.count >= 128 { ctFontCache.removeAll(keepingCapacity: true) }
      ctFontCache[key] = resolved
      lock.unlock()
    }
    return resolved
  }

  private static func resolveGenericCTFont(
    family: UInt32, size: CGFloat, weight: UInt32, slant: UInt32
  ) -> CTFont {
    let base: CTFont
    switch family {
    case 5, 6:
      base =
        CTFontCreateUIFontForLanguage(.userFixedPitch, size, nil)
        ?? CTFontCreateUIFontForLanguage(.system, size, nil)!
    case 3, 4: base = CTFontCreateWithName("Georgia" as CFString, size, nil)
    case 7: base = CTFontCreateWithName("AvenirNext-Regular" as CFString, size, nil)
    default: base = CTFontCreateUIFontForLanguage(.system, size, nil)!
    }
    var traits: [CFString: Any] = [:]
    if weight != 0 && weight != 400 {
      traits[kCTFontWeightTrait] = Self.interpolateStop(Self.ctWeightStops, css: weight)
    }
    if slant == 1 { traits[kCTFontSymbolicTrait] = CTFontSymbolicTraits.traitItalic.rawValue }
    guard !traits.isEmpty else { return base }
    let desc = CTFontDescriptorCreateWithAttributes(
      [kCTFontTraitsAttribute: traits] as CFDictionary)
    return CTFontCreateCopyWithAttributes(base, size, nil, desc)
  }

  private static func interpolateStop(_ stops: [CGFloat], css: UInt32) -> CGFloat {
    let p = min(8.0, max(0.0, CGFloat(css) / 100.0 - 1.0))
    let (lo, hi) = (Int(p), min(8, Int(p) + 1))
    return stops[lo] + (stops[hi] - stops[lo]) * (p - CGFloat(lo))
  }

  private static func genericFamily(_ member: String) -> UInt32? {
    Self.genericFamilies[member.lowercased()]
  }

  private func resolveStackCTFont(
    members: [String], size: CGFloat, weight: UInt32, slant: UInt32
  ) -> CTFont? {
    let resolved = members.compactMap { member -> CTFont? in
      Self.genericFamily(member).map {
        Self.resolveGenericCTFont(family: $0, size: size, weight: weight, slant: slant)
      } ?? resolveNamedCTFont(member, size: size, weight: weight, slant: slant)
    }
    guard let primary = resolved.first else { return nil }
    if resolved.count == 1 { return primary }
    let cascade = resolved.dropFirst().map { CTFontCopyFontDescriptor($0) } as CFArray
    let desc = CTFontDescriptorCreateWithAttributes(
      [kCTFontCascadeListAttribute: cascade] as CFDictionary)
    return CTFontCreateCopyWithAttributes(primary, size, nil, desc)
  }

  private func resolveNamedCTFont(
    _ name: String, size: CGFloat, weight: UInt32, slant: UInt32
  ) -> CTFont? {
    let norm = Self.normalize(name)
    let face = declaredFace(norm, weight, slant)
    if let ps = face?.postScript ?? familyPostScript[norm] {
      let base = CTFontCreateWithName(ps as CFString, size, nil)
      return applyCTTraits(base, size: size, weight: weight, slant: slant, axis: face?.axis)
    }
    let candidate = CTFontCreateWithName(name as CFString, size, nil)
    let ps = CTFontCopyPostScriptName(candidate) as String
    let fam = CTFontCopyFamilyName(candidate) as String
    if Self.normalize(ps) == norm || Self.normalize(fam) == norm {
      return applyCTTraits(candidate, size: size, weight: weight, slant: slant)
    }
    return nil
  }

  private func declaredFace(
    _ name: String, _ weight: UInt32, _ slant: UInt32
  ) -> (postScript: String, axis: UInt32)? {
    let requested = weight == 0 ? 400 : weight
    func axis(_ face: DeclaredFace) -> UInt32 {
      min(face.weightMax, max(face.weight, requested))
    }
    func score(_ face: DeclaredFace) -> Int {
      let penalty = face.italic == (slant == 1) ? 0 : 1000
      return penalty + abs(Int(requested) - Int(axis(face)))
    }
    guard let best = declaredFaces[name]?.min(by: { score($0) < score($1) }),
      let ps = sourcePostScript[best.source]
    else { return nil }
    return (ps, axis(best))
  }

  private static func weightAxis(_ font: CTFont, size: CGFloat, weight: UInt32) -> CTFont? {
    let tag = NSNumber(value: UInt32(0x7767_6874))  // 'wght'
    let axes = CTFontCopyVariationAxes(font) as? [[CFString: Any]] ?? []
    guard axes.contains(where: { $0[kCTFontVariationAxisIdentifierKey] as? NSNumber == tag })
    else { return nil }
    // Copying a named instance can keep its weight when the requested axis is the default.
    let base = CTFontDescriptorCreateWithNameAndSize(CTFontCopyPostScriptName(font), size)
    let desc = CTFontDescriptorCreateCopyWithVariation(
      base, tag, CGFloat(weight == 0 ? 400 : weight))
    return CTFontCreateWithFontDescriptor(desc, size, nil)
  }

  private func applyCTTraits(
    _ font: CTFont, size: CGFloat, weight: UInt32, slant: UInt32, axis: UInt32? = nil
  ) -> CTFont {
    let varied = Self.weightAxis(font, size: size, weight: axis ?? weight)
    let font = varied ?? font
    var mask: CTFontSymbolicTraits = []
    if slant == 1 { mask.insert(.traitItalic) }
    if weight >= 600 && varied == nil { mask.insert(.traitBold) }
    guard !mask.isEmpty else { return font }
    return CTFontCreateCopyWithSymbolicTraits(font, size, nil, mask, mask) ?? font
  }

  private func resolveGenericUIFont(
    family: UInt32, size: CGFloat, weight: UInt32, slant: UInt32
  ) -> UIFont {
    let w =
      weight == 0
      ? UIFont.Weight.regular
      : UIFont.Weight(rawValue: Self.interpolateStop(Self.uiWeightStops, css: weight))
    let base: UIFont
    switch family {
    case 5, 6: base = UIFont.monospacedSystemFont(ofSize: size, weight: w)
    case 3, 4, 7:
      let sys = UIFont.systemFont(ofSize: size, weight: w)
      base =
        sys.fontDescriptor.withDesign(family == 7 ? .rounded : .serif)
        .map { UIFont(descriptor: $0, size: size) } ?? sys
    default: base = UIFont.systemFont(ofSize: size, weight: w)
    }
    if slant == 1,
      let desc = base.fontDescriptor.withSymbolicTraits(
        base.fontDescriptor.symbolicTraits.union(.traitItalic))
    {
      return UIFont(descriptor: desc, size: size)
    }
    return base
  }

  private func resolveStackUIFont(
    members: [String], size: CGFloat, weight: UInt32, slant: UInt32
  ) -> UIFont? {
    let resolved = members.compactMap { member -> UIFont? in
      Self.genericFamily(member).map {
        resolveGenericUIFont(family: $0, size: size, weight: weight, slant: slant)
      } ?? resolveNamedUIFont(member, size: size, weight: weight, slant: slant)
    }
    guard let primary = resolved.first else { return nil }
    if resolved.count == 1 { return primary }
    let cascade = resolved.dropFirst().map { $0.fontDescriptor }
    let desc = primary.fontDescriptor.addingAttributes([.cascadeList: cascade])
    return UIFont(descriptor: desc, size: size)
  }

  private func resolveNamedUIFont(
    _ name: String, size: CGFloat, weight: UInt32, slant: UInt32
  ) -> UIFont? {
    let norm = Self.normalize(name)
    if let (ps, axis) = declaredFace(norm, weight, slant),
      let bundled = UIFont(name: ps, size: size)
    {
      return applyTraits(to: bundled, size: size, weight: weight, slant: slant, axis: axis)
    }
    let familyMatches = UIFont.fontNames(forFamilyName: name)
    if familyMatches.count <= 1, let direct = UIFont(name: name, size: size) {
      return applyTraits(to: direct, size: size, weight: weight, slant: slant)
    }
    if !familyMatches.isEmpty {
      let (wantBold, wantItalic) = (weight >= 600, slant == 1)
      var bestPenalty = Int.max
      var bestFont: UIFont?
      for fontName in familyMatches {
        guard let candidate = UIFont(name: fontName, size: size) else { continue }
        let sym = candidate.fontDescriptor.symbolicTraits
        let penalty =
          (sym.contains(.traitBold) == wantBold ? 0 : 2)
          + (sym.contains(.traitItalic) == wantItalic ? 0 : 1)
        if penalty < bestPenalty {
          bestPenalty = penalty
          bestFont = candidate
          if penalty == 0 { break }
        }
      }
      if let bestFont {
        return Self.weightAxis(bestFont, size: size, weight: weight) as UIFont? ?? bestFont
      }
    }
    if let ps = familyPostScript[norm], let bundled = UIFont(name: ps, size: size) {
      return applyTraits(to: bundled, size: size, weight: weight, slant: slant)
    }
    let candidate = UIFont(
      descriptor: UIFontDescriptor(fontAttributes: [.family: name]), size: size)
    if Self.normalize(candidate.familyName) == norm || Self.normalize(candidate.fontName) == norm {
      return applyTraits(to: candidate, size: size, weight: weight, slant: slant)
    }
    return nil
  }

  private func applyTraits(
    to font: UIFont, size: CGFloat, weight: UInt32, slant: UInt32, axis: UInt32? = nil
  ) -> UIFont {
    let varied = Self.weightAxis(font, size: size, weight: axis ?? weight) as UIFont?
    let font = varied ?? font
    var traits = font.fontDescriptor.symbolicTraits
    if slant == 1 { traits.insert(.traitItalic) }
    if weight >= 600 && varied == nil { traits.insert(.traitBold) }
    if traits != font.fontDescriptor.symbolicTraits,
      let desc = font.fontDescriptor.withSymbolicTraits(traits)
    {
      let updated = UIFont(descriptor: desc, size: size)
      if updated.familyName == font.familyName {
        return updated
      }
    }
    return font
  }
}

private final class CustomFontsAssociationKey {}
private let customFontsHostKey = CustomFontsAssociationKey()
private let measurerFontsHostKey = CustomFontsAssociationKey()
private let workerFontsHostKey = CustomFontsAssociationKey()

private func associatedCustomFontsHost(
  for owner: AnyObject, key: CustomFontsAssociationKey, policy: objc_AssociationPolicy
) -> CustomFontsHost {
  let rawKey = Unmanaged.passUnretained(key).toOpaque()
  if let held = objc_getAssociatedObject(owner, rawKey) as? CustomFontsHost { return held }
  let created = CustomFontsHost.loadFromBundle()
  objc_setAssociatedObject(owner, rawKey, created, policy)
  return created
}

extension SessionView {
  var customFontsHost: CustomFontsHost {
    associatedCustomFontsHost(
      for: self, key: customFontsHostKey, policy: .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func prepareCustomFontsHost() { _ = customFontsHost }

  func resolveSessionFontFamily(_ id: UInt32, fallback: UIFont) -> UIFont {
    #if TYPOGRAPHY
      guard let row = textStyle(id), row.family >= 3 else { return fallback }
      let effectiveWeight: UInt32 =
        row.weight != 0
        ? row.weight
        : (fallback.fontDescriptor.symbolicTraits.contains(.traitBold) ? 700 : 0)
      let tabular = row.numeric == SceneKernelFontVariantNumeric.tabularnums.rawValue
      return customFontsHost.resolveUIFont(
        family: row.family, size: fallback.pointSize, weight: effectiveWeight, slant: row.slant,
        tabular: tabular) ?? fallback
    #else
      return fallback
    #endif
  }

  func detachCustomFontsHost() {
    objc_setAssociatedObject(
      self, Unmanaged.passUnretained(customFontsHostKey).toOpaque(), nil,
      .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}

func measurerCustomFontsHost(for owner: AnyObject) -> CustomFontsHost {
  associatedCustomFontsHost(for: owner, key: measurerFontsHostKey, policy: .OBJC_ASSOCIATION_RETAIN)
}

func workerCustomFontsHost(for owner: AnyObject) -> CustomFontsHost {
  associatedCustomFontsHost(for: owner, key: workerFontsHostKey, policy: .OBJC_ASSOCIATION_RETAIN)
}
