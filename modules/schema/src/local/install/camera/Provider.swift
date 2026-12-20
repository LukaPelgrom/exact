@preconcurrency import AVFoundation
import ExactAppModules

import struct ExactModules.CallContext

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

final class CameraModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [Feed.tag: Feed.factory { _, events in Feed(events: events) }]
  }

  func requestCamera(
    context call: CallContext, args: LocalCamera_RequestCameraArgs
  ) async throws -> Bool {
    try await context.request(.camera, for: call)
  }
}

private final class Surface: ExactNativeView {
  let image = AVCaptureVideoPreviewLayer()

  #if os(macOS)
    override func layout() {
      super.layout()
      image.frame = bounds
    }
  #else
    override func layoutSubviews() {
      super.layoutSubviews()
      image.frame = bounds
      guard let connection = image.connection, connection.isVideoOrientationSupported else {
        return
      }
      switch window?.windowScene?.interfaceOrientation {
      case .landscapeLeft: connection.videoOrientation = .landscapeLeft
      case .landscapeRight: connection.videoOrientation = .landscapeRight
      case .portraitUpsideDown: connection.videoOrientation = .portraitUpsideDown
      default: connection.videoOrientation = .portrait
      }
    }
  #endif
}

private final class Feed: LocalCamera_CameraPreview {
  private let surface = Surface()
  private let capture = Capture()
  private var active = true
  override var view: ExactNativeView { surface }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    #if os(macOS)
      surface.wantsLayer = true
      surface.layer?.addSublayer(surface.image)
    #else
      surface.layer.addSublayer(surface.image)
    #endif
    surface.image.session = capture.session
    surface.image.videoGravity = .resizeAspectFill
    capture.start { [weak self] ok in
      guard let self, active else { return }
      surface.needsCameraLayout()
      if !ok { try? emitUnavailable("Camera unavailable") }
    }
  }

  override func destroy() {
    active = false
    capture.stop { [surface] in surface.image.session = nil }
  }
}

extension Surface {
  fileprivate func needsCameraLayout() {
    #if os(macOS)
      needsLayout = true
    #else
      setNeedsLayout()
    #endif
  }
}

// Only this queue starts, stops or changes the capture graph.
private final class Capture: @unchecked Sendable {
  let session = AVCaptureSession()
  private let queue = DispatchQueue(label: "camera.preview")

  func start(_ ready: @escaping @MainActor @Sendable (Bool) -> Void) {
    queue.async { [self] in
      guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
        let lens = AVCaptureDevice.default(for: .video),
        let input = try? AVCaptureDeviceInput(device: lens), session.canAddInput(input)
      else { return DispatchQueue.main.async { ready(false) } }
      session.addInput(input)
      session.startRunning()
      let running = session.isRunning
      DispatchQueue.main.async { ready(running) }
    }
  }

  func stop(_ detached: @escaping @MainActor @Sendable () -> Void) {
    queue.async { [self] in
      if session.isRunning { session.stopRunning() }
      DispatchQueue.main.async(execute: detached)
    }
  }
}
