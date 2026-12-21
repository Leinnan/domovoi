import Foundation
#if canImport(ActivityKit)
import ActivityKit
#endif

/// What the iPhone app and its extensions (widgets, Live Activities, the
/// share sheet) share: the Live Activity's shape, and files in the App Group.
enum AppGroup {
    static let id = "group.com.crayen.domovoi"

    static var container: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: id)
    }
}

#if canImport(ActivityKit)
/// A thread's turn on the Lock Screen and in the Dynamic Island.
struct AgentActivityAttributes: ActivityAttributes {
    /// Keys match the server's `liveactivity` pushes (`push::activity_payload`).
    /// All but the first three are optional: an older server sends only those.
    struct ContentState: Codable, Hashable {
        /// `working` | `approval` | `completed` | `failed` | `interrupted` | `idle`
        var status: String
        /// What an approval or a question asks, or how the turn ended.
        var detail: String
        /// When the turn started (Unix ms).
        var startedAtMs: Double
        /// When it ended (Unix ms), once it has.
        var endedAtMs: Double?
        /// While waiting on the user: `approval` (answerable here), `question`
        /// (here when it offers a few answers, else in the app), or `app`
        /// (set on the phone: this one is answered in the app).
        var request: String?
        /// The request waited on, which an answer given here names.
        var requestId: String?
        /// A question with a few answers to pick one from: its id, what each
        /// button says, and the value it answers with.
        var questionId: String?
        var options: [String]?
        var optionValues: [String]?
        /// The latest step: `command` | `file_change` | `search` | `tool` | `subagent`.
        var actionKind: String?
        /// What it works on: the command, the file, the tool and its target.
        var action: String?
        var tasksDone: Int?
        var tasksTotal: Int?
        /// The task under way.
        var taskCurrent: String?
        /// The start of the turn's answer, once it finished.
        var summary: String?
        /// Why it failed.
        var error: String?
        /// Mutable thread title override (so renames update live).
        var title: String?
        /// Approval/request kind chip: `command` | `file` | `tool` | `secret` | `question`.
        var approvalKind: String?
        /// Total tool/command/file/search steps executed in this run.
        var stepCount: Int?
        /// Distinct files touched by edits in this run.
        var filesChanged: Int?
        /// Active subagents / swarm workers in this run.
        var activeSubagents: Int?
        /// True when a finished turn left an actionable proposed plan.
        var planReady: Bool?
        /// Provider rate-limit reset time (Unix ms), when paused on a usage limit.
        var limitResetAtMs: Double?
        /// Confirmed feedback shown after an inline intent button finishes.
        var actionFeedback: String?

        var startedAt: Date { Date(timeIntervalSince1970: startedAtMs / 1000) }
        var endedAt: Date? { endedAtMs.map { Date(timeIntervalSince1970: $0 / 1000) } }
        var limitResetAt: Date? {
            guard let ms = limitResetAtMs else { return nil }
            let date = Date(timeIntervalSince1970: ms / 1000)
            return date > .now ? date : nil
        }
        var isLive: Bool { status == "working" || status == "approval" }
        var isQuestion: Bool { status == "approval" && request == "question" }
        var isSecret: Bool { status == "approval" && request == "secret" }
        /// The approval can be answered with Allow and Decline.
        var canAnswerHere: Bool { status == "approval" && (request == nil || request == "approval") }
        /// A question's answers, when it can be answered here by picking one.
        var offeredAnswers: [(label: String, value: String)] {
            guard isQuestion, requestId != nil, questionId != nil, let options, let optionValues,
                  options.count == optionValues.count, (2...3).contains(options.count) else { return [] }
            return Array(zip(options, optionValues)).map { (label: $0.0, value: $0.1) }
        }
        /// Tasks as a fraction, when the turn keeps a to-do list.
        var taskFraction: Double? {
            guard let done = tasksDone, let total = tasksTotal, total > 0 else { return nil }
            return min(1, Double(done) / Double(total))
        }

