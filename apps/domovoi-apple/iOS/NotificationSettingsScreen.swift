import App
import SwiftUI
import UserNotifications

/// Per-device Notifications & Live Activities configuration (stored in the App
/// Group container and synced to each connected server).
struct NotificationSettingsScreen: View {
    @ObservedObject var core: Core
    @State private var prefs = DeviceNotificationPrefs.load()
    @State private var authStatus: UNAuthorizationStatus?
    @Environment(\.scenePhase) private var scenePhase

    private let lingerOptions: [(label: String, secs: UInt32)] = [
        ("Immediately", 0),
        ("30 seconds", 30),
        ("2 minutes", 120),
        ("5 minutes", 300),
    ]

    private let minCompletionOptions: [(label: String, secs: UInt32)] = [
        ("Always", 0),
        ("15 seconds", 15),
        ("30 seconds", 30),
        ("1 minute", 60),
    ]

    var body: some View {
        Form {
            Section {
                LabeledContent("System permission", value: permissionLabel)
                if authStatus == .notDetermined {
                    Button("Allow Notifications") {
                        AppDelegate.requestPush()
                        Task {
                            for _ in 0..<20 where authStatus == .notDetermined {
                                try? await Task.sleep(for: .milliseconds(400))
                                await refreshPermission()
                            }
                        }
                    }
                } else if authStatus == .denied, let url = URL(string: UIApplication.openSettingsURLString) {
                    Link("Open iOS Notification Settings", destination: url)
                }

                if prefs.isPausedNow {
                    HStack {
                        Label(
                            prefs.focusPauseAll == true
                                ? "Paused by active Focus Filter"
                                : prefs.pausedUntilDate.map { "Muted until \($0.formatted(date: .omitted, time: .shortened))" } ?? "Alerts muted",
                            systemImage: "bell.slash.fill"
                        )
                        .foregroundStyle(.orange)
                        Spacer()
                        Button("Unmute") {
                            prefs.unpause()
                            commit()
                        }
                        .buttonStyle(.borderless)
                    }
                } else {
                    Menu {
                        Button("Mute for 1 Hour") {
                            prefs.pause(forHours: 1)
                            commit()
                        }
                        Button("Mute Until Tomorrow (8:00 AM)") {
                            prefs.pauseUntilTomorrowMorning()
                            commit()
                        }
                    } label: {
                        Label("Quick Mute…", systemImage: "moon.zzz")
                    }
                }
            } header: {
                Text("Status")
            }

            Section {
                Picker("Mode", selection: $prefs.liveActivityMode) {
                    ForEach(LiveActivityMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }
                Text(prefs.liveActivityMode.description)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                Picker("Keep finished card", selection: $prefs.liveActivityLingerSecs) {
                    ForEach(lingerOptions, id: \.secs) { opt in
                        Text(opt.label).tag(opt.secs)
                    }
                }
                Picker("Detail level", selection: $prefs.liveActivityPrivacy) {
                    ForEach(LiveActivityPrivacy.allCases) { level in
                        Text(level.label).tag(level)
                    }
                }
                Text(prefs.liveActivityPrivacy.description)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            } header: {
                Text("Live Activities & Dynamic Island")
            } footer: {
                Text("Short foreground turns under 12 seconds never spawn a Live Activity. Reading a finished thread dismisses its card immediately.")
            }

            Section {
                alertPicker("Approvals", selection: $prefs.approvals)
                alertPicker("Questions", selection: $prefs.questions)
                alertPicker("Secret requests", selection: $prefs.secrets)
                alertPicker("Plan ready", selection: $prefs.planReady)
                alertPicker("Failures", selection: $prefs.failures)
                alertPicker("Finished turns", selection: $prefs.completions)
                if prefs.completions != .off {
                    Picker("Skip turns shorter than", selection: $prefs.minCompletionSecs) {
                        ForEach(minCompletionOptions, id: \.secs) { opt in
                            Text(opt.label).tag(opt.secs)
                        }
                    }
                }
                alertPicker("Pull requests", selection: $prefs.pullRequests)
            } header: {
                Text("Alert Urgency")
            } footer: {
                Text("Active Live Activities automatically suppress duplicate banners and sounds for the same event.")
            }

            Section {
                LabeledContent("Alert encryption") {
                    Label(
                        PushCrypto.publicKeyBase64Url() != nil ? "End-to-end encrypted" : "Unavailable",
                        systemImage: "lock.shield.fill"
                    )
                    .font(TypeRole.meta)
                    .foregroundStyle(PushCrypto.publicKeyBase64Url() != nil ? Tint.success : .secondary)
                }
            } header: {
                Text("Privacy")
            } footer: {
                Text("Alert notifications are encrypted on your server using this device's P-256 key and decrypted locally in the Notification Service Extension. Apple never sees thread titles, commands, or answers.")
            }

            if !prefs.mutedThreads.isEmpty {
                Section("Muted Threads") {
                    ForEach(prefs.mutedThreads, id: \.self) { tid in
                        let title = core.view.sidebar.listedRows.first(where: { $0.id == tid })?.title ?? tid
                        HStack {
                            Text(title).lineLimit(1)
                            Spacer()
                            Button("Unmute") {
                                prefs.mutedThreads.removeAll { $0 == tid }
                                commit()
                            }
                            .buttonStyle(.borderless)
                            .font(TypeRole.meta)
                        }
                    }
                }
            }
        }
        .navigationTitle("Notifications")
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: prefs) { _, _ in commit() }
        .onAppear {
            prefs = DeviceNotificationPrefs.load()
            Task { await refreshPermission() }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active {
                Task { await refreshPermission() }
            }
        }
    }

    private func alertPicker(_ title: String, selection: Binding<DeviceAlertMode>) -> some View {
        Picker(title, selection: selection) {
            ForEach(DeviceAlertMode.allCases) { mode in
                Text(mode.label).tag(mode)
            }
        }
    }

    private var permissionLabel: String {
        switch authStatus {
        case .authorized, .provisional, .ephemeral: "Allowed"
        case .denied: "Off"
        case .notDetermined: "Not asked yet"
        default: "…"
        }
    }

    private func refreshPermission() async {
        authStatus = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    private func commit() {
        prefs.save()
        SystemSurfaces.shared.syncPreferences(core)
        SystemSurfaces.shared.sync(core)
    }
}
