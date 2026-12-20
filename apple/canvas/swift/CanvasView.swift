import UIKit

#if CANVAS
  final class CanvasBackingBudget {
    let physical = ProcessInfo.processInfo.physicalMemory
    var charged: UInt64 = 0
  }
#endif

final class CanvasView: UIView, CanvasPresenting {
  private var presented: (revision: UInt64, box: CGRect)?
  #if CANVAS
    private var backing: CGContext?
    private var bitmap: CGImage?
    private var replay = Replay()
    var budget: CanvasBackingBudget?
    private var charge: UInt64 = 0
    #if CANVAS_ACCEPTANCE
      enum AllocationSeed { case fail, dropPrevious }
      var allocationSeed: AllocationSeed?
    #endif

    deinit { budget?.charged -= charge }
  #else
    private var drawing: CanvasPublication?
  #endif

  private struct Replay {
    var transform = CGAffineTransform.identity
    var path = CGMutablePath()
    #if CANVAS_DEVELOPMENT
      var segments = 0
    #endif
  }
  #if CANVAS_DEVELOPMENT
    struct Work: Equatable {
      var draws = 0, commands = 0, pathSegments = 0, marks = 0
      var milliseconds = 0.0
    }
    private(set) var work = Work()
    private let seed: String? = {
      let args = CommandLine.arguments
      guard let index = args.firstIndex(of: "--canvas-seed"), index + 1 < args.count else {
        return nil
      }
      return args[index + 1]
    }()
  #endif

  override init(frame: CGRect) {
    super.init(frame: frame)
    isOpaque = false
    contentMode = .redraw
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create a canvas with its accepted scene box")
  }

  override var contentScaleFactor: CGFloat {
    didSet {
      if contentScaleFactor != oldValue { setNeedsDisplay() }
    }
  }

  #if !CANVAS
    override func didMoveToWindow() {
      super.didMoveToWindow()
      if window != nil, traitCollection.displayScale != contentScaleFactor {
        contentScaleFactor = traitCollection.displayScale
      }
    }
  #endif

  @discardableResult
  func present(_ canvas: CanvasPublication) -> String? {
    #if CANVAS_DEVELOPMENT
      if seed == "stale-list" && presented != nil && presented?.revision != canvas.revision {
        return nil
      }
      if seed == "quiet-redraw" { invalidate() }
    #endif
    let boxChanged = presented?.box != canvas.box
    guard boxChanged || presented?.revision != canvas.revision else { return nil }
    #if CANVAS
      let reset = canvas.reset || boxChanged
      if canvas.scale > 0 {
        if let failure = updateBacking(canvas, reset: reset) { return failure }
        if contentScaleFactor != canvas.scale { contentScaleFactor = canvas.scale }
      } else if reset {
        clearBacking()
      }
    #else
      drawing = canvas
    #endif
    presented = (canvas.revision, canvas.box)
    if boxChanged { frame = canvas.box }
    invalidate()
    return nil
  }

  private func invalidate() {
    #if CANVAS_DEVELOPMENT
      work.marks += 1
    #endif
    setNeedsDisplay()
  }

  #if CANVAS
    private func clearBacking() {
      bitmap = nil
      backing = nil
      replay = Replay()
      budget?.charged -= charge
      charge = 0
    }

    private func updateBacking(_ canvas: CanvasPublication, reset: Bool) -> String? {
      guard let budget else {
        preconditionFailure("attach the session's canvas budget before presenting")
      }
      let size = canvas.box.size
      let scale = canvas.scale
      let width = UInt64(exactly: (size.width * scale).rounded()) ?? UInt64.max
      let height = UInt64(exactly: (size.height * scale).rounded()) ?? UInt64.max
      let hasCommands = !canvas.commands.isEmpty
      let replacing = reset || backing == nil
      let retained = hasCommands && replacing ? budget.charged : budget.charged - charge
      let limit = exact_canvas_backing_limit(width, height, retained, budget.physical)
      if limit != 0 {
        clearBacking()
        frame = .zero
        presented = nil
        invalidate()
        switch limit {
        case 1: return "backing exceeds the native canvas side limit"
        case 2: return "backing exceeds the native canvas area limit"
        default: return "backing exceeds the native canvas memory budget"
        }
      }
      if !hasCommands {
        if reset { clearBacking() }
        return nil
      }
      let context: CGContext?
      #if CANVAS_ACCEPTANCE
        if let allocationSeed {
          self.allocationSeed = nil
          if allocationSeed == .dropPrevious {
            clearBacking()
            invalidate()
          }
          context = nil
        } else {
          context = replacing ? makeBacking(Int(width), Int(height), scale) : backing
        }
      #else
        context = replacing ? makeBacking(Int(width), Int(height), scale) : backing
      #endif
      guard let context else { return "could not allocate the canvas backing" }
      var next = replacing ? Replay() : replay
      drawCommands(canvas.commands, in: context, state: &next)
      // A reused context follows the recorder even if UIKit cannot snapshot it.
      if !replacing { replay = next }
      guard let image = context.makeImage() else {
        return "could not create a canvas backing image"
      }
      if replacing {
        budget.charged -= charge
        charge = 8 * width * height
        budget.charged += charge
        backing = context
      }
      replay = next
      bitmap = image
      return nil
    }

