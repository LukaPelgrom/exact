import UIKit

extension SessionView {
  func sendMarkedInput(_ id: UInt32, _ text: String, _ capture: FieldCapture) -> Bool {
    guard let target = snapshot?.nativeTarget(id) else { return false }
    if nativeInput(target, .markedinput, request: capture.isSecure ? 1 : 0, value: text) {
      consumeQueuedFieldCapture(id, capture)
      rememberFieldDelivery(id, text)
    } else {
      settleFields()
    }
    return true
  }
}
