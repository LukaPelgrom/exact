import AppKit
import CoreText
import Foundation

// Register bundled faces once and share only the immutable lookup tables (LLP 1019).
final class MacCustomFontRegistry {
  /// Immutable read-only bundle font map for stateless `ExactStyledMeasure` callbacks (`P12`).
  static let sharedReadOnly = MacCustomFontRegistry()

  struct FaceSpec {
    let postScriptName: CFString
    let weight, weightMax: Int
    let italic: Bool
  }

  private enum Member {
    case system(UInt32)
    case bundled([FaceSpec])
    case family(CFString)
    case postScript(CFString)
  }

  private static let weightStops: [CGFloat] = [-0.8, -0.6, -0.4, 0, 0.23, 0.3, 0.4, 0.56, 0.62]
  private let stacks: [UInt32: [Member]]

  init() {
    var parsedFaces: [String: [FaceSpec]] = [:]
    var parsedStacks: [UInt32: [Member]] = [:]
    if let resDir = Bundle.main.resourceURL,
      let jsonURL = Bundle.main.url(forResource: "font-stacks", withExtension: "json"),
      let data = try? Data(contentsOf: jsonURL),
      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    {
      for (fam, list) in obj["faces"] as? [String: [[String: Any]]] ?? [:] {
        let specs: [FaceSpec] = list.compactMap { item in
          guard let src = item["source"] as? String else { return nil }
          let url = resDir.appendingPathComponent(src)
          guard
            let ds = CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor],
            let d = ds.first,
            let ps = CTFontDescriptorCopyAttribute(d, kCTFontNameAttribute) as? String, !ps.isEmpty
          else { return nil }
          CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
          let w = (item["weight"] as? NSNumber)?.intValue ?? 400
          return FaceSpec(
            postScriptName: ps as CFString, weight: w,
            weightMax: (item["weightMax"] as? NSNumber)?.intValue ?? w,
            italic: (item["italic"] as? NSNumber)?.boolValue ?? false)
        }
        if !specs.isEmpty { parsedFaces[fam] = specs }
      }
      var probed: [String: Member?] = [:]
      for (k, v) in obj["stacks"] as? [String: [String]] ?? [:] {
        guard let idx = UInt32(k) else { continue }
        parsedStacks[idx] = v.compactMap { member -> Member? in
          switch member.lowercased() {
          case "system-ui", "-apple-system", "ui-sans-serif", "sans-serif": return .system(0)
          case "ui-serif", "serif": return .system(4)
          case "ui-monospace", "monospace": return .system(6)
          case "ui-rounded": return .system(7)
          default: break
          }
          if let faces = parsedFaces[member] { return .bundled(faces) }
          if let cached = probed[member] { return cached }
          let name = member as CFString
          let desc = CTFontDescriptorCreateWithAttributes(
            [kCTFontFamilyNameAttribute: name] as CFDictionary)
          let fam = CTFontCopyFamilyName(CTFontCreateWithFontDescriptor(desc, 12, nil))
          // CoreText substitutes another font when a family or PostScript name is missing.
          let found: Member? =
            CFStringCompare(fam, name, .compareCaseInsensitive) == .compareEqualTo
            ? .family(name)
            : (CFStringCompare(
              CTFontCopyPostScriptName(CTFontCreateWithName(name, 12, nil)), name,
              .compareCaseInsensitive) == .compareEqualTo ? .postScript(name) : nil)
          probed[member] = found
          return found
        }
      }
    }
    self.stacks = parsedStacks
  }

  private func resolveFamily(_ name: CFString, _ size: CGFloat, _ weight: UInt32, _ slant: UInt32)
    -> CTFont
  {
    let stops = Self.weightStops
    let p = min(8, max(0, CGFloat(weight == 0 ? 400 : weight) / 100 - 1))
    let lo = Int(p)
    var traits: [CFString: Any] = [
      kCTFontWeightTrait: stops[lo] + (stops[min(8, lo + 1)] - stops[lo]) * (p - CGFloat(lo))
    ]
    if slant != 0 { traits[kCTFontSymbolicTrait] = CTFontSymbolicTraits.traitItalic.rawValue }
    let desc = CTFontDescriptorCreateWithAttributes(
      [kCTFontFamilyNameAttribute: name, kCTFontTraitsAttribute: traits] as CFDictionary)
    return CTFontCreateWithFontDescriptor(desc, size, nil)
  }

  func resolve(
    _ familyIndex: UInt32, _ size: CGFloat, _ weight: UInt32, _ slant: UInt32,
    system: (UInt32) -> CTFont
  ) -> CTFont? {
    guard let members = stacks[familyIndex], !members.isEmpty else { return nil }
    let (wantWeight, wantItalic) = (weight == 0 ? 400 : Int(weight), slant != 0)
    func score(_ face: FaceSpec) -> Int {
      let distance = max(0, face.weight - wantWeight, wantWeight - face.weightMax)
      return (face.italic == wantItalic ? 0 : 1000) + distance
    }
    var first: CTFont?
    var cascade: [CTFontDescriptor] = []
    for member in members {
      let font: CTFont
      switch member {
      case .system(let id): font = system(id)
      case .bundled(let faces):
        guard let best = faces.min(by: { score($0) < score($1) }) else { continue }
        font = CTFontCreateWithName(best.postScriptName, size, nil)
      case .family(let name): font = resolveFamily(name, size, weight, slant)
      case .postScript(let name):
        let direct = CTFontCreateWithName(name, size, nil)
        var add: CTFontSymbolicTraits = []
        if weight >= 600 { add.insert(.traitBold) }
        if slant != 0 { add.insert(.traitItalic) }
        font =
          add.isEmpty
          ? direct : CTFontCreateCopyWithSymbolicTraits(direct, size, nil, add, add) ?? direct
      }
      if first == nil { first = font } else { cascade.append(CTFontCopyFontDescriptor(font)) }
    }
    guard let first else { return nil }
    if cascade.isEmpty { return first }
    let desc = CTFontDescriptorCreateWithAttributes(
      [kCTFontCascadeListAttribute: cascade] as CFDictionary)
    return CTFontCreateCopyWithAttributes(first, size, nil, desc)
  }
}

