struct ExactSafeAreaInsets {
  var top: Float = 0, right: Float = 0, bottom: Float = 0, left: Float = 0
}
struct ExactLayoutRegions {
  var present = false
  var edges:
    (
      (Float, Float, Float, Float), (Float, Float, Float, Float), (Float, Float, Float, Float),
      (Float, Float, Float, Float), (Float, Float, Float, Float)
    ) = ((0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0))
}
struct ExactSegmentRect { var x: Float = 0, y: Float = 0, width: Float = 0, height: Float = 0 }
struct ExactViewportFold {
  var posture: UInt8 = 0, cols: UInt8 = 1, rows: UInt8 = 1, separating = false
  var hinge_x: Float = 0, hinge_w: Float = 0, hinge_y: Float = 0, hinge_h: Float = 0
  var segment_count: UInt8 = 0
  var segments: (ExactSegmentRect, ExactSegmentRect, ExactSegmentRect, ExactSegmentRect) = (
    .init(), .init(), .init(), .init()
  )
}
struct ExactViewportSample {
  var width: Float = 0, height: Float = 0, font: Float = 16
  var safe_area = ExactSafeAreaInsets()
  var regions = ExactLayoutRegions()
  var keyboard_height: Float = 0
  var fold = ExactViewportFold()
  var preferences: UInt32 = 0
}
struct ExactColumnRect {
  var column: UInt32 = 0, x_px: Float = 0, width_px: Float = 0, visible = false
}
struct ExactReservedRegion {
  let id: UInt32
  let kind, active: UInt8
  let frame: ExactSegmentRect
  let margins: ExactSafeAreaInsets
}
struct ExactReservedRegions {
  let rows: UnsafePointer<ExactReservedRegion>?
  let count: Int
}
func exact_session_resize_native(
  _: UnsafeMutableRawPointer, _: UnsafePointer<ExactViewportSample>, _: Float,
  _: UnsafePointer<ExactNativeBand>?, _: Int, _: UnsafePointer<ExactReservedRegions>
) -> Int32 { fatalError("unexpected reserved regions") }
struct ExactNativeBand { var available: UInt8 = 0 }
