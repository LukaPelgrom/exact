import UIKit

extension SessionView {
  func reportImageFailure(id: UInt32, generation: UInt32, kind: UInt32, source: String) {
    guard currentImage(id, generation, source, kind) != nil else { return }
    notifyImageFailedHook(self, id, generation, kind, source, nil)
  }

  func reportNaturalImageSize(
    id: UInt32, generation: UInt32, kind: UInt32, source: String, size: CGSize?
  ) {
    guard let applied = currentImage(id, generation, source, kind) else { return }
    queueImageSize(applied.header.session, applied.header.revision, id, generation, source, size)
    syncImageLoadSourceHook(self, id, generation, kind, source)
    if let size, size.width > 0, size.height > 0 {
      notifyImageLoadedHook(self, id, generation, kind, source, nil)
    }
  }
}
