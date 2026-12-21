import Foundation

/// Pure-Swift Companion appearance carried into widgets, Live Activities, and
/// extensions (zero dependency on `App` / Rust FFI).
struct WidgetCompanionLook: Codable, Hashable, Sendable {
    var bodyHexLight: UInt32
    var bodyHexDark: UInt32
    var eyeShape: String     // circle | oval | pill | sleepy
    var pupilScale: Double   // ~0.46 - 0.79
    var accessory: String    // none | halo | sprout | headphones | glasses | antenna | ...

    static let fallback = WidgetCompanionLook(
        bodyHexLight: 0x3B82F6,
        bodyHexDark: 0x60A5FA,
        eyeShape: "circle",
        pupilScale: 0.62,
        accessory: "none"
    )
}

/// How an event category alerts the user on this device.
/// Matches Rust `push::AlertMode` camelCase wire names.
enum DeviceAlertMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case timeSensitive
    case active
    case passive
    case off

    var id: String { rawValue }

    var label: String {
        switch self {
        case .timeSensitive: "Time-Sensitive"
        case .active: "Standard"
        case .passive: "Quiet"
        case .off: "Off"
        }
    }

    var description: String {
        switch self {
        case .timeSensitive: "Breaks through Focus with sound"
        case .active: "Banner with sound"
        case .passive: "Silent entry in Notification Center"
        case .off: "Never alert"
        }
    }
}

/// Which Live Activity model this device uses.
/// Matches Rust `push::LiveActivityPolicy`.
enum LiveActivityMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case fleet
    case pinnedOnly
    case attentionOnly
    case off

    var id: String { rawValue }

    var label: String {
        switch self {
        case .fleet: "Mission Control"
        case .pinnedOnly: "Pinned Only"
        case .attentionOnly: "Attention Only"
        case .off: "Off"
        }
    }

    var description: String {
        switch self {
        case .fleet: "One calm card for all running & waiting agents, plus up to 2 pinned threads."
        case .pinnedOnly: "Only threads you explicitly pin appear on the Lock Screen or Island."
        case .attentionOnly: "Only appears when an agent waits on you (approval, question, secret)."
        case .off: "Never start Live Activities automatically."
        }
    }
}

/// Live Activity detail level (alerts are always E2EE when the server supports it).
/// Matches Rust `push::PrivacyLevel`.
enum LiveActivityPrivacy: String, Codable, CaseIterable, Identifiable, Sendable {
    case full
    case redacted
    case minimal

    var id: String { rawValue }

    var label: String {
        switch self {
        case .full: "Full"
        case .redacted: "Redacted"
        case .minimal: "Minimal"
        }
    }

    var description: String {
        switch self {
        case .full: "Shows titles, commands, files, and progress."
        case .redacted: "Shows step kind and progress counts, never text."
        case .minimal: "Shows status and counts only."
        }
    }
}

/// Per-device notification and Live Activity preferences, stored in the App Group
/// container and synced to each connected server via `PUT /api/domovoi/push/preferences`.
struct DeviceNotificationPrefs: Codable, Equatable, Sendable {
    var pausedUntilMs: Int64?
    var approvals: DeviceAlertMode = .timeSensitive
    var questions: DeviceAlertMode = .timeSensitive
    var secrets: DeviceAlertMode = .timeSensitive
    var planReady: DeviceAlertMode = .active
    var failures: DeviceAlertMode = .active
    var completions: DeviceAlertMode = .passive
    var minCompletionSecs: UInt32 = 20
    var pullRequests: DeviceAlertMode = .passive
    var liveActivityMode: LiveActivityMode = .fleet
    var liveActivityPrivacy: LiveActivityPrivacy = .full
    var liveActivityLingerSecs: UInt32 = 120
    var mutedThreads: [String] = []
    var mutedProjects: [String] = []

    /// Focus Filter overrides (set by `DomovoiFocusFilter`, cleared when Focus ends).
    var focusPauseAll: Bool?
    var focusDisableLiveActivities: Bool?
    var focusServerId: String?

    static let `default` = DeviceNotificationPrefs()

    var isPausedNow: Bool {
        if focusPauseAll == true { return true }
        guard let until = pausedUntilMs else { return false }
        return Double(until) > Date().timeIntervalSince1970 * 1000
    }

    var pausedUntilDate: Date? {
        guard let until = pausedUntilMs, Double(until) > Date().timeIntervalSince1970 * 1000 else { return nil }
        return Date(timeIntervalSince1970: Double(until) / 1000)
    }

    var effectiveLiveActivityMode: LiveActivityMode {
        if focusDisableLiveActivities == true { return .off }
        return liveActivityMode
    }

    func isMuted(threadId: String, projectId: String = "") -> Bool {
        mutedThreads.contains(threadId) || (!projectId.isEmpty && mutedProjects.contains(projectId))
    }

