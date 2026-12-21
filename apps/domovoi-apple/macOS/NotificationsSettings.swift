import App
import SwiftUI

/// What this Mac is notified of, on every server: how loud each kind of news
/// is, a pause, and the muted threads.
struct NotificationsSettings: View {
    @ObservedObject var core: Core

    private var prefs: NotificationSettingsView { core.view.settings.notifications }

    var body: some View {
        Form {
            Section {
                if prefs.pausedUntilMs > 0 {
                    LabeledContent("Paused until \(pausedUntil)") {
                        Button("Resume Now") { set("pausedUntilMs", "0") }
                    }
                } else {
                    LabeledContent("Pause notifications") {
                        Menu("Pause") {
                            Button("For 1 Hour") { pause(until: Date().addingTimeInterval(3600)) }
                            Button("Until Tomorrow, 8:00") { pause(until: tomorrowMorning) }
                        }
                        .fixedSize()
                    }
                }
            }

            Section {
                ForEach(prefs.kinds, id: \.key) { kind in
                    Picker(kind.label, selection: choice(kind.key, kind.value)) {
                        ForEach(prefs.modes, id: \.value) { Text($0.label).tag($0.value) }
                    }
                }
                Picker("Skip turns shorter than", selection: choice("minTurnSecs", "\(prefs.minTurnSecs)")) {
                    ForEach(prefs.minTurnChoices, id: \.value) { Text($0.label).tag($0.value) }
                }
            } header: {
                Text("How Loud")
            } footer: {
                Text("Quiet news goes to Notification Center without a banner or a sound.")
            }

            if !prefs.mutedThreads.isEmpty {
                Section("Muted Threads") {
                    ForEach(prefs.mutedThreads, id: \.id) { thread in
                        LabeledContent(thread.title) {
                            Button("Unmute") { core.update(.muteThread(threadId: thread.id, muted: false)) }
                        }
                    }
                }
            }
        }
        .formStyle(.grouped)
    }

    private func set(_ key: String, _ value: String) {
        core.update(.setNotificationPreference(key: key, value: value))
    }

    private func choice(_ key: String, _ value: String) -> Binding<String> {
        Binding(get: { value }, set: { set(key, $0) })
    }

    private func pause(until date: Date) {
        set("pausedUntilMs", "\(Int64(date.timeIntervalSince1970 * 1000))")
    }

    private var pausedUntil: String {
        Date(timeIntervalSince1970: Double(prefs.pausedUntilMs) / 1000).formatted(date: .abbreviated, time: .shortened)
    }

    private var tomorrowMorning: Date {
        let calendar = Calendar.current
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: .now) ?? .now
        return calendar.date(bySettingHour: 8, minute: 0, second: 0, of: tomorrow) ?? tomorrow
    }
}
