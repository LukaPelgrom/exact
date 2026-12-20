import CoreText
import UIKit

final class SessionView: NSObject {}

@main
struct VariableWeight {
  static func main() throws {
    let host = CustomFontsHost.loadFromBundle()
    let url = Bundle.main.url(forResource: "InterVariable", withExtension: "ttf")!
    let data = try Data(contentsOf: url)
    let desc = CTFontManagerCreateFontDescriptorFromData(data as CFData)!
    let regular = CTFontCreateWithFontDescriptor(desc, 17, nil)
    let family = CTFontCopyFamilyName(regular) as String
    let tag = NSNumber(value: UInt32(0x7767_6874))

    func width(_ font: CTFont) -> Double {
      let text = NSAttributedString(string: "Weight", attributes: [.font: font])
      return CTLineGetTypographicBounds(CTLineCreateWithAttributedString(text), nil, nil, nil)
    }

    for stack: UInt32 in [8, 9, 10] {
      for weight: UInt32 in [0, 100, 350, 400, 525, 600, 650, 900] {
        let requested = weight == 0 ? 400 : weight
        let expected = stack == 10 ? 525 : min(650, max(350, requested))
        let label = host.resolveUIFont(family: stack, size: 17, weight: weight, slant: 0)!
        let worker = host.resolveCTFont(family: stack, size: 17, weight: weight, slant: 0)!
        for font in [label as CTFont, worker] {
          precondition(CTFontCopyFamilyName(font) as String == family)
          let axes = CTFontCopyVariation(font) as? [NSNumber: NSNumber]
          precondition(
            (axes?[tag]?.uint32Value ?? 400) == expected, "stack \(stack), weight \(weight)")
          if expected == 400 {
            precondition(abs(width(font) - width(regular)) < 1.0 / 64)
          }
        }
        precondition(abs(width(label) - width(worker)) < 1.0 / 64)
      }
    }
    let bold = host.resolveUIFont(family: 11, size: 17, weight: 700, slant: 0)!
    precondition(
      bold.familyName == "Georgia" && bold.fontDescriptor.symbolicTraits.contains(.traitBold))
    print("Variable weights passed")
  }
}