        /// The state the app starts an activity with (the server's pushes fill in the rest).
        static func starting(status: String, question: Bool, startedAtMs: Double) -> ContentState {
            ContentState(
                status: status,
                detail: status == "approval" ? (question ? "Needs your answer" : "Needs your approval") : "",
                startedAtMs: startedAtMs,
                request: status == "approval" ? (question ? "question" : "approval") : nil
            )
        }
    }

    var threadId: String
    var title: String
    var project: String
    /// The server's own id, so a tap opens the thread on the right server.
    var serverId: String?
    /// The model's short name ("Opus 4.7"), when known.
    var model: String?
    /// The thread's branch, when it has one.
    var branch: String?
}
#endif

/// The threads the widgets show, written by the app as its list changes.
struct WidgetSnapshot: Codable {
    struct Thread: Codable, Hashable {
        var id: String
        var title: String
        var project: String
        /// `working` | `approval` | `completed` | `failed` | `idle` ...
        var status: String
        var unread: Bool
    }

    /// A project the share sheet can send a draft to.
    struct Project: Codable, Hashable {
        var id: String
        var title: String
    }

    var server: String
    var threads: [Thread]
    var savedAt: Date
    /// Missing in snapshots written before projects were kept.
    var projects: [Project]?
    /// The server's own id, for deep links (missing in older snapshots).
    var serverId: String?

    private static var file: URL? { AppGroup.container?.appendingPathComponent("widget-snapshot.json") }

    static func load() -> WidgetSnapshot? {
        guard let file, let data = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode(WidgetSnapshot.self, from: data)
    }

    func save() {
        guard let file = Self.file, let data = try? JSONEncoder().encode(self) else { return }
        try? data.write(to: file, options: .atomic)
    }
}

/// Text and images shared to Domovoi from another app, waiting for the app to
/// turn them into a new thread's draft.
struct SharedDraft: Codable {
    var text: String
    /// Image files beside the draft, in its folder.
    var images: [String]
    var createdAt: Date
    /// The project picked in the share sheet (none: the app's selected one).
    var projectId: String?

    private static var inbox: URL? { AppGroup.container?.appendingPathComponent("inbox", isDirectory: true) }

    /// Saves a draft with its images (ready to upload; the extension names
    /// their kind: `jpg`, `png` or `gif`).
    static func save(text: String, images: [(data: Data, fileExtension: String)], projectId: String? = nil) throws {
        guard let inbox else { throw CocoaError(.fileNoSuchFile) }
        let folder = inbox.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var names: [String] = []
        for (i, image) in images.enumerated() {
            let name = "image-\(i + 1).\(image.fileExtension)"
            try image.data.write(to: folder.appendingPathComponent(name))
            names.append(name)
        }
        let draft = SharedDraft(text: text, images: names, createdAt: .now, projectId: projectId)
        try JSONEncoder().encode(draft).write(to: folder.appendingPathComponent("draft.json"))
    }

    /// The oldest waiting draft with its images' data, removed from the inbox.
    static func take() -> (text: String, images: [(name: String, data: Data)], projectId: String?)? {
        guard let inbox,
              let folders = try? FileManager.default.contentsOfDirectory(at: inbox, includingPropertiesForKeys: [.creationDateKey]) else { return nil }
        let sorted = folders.sorted { a, b in
            let da = (try? a.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast
            let db = (try? b.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast
            return da < db
        }
        for folder in sorted {
            defer { try? FileManager.default.removeItem(at: folder) }
            guard let data = try? Data(contentsOf: folder.appendingPathComponent("draft.json")),
                  let draft = try? JSONDecoder().decode(SharedDraft.self, from: data) else { continue }
            let images = draft.images.compactMap { name in (try? Data(contentsOf: folder.appendingPathComponent(name))).map { (name, $0) } }
            return (draft.text, images, draft.projectId)
        }
        return nil
    }
}