    mutating func toggleMute(threadId: String) {
        if let idx = mutedThreads.firstIndex(of: threadId) {
            mutedThreads.remove(at: idx)
        } else {
            mutedThreads.append(threadId)
        }
    }

    mutating func pause(forHours hours: Int) {
        let ms = Int64(Date().addingTimeInterval(TimeInterval(hours * 3600)).timeIntervalSince1970 * 1000)
        pausedUntilMs = ms
    }

    mutating func pauseUntilTomorrowMorning() {
        let cal = Calendar.current
        let tomorrow = cal.date(byAdding: .day, value: 1, to: .now) ?? Date().addingTimeInterval(12 * 3600)
        let morning = cal.date(bySettingHour: 8, minute: 0, second: 0, of: tomorrow) ?? tomorrow
        pausedUntilMs = Int64(morning.timeIntervalSince1970 * 1000)
    }

    mutating func unpause() {
        pausedUntilMs = nil
    }

    /// Server-facing JSON matching `push::DevicePushPrefs` (omits client-only Focus fields
    /// except reflecting `focusPauseAll` into `pausedUntilMs` and `focusDisableLiveActivities`
    /// into `liveActivityMode`).
    func toServerJSON() -> String {
        struct ServerPayload: Encodable {
            var pausedUntilMs: Int64?
            var approvals: DeviceAlertMode
            var questions: DeviceAlertMode
            var secrets: DeviceAlertMode
            var planReady: DeviceAlertMode
            var failures: DeviceAlertMode
            var completions: DeviceAlertMode
            var minCompletionSecs: UInt32
            var pullRequests: DeviceAlertMode
            var liveActivityMode: LiveActivityMode
            var liveActivityPrivacy: LiveActivityPrivacy
            var liveActivityLingerSecs: UInt32
            var mutedThreads: [String]
            var mutedProjects: [String]
        }
        let paused: Int64? = if focusPauseAll == true {
            Int64(Date().addingTimeInterval(24 * 3600).timeIntervalSince1970 * 1000)
        } else {
            pausedUntilMs
        }
        let payload = ServerPayload(
            pausedUntilMs: paused,
            approvals: approvals,
            questions: questions,
            secrets: secrets,
            planReady: planReady,
            failures: failures,
            completions: completions,
            minCompletionSecs: minCompletionSecs,
            pullRequests: pullRequests,
            liveActivityMode: effectiveLiveActivityMode,
            liveActivityPrivacy: liveActivityPrivacy,
            liveActivityLingerSecs: liveActivityLingerSecs,
            mutedThreads: mutedThreads,
            mutedProjects: mutedProjects
        )
        guard let data = try? JSONEncoder().encode(payload), let text = String(data: data, encoding: .utf8) else {
            return "{}"
        }
        return text
    }

    private static var file: URL? { AppGroup.container?.appendingPathComponent("notification-prefs.json") }

    static func load() -> DeviceNotificationPrefs {
        guard let file, let data = try? Data(contentsOf: file),
              let prefs = try? JSONDecoder().decode(DeviceNotificationPrefs.self, from: data) else {
            return .default
        }
        return prefs
    }

    func save() {
        guard let file = Self.file, let data = try? JSONEncoder().encode(self) else { return }
        try? data.write(to: file, options: .atomic)
    }

    /// Notification posted inside the app when preferences change (triggers server sync).
    static let didChangeNotification = Notification.Name("DomovoiNotificationPrefsDidChange")
}

/// Threads explicitly pinned to dedicated single-thread Live Activities (max 2).
enum PinnedThreadsStore {
    static let maxPinned = 2
    private static var file: URL? { AppGroup.container?.appendingPathComponent("pinned-threads.json") }

    static func load() -> [String] {
        guard let file, let data = try? Data(contentsOf: file),
              let ids = try? JSONDecoder().decode([String].self, from: data) else {
            return []
        }
        return ids
    }

    static func save(_ ids: [String]) {
        guard let file, let data = try? JSONEncoder().encode(Array(ids.prefix(maxPinned))) else { return }
        try? data.write(to: file, options: .atomic)
    }

    static func isPinned(_ threadId: String) -> Bool {
        load().contains(threadId)
    }

    @discardableResult
    static func toggle(_ threadId: String) -> Bool {
        var ids = load()
        if let idx = ids.firstIndex(of: threadId) {
            ids.remove(at: idx)
            save(ids)
            return false
        }
        ids.insert(threadId, at: 0)
        if ids.count > maxPinned { ids = Array(ids.prefix(maxPinned)) }
        save(ids)
        return true
    }

    static func remove(_ threadId: String) {
        var ids = load()
        if let idx = ids.firstIndex(of: threadId) {
            ids.remove(at: idx)
            save(ids)
        }
    }
}
