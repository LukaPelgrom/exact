import AppKit

@MainActor
private final class SheetSource {
  private let source = WindowSource()

  struct Sample: Equatable {
    let window: WindowSample
    let embedded: Bool
    let parent: CGRect
    let session: CGRect
    let parentSafe: SIMD4<Float>
    let sessionSafe: SIMD4<Float>

    @MainActor func submit(
      _ handle: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
      _ report: UnsafePointer<ExactOwnerSample>
    ) -> Int32 {
      guard let frames = window.frames else { return -1 }
      var geometry = ExactSheetGeometry(
        pane: window.rect(frames.session), presenter: window.rect(parent),
        session: window.rect(session), display: window.rect(frames.display),
        pane_safe: report.pointee.safe_area, presenter_safe: window.edges(parentSafe),
        session_safe: window.edges(sessionSafe),
        content: window.edges(window.content), screen: window.edges(window.screen),
        has_screen: window.screen == nil ? 0 : 1,
        auxiliary: (window.rect(frames.left), window.rect(frames.right)),
        reads_auxiliary: readsAuxiliary)
      if embedded {
        var document = ExactWindowFrames(
          session: geometry.session, content: window.rect(frames.content),
          display: geometry.display, content_safe: window.edges(frames.safe), page_zoom: 1,
          auxiliary: geometry.auxiliary, reads_auxiliary: readsAuxiliary)
        return reportColumn(handle, id, report, &geometry, &document)
      }
      return reportSheet(handle, id, report, &geometry)
    }
  }

  func sample(_ pane: AppRoutePane, _ host: SessionView, safe: NSEdgeInsets) -> Sample? {
    guard let sheet = pane.window, let document = host.window,
      sheet === document || sheet.contentView === pane,
      let parent = sheet === document ? document : sheet.sheetParent,
      let container = sheet === document ? pane.split : parent.contentView
    else { return nil }
    let window = source.sample(pane, safe: safe)
    func measure(_ view: NSView, in owner: NSWindow) -> (frame: CGRect, safe: SIMD4<Float>) {
      if view === sheet.contentView, let frames = window.frames {
        return (frames.content, frames.safe)
      }
      let local = source.frame(view)
      let rect = owner === sheet ? local : sheet.convertFromScreen(owner.convertToScreen(local))
      let frame = source.topDown(rect, in: sheet)
      let v = macSessionInsets(view) ?? view.safeAreaInsets
      return (frame, SIMD4(Float(v.top), Float(v.right), Float(v.bottom), Float(v.left)))
    }
    let measured = measure(container, in: parent)
    let session = container === host ? measured : measure(host, in: document)
    return Sample(
      window: window, embedded: sheet === document, parent: measured.frame, session: session.frame,
      parentSafe: measured.safe, sessionSafe: session.safe)
  }

  func changed(_ pane: AppRoutePane, _ host: SessionView) {
    // A presenter change can leave its child's own allocation untouched.
    guard let presenter = pane.window, presenter !== host.window else { return }
    for child in presenter.sheets {
      (child.contentView as? AppRoutePane)?.onLayout?()
    }
  }
}
