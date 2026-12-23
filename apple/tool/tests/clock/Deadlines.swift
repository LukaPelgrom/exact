import Foundation

@main
struct Deadlines {
  static func main() throws {
    var counts = UIUpdateCounts()
    for tick in 1...3600 {
      let deadline = Double(tick) / 60
      counts.commit(at: deadline, deadline: deadline, lowLatency: false)
    }
    guard counts.updates == 3600 && counts.late == 0 else { exit(1) }

    // Pencil input can give one update two commits. Only the final one settles it.
    counts.commit(at: 60.002, deadline: 60, lowLatency: true)
    precondition(counts.updates == 3600 && counts.late == 1)
    counts.commit(at: 61.003, deadline: 61, lowLatency: false)
    counts.commit(at: 61.005, deadline: 61, lowLatency: true)
    counts.observerSeconds = 0.001
    let report = try JSONSerialization.jsonObject(with: Data(counts.report.utf8)) as! [String: Any]
    precondition(report["source"] as? String == "ui-update")
    precondition(report["updates"] as? Int == 3601)
    precondition(report["lateUpdates"] as? Int == 2)
    precondition(report["observer_us"] as? Int == 1000)
    counts = UIUpdateCounts()
    precondition(counts.updates == 0 && counts.late == 0 && counts.observerSeconds == 0)
  }
}
