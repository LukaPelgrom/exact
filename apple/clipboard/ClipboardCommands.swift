import ExactClipboardAdapter
import ExactClipboardFFI
import ExactModules

#if canImport(UIKit)
  import UIKit
#else
  import AppKit
#endif

@MainActor private let writerKey = unsafeBitCast(ClipboardWriter.self, to: UnsafeRawPointer.self)

@MainActor
func closeClipboardWriter(_ view: SessionView) {
  objc_setAssociatedObject(view, writerKey, nil, .OBJC_ASSOCIATION_ASSIGN)
}

@MainActor
func drainClipboardWrites(_ view: SessionView) {
  guard let session = view.session, let header = view.snapshot?.header else { return }
  var writes: [String] = []
  withUnsafeMutablePointer(to: &writes) { pointer in
    takeClipboardWrites(session, pointer) { context, bytes, count in
      guard count <= ExactClipboardSession.maxClipboardBytes else { return }
      let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
      context?.assumingMemoryBound(to: [String].self).pointee.append(text)
    }
  }
  guard !writes.isEmpty else { return }
  let sessionId = UInt64(header.session)
  let generation = UInt64(header.generation)
  let writer: ClipboardWriter
  if let current = objc_getAssociatedObject(view, writerKey) as? ClipboardWriter,
    current.session == sessionId, current.generation == generation
  {
    writer = current
  } else {
    closeClipboardWriter(view)
    writer = ClipboardWriter(session: sessionId, generation: generation) { [weak view] in
      guard let view, view.session != nil, let header = view.snapshot?.header,
        UInt64(header.session) == sessionId, UInt64(header.generation) == generation
      else { return false }
      #if canImport(UIKit)
        var window = view.window
        #if NAVIGATION
          window = window ?? view.modals.presentedWindow
        #endif
        return window?.windowScene?.activationState == .foregroundActive
      #else
        guard !view.retired, let window = macInputWindow(view) else { return false }
        return NSApp.isActive && window.isVisible && !window.isMiniaturized
      #endif
    }
    objc_setAssociatedObject(view, writerKey, writer, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  for text in writes { writer.input.yield(.write(text)) }
}

#if !canImport(UIKit)
  func activateClipboardPopover(_ host: SessionView, _ anchor: NSView) {
    guard macAccessory, host.window?.isVisible == false, anchor is NSStatusBarButton else { return }
    NSApp.activate(ignoringOtherApps: true)
  }

  // Keep the presenting window visible through the adapter's foreground recheck.
  func afterClipboardWrites(_ view: SessionView, _ close: @escaping @MainActor @Sendable () -> Void)
  {
    let deadline = DispatchTime.now() + .seconds(5)
    @MainActor func finish() {
      guard !view.retired, view.session != nil else { return }
      // A worker can publish the write after the press returns, even without a new scene.
      if macCoreOffMain, !macEditsSettled(view, includingModules: false),
        DispatchTime.now() < deadline
      {
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(8)) { finish() }
        return
      }
      // A hidePopover action runs during acknowledgement, before the usual drain.
      drainClipboardWrites(view)
      guard let writer = objc_getAssociatedObject(view, writerKey) as? ClipboardWriter
      else { return close() }
      writer.input.yield(.close(close))
    }
    MainActor.assumeIsolated { finish() }
  }
#endif

@MainActor
private final class ClipboardWriter {
  let session: UInt64
  let generation: UInt64
  enum Input: Sendable {
    case write(String)
    #if !canImport(UIKit)
      case close(@MainActor @Sendable () -> Void)
    #endif
  }
  let input: AsyncStream<Input>.Continuation
  private let runner: Task<Void, Never>

  init(session: UInt64, generation: UInt64, isCurrent: @escaping @MainActor @Sendable () -> Bool) {
    self.session = session
    self.generation = generation
    let (stream, input) = AsyncStream<Input>.makeStream()
    self.input = input
    runner = Task.detached {
      let door = exact_clipboard_writer_open(session, generation, true)
      defer { if let door { exact_clipboard_writer_close(door) } }
      let adapter = ExactClipboardSession(sessionId: session, canWriteText: isCurrent)
      for await operation in stream {
        guard !Task.isCancelled else { break }
        var text: String
        switch operation {
        case .write(let value): text = value
        #if !canImport(UIKit)
          case .close(let close):
            await close()
            continue
        #endif
        }
        guard let door else { continue }
        let foreground = await isCurrent()
        var request: UInt64 = 0
        let admitted = text.withUTF8 { bytes in
          exact_clipboard_writer_begin(door, bytes.baseAddress, bytes.count, foreground, &request)
        }
        guard admitted else { continue }
        let context = CallContext(
          sessionId: session, generation: generation, owner: session,
          requestId: request, origin: .app, userActivation: false, foreground: foreground)
        do {
          try await adapter.writeText(context: context, args: .init(text: text))
          _ = exact_clipboard_writer_finish(door, request, true)
        } catch {
          _ = exact_clipboard_writer_finish(door, request, false)
        }
      }
      await adapter.destroy(sessionId: session)
    }
  }

  deinit {
    input.finish()
    runner.cancel()
  }
}