// Direct measurements have no view. Only the window caches resolved AppKit fonts.
private final class MacPresentedFonts {
  struct Key: Hashable {
    let family: UInt32
    let size: CGFloat
    let weight, slant, numeric: UInt32
  }
  var faces: [Key: NSFont] = [:]
}

@MainActor func trimMacFontCaches(_ host: SessionView) {
  (host.fontRegistryStorage as? MacPresentedFonts)?.faces = [:]
}

func resolveMacCustomFont(
  _ host: SessionView?, _ family: UInt32, _ size: CGFloat, _ weight: UInt32,
  _ slant: UInt32, _ numeric: UInt32
) -> NSFont? {
  guard family >= 8 else { return nil }
  let key = MacPresentedFonts.Key(
    family: family, size: size, weight: weight, slant: slant, numeric: numeric)
  let cache = host.map { view -> MacPresentedFonts in
    if let existing = view.fontRegistryStorage as? MacPresentedFonts { return existing }
    let created = MacPresentedFonts()
    view.fontRegistryStorage = created
    return created
  }
  if let hit = cache?.faces[key] { return hit }
  let face = MacCustomFontRegistry.sharedReadOnly.resolve(family, size, weight, slant) {
    resolveMacFont(size: size, weight: weight, slant: slant, numeric: 0, family: $0)
  }
  guard let face else { return nil }
  let font = macNumericFont(face, numeric)
  if let cache {
    if cache.faces.count >= 64 { cache.faces.removeAll(keepingCapacity: true) }
    cache.faces[key] = font
  }
  return font
}
