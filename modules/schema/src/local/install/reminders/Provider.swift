@preconcurrency import EventKit
import ExactAppModules
import ExactModules
import Foundation

final class RemindersModule: ExactModule {
  private let store = EKEventStore()

  func addReminder(
    context call: CallContext, args: LocalReminders_AddReminderArgs
  ) async throws -> String {
    guard #available(iOS 17, macOS 14, *) else {
      throw ModuleCallError.declaredRefusal(reason: "Reminders require iOS 17 or macOS 14.")
    }
    guard let zone = TimeZone(identifier: args.timeZone) else {
      throw ModuleCallError.invalidArgument(
        field: "timeZone", detail: "Use a time zone identifier.")
    }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = zone
    guard !args.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      let year = Int(exactly: args.year), (1...9999).contains(year),
      let month = Int(exactly: args.month), (1...12).contains(month),
      let day = Int(exactly: args.day), (1...31).contains(day),
      let hour = Int(exactly: args.hour), (0...23).contains(hour),
      let minute = Int(exactly: args.minute), (0...59).contains(minute)
    else {
      throw ModuleCallError.invalidArgument(
        field: "title", detail: "Supply a title and a valid date and time.")
    }
    let due = DateComponents(
      calendar: calendar, timeZone: zone,
      year: year, month: month, day: day, hour: hour, minute: minute)
    guard due.isValidDate(in: calendar) else {
      throw ModuleCallError.invalidArgument(
        field: "hour", detail: "That local time does not exist.")
    }
    guard try await store.requestFullAccessToReminders() else {
      throw ModuleCallError.grantDenied(capability: "reminders.write")
    }
    try Task.checkCancellation()
    guard let list = store.defaultCalendarForNewReminders() else {
      throw ModuleCallError.declaredRefusal(reason: "Choose a default reminders list.")
    }
    let reminder = EKReminder(eventStore: store)
    reminder.calendar = list
    reminder.title = args.title
    reminder.timeZone = zone
    reminder.startDateComponents = due
    reminder.dueDateComponents = due
    reminder.addAlarm(EKAlarm(relativeOffset: 0))
    try store.save(reminder, commit: true)
    return reminder.calendarItemIdentifier
  }
}
