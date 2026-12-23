import ExactAppModules
import MapKit

@main struct Viewport {
  @MainActor static func main() throws {
    let world = MKMapRect.world
    let width = world.size.width
    func visible(
      _ rect: MKMapRect, _ size: CGSize = CGSize(width: 512, height: 256),
      latitude: Double = 0, longitude: Double = 0
    ) -> MapRegion? {
      MapRegion.visible(
        center: CLLocationCoordinate2D(latitude: latitude, longitude: longitude),
        rect: rect, size: size)
    }

    let full = visible(world)!
    precondition(full.bounds.west == -180 && full.bounds.east == 180 && full.zoom == 0)
    let phone = visible(world, CGSize(width: 390, height: 320))!
    let map = MapInstance(events: ExactNativeEvents(emit: { _, _ in }, onIntrinsicSize: { _ in }))
    defer { map.destroy() }
    try map.update(.init(center: phone.center, zoom: phone.zoom))
    precondition(phone.zoom == 0 && phone.bounds == full.bounds)
    let close = visible(MKMapRect(x: 0, y: 0, width: 1, height: 1))!
    precondition(close.zoom == 22)
    for zoom in [-1.0, 23.0] {
      try map.update(.init(center: phone.center, zoom: zoom))
    }

    // Two moves in a row: the app's answer to the first arrives after the second.
    map.view.frame = CGRect(x: 0, y: 0, width: 320, height: 300)
    map.view.layoutSubtreeIfNeeded()
    let camera = map.view.subviews.compactMap { $0 as? MKMapView }.first!
    func move(_ longitude: Double) -> MapRegion {
      let point = MKMapPoint(CLLocationCoordinate2D(latitude: 10, longitude: longitude))
      let side = width / 16
      camera.setVisibleMapRect(
        MKMapRect(x: point.x - side / 2, y: point.y - side / 2, width: side, height: side),
        animated: false)
      return MapRegion.visible(
        center: camera.centerCoordinate, rect: camera.visibleMapRect, size: camera.bounds.size)!
    }
    let first = move(20)
    let second = move(40)
    try map.update(.init(center: first.center, zoom: first.zoom))
    precondition(camera.centerCoordinate.longitude == second.center.longitude)
    try map.update(.init(center: second.center, zoom: second.zoom))
    precondition(camera.centerCoordinate.longitude == second.center.longitude)
    try map.update(.init(center: MapCenter(latitude: 10, longitude: 60), zoom: second.zoom))
    precondition(abs(camera.centerCoordinate.longitude - 60) < 0.001)

    let half = MKMapRect(x: width / 2, y: 0, width: width / 2, height: width)
    let edge = visible(half)!
    precondition(edge.bounds.west == 0 && edge.bounds.east == 180)
    let crossing = visible(half.offsetBy(dx: width / 4, dy: 0))!
    precondition(crossing.bounds.west == 90 && crossing.bounds.east == -90)
    precondition(visible(world, .zero) == nil)
    precondition(visible(.null) == nil)
    precondition(visible(MKMapRect(x: 0, y: 0, width: 0, height: width)) == nil)
    precondition(visible(world, CGSize(width: CGFloat.greatestFiniteMagnitude, height: 1)) == nil)
    precondition(visible(world, latitude: .nan) == nil)
    precondition(visible(world, longitude: .infinity) == nil)
    let pole = visible(world, latitude: 90.01, longitude: -180.01)!
    precondition(pole.center.latitude == 90 && pole.center.longitude == -180)
  }
}
