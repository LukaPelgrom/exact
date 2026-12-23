/// Supply samples at the gesture input boundary and let the UIKit presenter own the layers.
pub(crate) fn swift() -> String {
    let input = r#"@MainActor @inline(__always)
private func cancelFoldAnimations<T: UIView>(_: T, _: CALayer, verticalOnly: Bool) {}
@MainActor @inline(__always)
private func syncFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject, height: CGFloat) {}
@MainActor @inline(__always)
private func cancelFoldGestureHeight<T: AnyObject>(_: T, _: UIView, _: CALayer?) {}
@MainActor @inline(__always)
private func clearFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject) {}

extension SessionView {
    func reorderPaintLayer(_ id: UInt32) -> CALayer? { layers[id] }
}

final class GestureShadow: CALayer {
    var draws = 0
    override func display() { draws += 1 }
}

@MainActor final class GestureInput {
    weak var sessionView: SessionView?
    let shadow = GestureShadow()
    var raw: GestureInput? { self }
    // Gesture transaction
    // Reorder overlay
    func checkLift(in host: SessionView, _ check: (Bool, String) -> Void) {
        let rect = host.bounds
        host.backgroundColor = .blue
        host.snapshot?.parents = [3: 2, 2: 1]
        let row = UIView(frame: rect)
        let outer = UIView(frame: rect)
        host.views = [1: outer, 3: row]
        let list = CALayer()
        list.frame = rect
        host.layers[2] = list

        func pixel() -> [UInt8] {
            let lift = reorderImage(3, rect.size, in: host)
            var rgba = [UInt8](repeating: 0, count: 4)
            rgba.withUnsafeMutableBytes { bytes in
                let ctx = CGContext(data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
                    bytesPerRow: 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
                ctx.translateBy(x: -4, y: -4)
                lift?.render(in: ctx)
            }
            return rgba
        }
        check(pixel() == [0, 0, 255, 255], "a clear row did not lift on the page color")
        outer.backgroundColor = .green
        list.backgroundColor = UIColor.red.withAlphaComponent(0.5).cgColor
        check(pixel() == [0, 255, 0, 255], "a translucent list hid the opaque ancestor")
        list.backgroundColor = UIColor.red.cgColor
        check(pixel() == [255, 0, 0, 255], "the lift missed the nearest paint layer")
        row.backgroundColor = .black
        check(pixel() == [0, 0, 0, 255], "the lift covered the row's own background")
    }

    func releaseTouches(ownedBy: GestureProbe, cancelAt: Double) {}
    func unregister(_ bridge: GestureProbe) {}
}

@MainActor final class GestureProbe {
    let hostSession = GestureInput()
    var omitShadow = false
    let nodeId: UInt64
    let targetDepth: UInt32 = 0
    weak var view: UIView?
    var visual: UIView? { view }
    weak var paintLayer: CALayer?
    var handoffScroll: UIScrollView?
    var dragOriginCenter: CGPoint?
    var lastTime = 0.0, currentTy = 0.0
    init(_ host: SessionView, _ id: UInt32) {
        nodeId = UInt64(id)
        view = host.views[id]
        paintLayer = host.reorderPaintLayer(id)
        hostSession.sessionView = host
    }

    var values: [Double] = [0, 0, 2, -45, 0.5, -1]
    func exact_gesture_sample_transform(_ host: GestureInput, _ id: UInt64, _ now: Double,
                                        _ sample: inout [Double]) -> Bool {
        sample = values
        return false
    }
    func syncGestureShadow(_ host: GestureInput, _ id: UInt64, _ pose: CATransform3D) {
        host.shadow.setNeedsDisplay()
        guard id == nodeId, !omitShadow else { return }
        host.shadow.transform = pose
    }
    // Gesture presenter
}
"#;
    let bridge = include_str!("../../../swift/GestureBridge.swift");
    let section =
        |start: &str, end: &str| &bridge[bridge.find(start).unwrap()..bridge.find(end).unwrap()];
    let transaction = section("  fileprivate func noAnim(", "  func resetRecycledRow(");
    let reorder = include_str!("../../../motion/ReorderGesture.swift");
    let overlay = &reorder[reorder.find("  func reorderImage(").unwrap()..];
    let overlay = overlay.split_once("\n}").unwrap().0;
    let presenter = section(
        "  private func setVisual(",
        "  private func ancestorHitChain(",
    );
    input
        .replace("// Gesture transaction", transaction)
        .replace("// Reorder overlay", overlay)
        .replace("// Gesture presenter", presenter)
}
