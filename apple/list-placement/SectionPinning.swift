import CoreGraphics

@MainActor protocol SectionHeading {
  var natural: CGFloat { get }
  func move(to edge: CGFloat)
}

extension Array where Element: SectionHeading {
  @MainActor func pinSections(clipTop: CGFloat, edge: CGFloat, previous: Range<Int>?) -> Range<Int>
  {
    func through(_ y: CGFloat) -> Int {
      var lo = 0
      var hi = count
      while lo < hi {
        let mid = (lo + hi) / 2
        if self[mid].natural <= y { lo = mid + 1 } else { hi = mid }
      }
      return lo
    }

    // A translucent bar can show the section at the clip top and every
    // heading between there and the adjusted edge.
    let end = through(edge)
    let start = clipTop < edge ? through(clipTop) : end
    let current = Swift.max(0, start - 1)..<end
    if current == previous {
      // Earlier sections have already reached their travel limits.
      if let last = current.last { self[last].move(to: edge) }
    } else {
      // After a rebind any of the mounted views can have an old offset.
      for i in previous ?? indices where !current.contains(i) { self[i].move(to: self[i].natural) }
      for i in current { self[i].move(to: edge) }
    }
    return current
  }
}
