// AppKit sheets have one resting height and no grabber. Use the first admitted
// height relative to the presenting content, including inside a route sheet.
enum MacSheetHeight {
  case automatic(CGFloat)
  case fit
  case points(CGFloat)
  case share(CGFloat)

  init?(_ detents: String, initial: CGFloat) {
    let first = detents.split(separator: " ", maxSplits: 1).first ?? ""
    switch first {
    case "": self = .automatic(initial)
    case "medium": self = .share(0.5)
    case "large": self = .share(1)
    case "fit-content": self = .fit
    default:
      let percent = first.hasSuffix("%")
      guard let value = Double(percent ? first.dropLast() : first), value.isFinite,
        value > 0, !percent || value <= 100
      else { return nil }
      self = percent ? .share(CGFloat(value / 100)) : .points(CGFloat(value))
    }
  }

  func resolve(content: CGFloat, available: CGFloat, clearance: CGFloat = 0) -> CGFloat {
    let height: CGFloat
    switch self {
    // The opening size can be a percentage of the document. Resolving it again
    // against the sheet would feed its own height back into the next layout.
    case .automatic(let initial): return max(120, initial > 0 ? initial + clearance : 240)
    case .fit: height = content > 0 ? content + clearance : 240
    case .points(let points): height = points
    case .share(let fraction): height = available * fraction
    }
    return max(1, min(available, height))
  }
}
