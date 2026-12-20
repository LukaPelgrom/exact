import CoreLocation
import ExactAppModules
import ExactModules
import Foundation

final class RecorderModule: ExactModule {
  private let track = Track()

  func start(context call: CallContext, args: LocalRecorder_StartArgs) async throws -> String {
    try await context.present(call) { _, reply in
      let manager = self.track.manager
      manager.delegate = self.track
      switch manager.authorizationStatus {
      case .notDetermined:
        self.track.prompt = reply
        manager.requestWhenInUseAuthorization()
      case .authorizedWhenInUse:
        let modes = Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String]
        manager.allowsBackgroundLocationUpdates = modes?.contains("location") == true
        manager.pausesLocationUpdatesAutomatically = false
        manager.startUpdatingLocation()
        reply.send("Recording")
      default:
        throw ModuleCallError.grantDenied(capability: "geolocation")
      }
      return { self.track.stop() }
    }
  }

  func stop(context: CallContext, args: LocalRecorder_StopArgs) async throws -> String {
    track.stop()
    return "Stopped"
  }

  func samples(context: CallContext) -> AsyncStream<String> {
    track.samples.stream
  }

  override func destroy() {
    track.stop()
    track.samples.continuation.finish()
  }
}

@MainActor
private final class Track: NSObject, @preconcurrency CLLocationManagerDelegate {
  let manager = CLLocationManager()
  var prompt: ExactSDKReply<String>?
  let samples = AsyncStream<String>.makeStream(bufferingPolicy: .bufferingNewest(32))

  func stop() {
    manager.stopUpdatingLocation()
    manager.delegate = nil
    prompt?.fail(ModuleCallError.grantDenied(capability: "geolocation"))
    prompt = nil
  }

  func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
    switch manager.authorizationStatus {
    case .notDetermined where prompt != nil: break
    case .authorizedWhenInUse:
      prompt?.send("Press Start to record.")
      prompt = nil
    default: stop()
    }
  }

  func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
    guard manager.delegate === self, case .authorizedWhenInUse = manager.authorizationStatus else {
      return
    }
    for location in locations {
      let time = String(location.timestamp.timeIntervalSince1970)
      print("TrackProbe sample", time)
      samples.continuation.yield(time)
    }
  }
}
