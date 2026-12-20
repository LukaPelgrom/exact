func createAppSession(
  _ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float,
  _ openAtCreation: Bool = true
) -> UnsafeMutableRawPointer? { preconditionFailure("mount the account origin's view") }
#if DEVELOPMENT
  let exact_session_development_sites = exact_account_view_development_sites
#endif
let exact_session_open = exact_account_view_open
let exact_session_resize = exact_account_view_resize
let exact_session_run = exact_account_view_run
let exact_session_take = exact_account_view_take
let exact_session_free = exact_account_view_free
let exact_session_error = exact_account_view_error
let exact_session_acknowledge = exact_account_view_acknowledge
let exact_session_refuse = exact_account_view_refuse
let exact_session_scrolled = exact_account_view_scrolled
let exact_session_press = exact_account_view_press
let exact_session_text = exact_account_view_text
let exact_session_live_clock = exact_account_view_live_clock
let exact_session_deadline = exact_account_view_deadline
let exact_session_wake = exact_account_view_wake
let exact_session_scroll_quiet = exact_account_view_scroll_quiet
let exact_session_scroll_interactive = exact_account_view_scroll_interactive
let exact_session_take_renewed = exact_account_view_take_renewed

/// The manifest's sign-in record: issuer, endpoints, client, callback, secret, scopes, grants.
func accountOriginRecord() -> String { "com.example.app:/record" }

func accountOriginAuthorize(
  _ view: SessionView, _ url: String, _ callback: String,
  _ done: @escaping AccountOriginHost.SheetDone
) {
  guard let request = URL(string: url) else { return done(2, nil) }
  startAuthSignIn(view, requestUrl: request, callbackUri: callback) {
    switch $0 {
    case .callback(let returned): done(0, returned)
    case .cancelled: done(1, nil)
    case .refused, .failed: done(2, nil)
    }
  }
}

extension AccountOriginEntries {
  /// The linked origin's entries, with the build's sign-in record.
  static func linked(
    record: String, support: String, appId: String, viewport: (Float, Float, Float),
    measure: @escaping ExactMeasure
  ) -> AccountOriginEntries {
    AccountOriginEntries(
      begin: { host, plan in
        exact_account_origin_begin(
          plan, record, support, appId, viewport.0, viewport.1, viewport.2, measure, host)!
      },
      pump: { exact_account_origin_pump($0) },
      mount: { exact_account_origin_mount($0) },
      view: { exact_account_origin_view($0) },
      refused: { origin in
        var length = 0
        guard let why = exact_account_origin_refused(origin, &length) else { return nil }
        return String(decoding: UnsafeBufferPointer(start: why, count: length), as: UTF8.self)
      },
      protectedData: { exact_account_origin_protected_data($0) },
      deadline: { exact_account_origin_deadline_ns($0) },
      free: { exact_account_origin_free($0) },
      authorized: { exact_account_origin_authorized($0, $1, $2, $3) },
      answered: { done, status, headers, body in
        headers.withUnsafeBytes { h in
          body.withUnsafeBytes { b in
            exact_account_origin_answered(
              done, status, h.bindMemory(to: UInt8.self).baseAddress, h.count,
              b.bindMemory(to: UInt8.self).baseAddress, b.count)
          }
        }
      },
      bodyCeiling: exact_account_origin_body_ceiling())
  }
}