    #if CANVAS_DEVELOPMENT || CANVAS_ACCEPTANCE
      func mapInk() -> [String: Int] {
        guard let backing, let memory = backing.data else { return [:] }
        let pixels = memory.assumingMemoryBound(to: UInt8.self)
        var (line, train, trainRows, lineColumns, trainColumns) = (0, 0, 0, 0, 0)
        for y in 0..<backing.height {
          for x in 0..<backing.width {
            let i = y * backing.bytesPerRow + x * 4
            guard pixels[i + 3] == 255 else { continue }
            switch (pixels[i], pixels[i + 1], pixels[i + 2]) {
            case (191, 191, 191):
              line += 1
              lineColumns += x
            case (41, 128, 230):
              train += 1
              trainRows += y
              trainColumns += x
            default: break
            }
          }
        }
        return [
          "line": line, "train": train, "trainRow": train == 0 ? -1 : trainRows / train,
          "railColumn": line == 0 ? -1 : lineColumns / line,
          "trainColumn": train == 0 ? -1 : trainColumns / train,
          "pixelWidth": backing.width,
        ]
      }
    #endif

    private func makeBacking(_ width: Int, _ height: Int, _ scale: CGFloat) -> CGContext? {
      guard width > 0, height > 0, let rgb = CGColorSpace(name: CGColorSpace.sRGB),
        let context = CGContext(
          data: nil, width: width, height: height, bitsPerComponent: 8,
          bytesPerRow: 0, space: rgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { return nil }
      context.translateBy(x: 0, y: CGFloat(height))
      context.scaleBy(x: scale, y: -scale)
      context.setFillColor(CGColor(gray: 0, alpha: 1))
      context.setStrokeColor(CGColor(gray: 0, alpha: 1))
      context.setLineWidth(1)
      return context
    }
  #endif

  override func draw(_ rect: CGRect) {
    guard let context = UIGraphicsGetCurrentContext() else { return }
    #if CANVAS
      guard let bitmap else { return }
      context.saveGState()
      context.translateBy(x: 0, y: bounds.height)
      context.scaleBy(x: 1, y: -1)
      context.draw(bitmap, in: bounds)
      context.restoreGState()
    #else
      guard let drawing else { return }
      context.saveGState()
      defer { context.restoreGState() }
      let black = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
      context.setFillColor(black)
      context.setStrokeColor(black)
      context.setLineWidth(1)
      var state = Replay()
      drawCommands(drawing.commands, in: context, state: &state)
    #endif
  }

  private func drawCommands<Commands: Sequence>(
    _ commands: Commands, in context: CGContext, state: inout Replay
  )
  where Commands.Element == CanvasCommand {
    #if CANVAS_DEVELOPMENT
      let start = CACurrentMediaTime()
      defer {
        work.draws += 1
        work.milliseconds += (CACurrentMediaTime() - start) * 1000
      }
    #endif
    for command in commands {
      #if CANVAS_DEVELOPMENT
        work.commands += 1
        switch command {
        case .beginPath: state.segments = 0
        case .move, .line, .quad, .cubic, .closePath: state.segments += 1
        case .fill: work.pathSegments += state.segments
        case .stroke: work.pathSegments += 2 * state.segments
        default: break
        }
      #endif
      switch command {
      case .setTransform(let matrix):
        #if CANVAS_DEVELOPMENT
          if seed == "ignore-transform" { continue }
        #endif
        state.transform = matrix
      case .fillColor(let color): context.setFillColor(color)
      case .strokeColor(let color): context.setStrokeColor(color)
      case .lineWidth(let width): context.setLineWidth(width)
      case .beginPath: if !state.path.isEmpty { state.path = CGMutablePath() }
      case .move(let point): state.path.move(to: point)
      case .line(let point):
        if state.path.isEmpty { state.path.move(to: point) } else { state.path.addLine(to: point) }
      case .quad(let control, let end): state.path.addQuadCurve(to: end, control: control)
      case .cubic(let first, let second, let end):
        state.path.addCurve(to: end, control1: first, control2: second)
      case .closePath: state.path.closeSubpath()
      case .fill(let rule):
        context.addPath(state.path)
        context.fillPath(using: rule)
      case .stroke:
        if state.transform.isIdentity {
          context.addPath(state.path)
          context.strokePath()
        } else {
          // Stroke in user space so the current matrix affects the pen.
          var inverse = state.transform.inverted()
          guard let userPath = state.path.copy(using: &inverse) else { continue }
          transformed(context, state.transform) {
            context.addPath(userPath)
            context.strokePath()
          }
        }
      case .fillRect(let rect):
        transformed(context, state.transform) { context.fill(rect) }
      case .strokeRect(let rect):
        transformed(context, state.transform) {
          let box = rect.standardized
          if box.width > 0 && box.height > 0 {
            context.stroke(box)
          } else if box.width > 0 || box.height > 0 {
            context.move(to: box.origin)
            context.addLine(to: CGPoint(x: box.maxX, y: box.maxY))
            context.strokePath()
          }
        }
      case .clearRect(let rect):
        #if CANVAS_DEVELOPMENT
          if seed == "drop-rect" { continue }
        #endif
        transformed(context, state.transform) { context.clear(rect) }
      }
    }
  }
}

private func transformed(_ context: CGContext, _ matrix: CGAffineTransform, draw: () -> Void) {
  if matrix.isIdentity {
    draw()
    return
  }
  context.saveGState()
  context.concatenate(matrix)
  draw()
  context.restoreGState()
}
