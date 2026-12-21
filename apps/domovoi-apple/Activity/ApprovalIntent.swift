import AppIntents
import Foundation

// Live Activity & widget interactive buttons. Each conforms to `LiveActivityIntent`
// (also an `AppIntent`) and truly awaits server confirmation before returning
// `.result()`, preventing iOS from suspending the process mid-request.

/// Confirmed outcome of a Live Activity, notification, or widget action.
enum ActivityActionOutcome: Sendable, Equatable {
    case succeeded(String)
    case alreadyResolved
    case needsApp(String)
    case failed(String)
}

/// Allow on an approval. Requires device unlock first.
struct AllowApprovalIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Allow an Approval"
    static let isDiscoverable = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "Thread") var threadId: String
    @Parameter(title: "Server") var serverId: String
    @Parameter(title: "Request") var requestId: String
    @Parameter(title: "For the Session") var forSession: Bool

    init() {}

    init(threadId: String, serverId: String?, requestId: String?, forSession: Bool = false) {
        self.threadId = threadId
        self.serverId = serverId ?? ""
        self.requestId = requestId ?? ""
        self.forSession = forSession
    }

    func perform() async throws -> some IntentResult {
        _ = await ActivityAnswers.performAndAwait(
            ActivityAnswer(
                thread: threadId,
                server: serverId,
                request: requestId,
                kind: .decision(forSession ? "acceptForSession" : "accept")
            )
        )
        return .result()
    }
}

/// Decline on an approval: allowed on a locked phone (permits nothing).
struct DeclineApprovalIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Decline an Approval"
    static let isDiscoverable = false

    @Parameter(title: "Thread") var threadId: String
    @Parameter(title: "Server") var serverId: String
    @Parameter(title: "Request") var requestId: String

    init() {}

    init(threadId: String, serverId: String?, requestId: String?) {
        self.threadId = threadId
        self.serverId = serverId ?? ""
        self.requestId = requestId ?? ""
    }

    func perform() async throws -> some IntentResult {
        _ = await ActivityAnswers.performAndAwait(
            ActivityAnswer(thread: threadId, server: serverId, request: requestId, kind: .decision("decline"))
        )
        return .result()
    }
}

/// One of the short answers a question offers.
struct AnswerQuestionIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Answer a Question"
    static let isDiscoverable = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "Thread") var threadId: String
    @Parameter(title: "Server") var serverId: String
    @Parameter(title: "Request") var requestId: String
    @Parameter(title: "Question") var questionId: String
    @Parameter(title: "Answer") var answer: String

    init() {}

    init(threadId: String, serverId: String?, requestId: String, questionId: String, answer: String) {
        self.threadId = threadId
        self.serverId = serverId ?? ""
        self.requestId = requestId
        self.questionId = questionId
        self.answer = answer
    }

    func perform() async throws -> some IntentResult {
        _ = await ActivityAnswers.performAndAwait(
            ActivityAnswer(
                thread: threadId,
                server: serverId,
                request: requestId,
                kind: .answer(question: questionId, text: answer)
            )
        )
        return .result()
    }
}

/// Stop: ends the turn under way.
struct StopTurnIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop a Turn"
    static let isDiscoverable = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "Thread") var threadId: String
    @Parameter(title: "Server") var serverId: String

    init() {}

    init(threadId: String, serverId: String?) {
        self.threadId = threadId
        self.serverId = serverId ?? ""
    }

    func perform() async throws -> some IntentResult {
        _ = await ActivityAnswers.performAndAwait(
            ActivityAnswer(thread: threadId, server: serverId, request: "", kind: .stop)
        )
        return .result()
    }
}

/// iOS Focus Filter: lets users tie Domovoi alerts & Live Activities to Focus Modes.
struct DomovoiFocusFilter: SetFocusFilterIntent {
    static let title: LocalizedStringResource = "Set Domovoi Focus"
    static let description: IntentDescription? = IntentDescription("Silence alerts or hide Live Activities while this Focus is active.")

    @Parameter(title: "Pause All Alerts", default: false)
    var pauseAll: Bool

    @Parameter(title: "Hide Live Activities", default: false)
    var disableLiveActivities: Bool

    @Parameter(title: "Only Server ID (optional)")
    var onlyServerId: String?

    var displayRepresentation: DisplayRepresentation {
        let subtitle: String
        if pauseAll && disableLiveActivities {
            subtitle = "Alerts paused, Live Activities hidden"
        } else if pauseAll {
            subtitle = "Alerts paused"
        } else if disableLiveActivities {
            subtitle = "Live Activities hidden"
        } else {
            subtitle = "Normal notifications"
        }
        return DisplayRepresentation(title: "Domovoi", subtitle: "\(subtitle)")
    }

    func perform() async throws -> some IntentResult {
        var prefs = DeviceNotificationPrefs.load()
        prefs.focusPauseAll = pauseAll ? true : nil
        prefs.focusDisableLiveActivities = disableLiveActivities ? true : nil
        prefs.focusServerId = onlyServerId?.isEmpty == false ? onlyServerId : nil
        prefs.save()
        NotificationCenter.default.post(name: DeviceNotificationPrefs.didChangeNotification, object: nil)
        return .result()
    }
}

/// What a Live Activity or widget button asked for.
struct ActivityAnswer: Sendable {
    enum Kind: Sendable {
        /// `accept`, `acceptForSession` or `decline`.
        case decision(String)
        case answer(question: String, text: String)
        case stop
    }

    var id: String = UUID().uuidString
    var thread: String
    /// The server's own id (empty: active server).
    var server: String
    /// The request answered (empty: whichever the thread waits on).
    var request: String
    var kind: Kind
    var at = Date()
}

/// Coordinates awaited intent execution with the app's Core runtime.
@MainActor
enum ActivityAnswers {
    /// Set by `AppDelegate` so a cold-launched intent boots the Core immediately.
    static var bootstrapBackgroundCore: (() -> Void)?

    /// Installed by `AppDelegate.attach(_:)`: performs the action and returns
    /// confirmed status from `/api/domovoi/push/action` (or WS fallback).
    static var performHandler: ((ActivityAnswer) async -> ActivityActionOutcome)? {
        didSet {
            guard let performHandler else { return }
            let queued = waiting
            waiting.removeAll()
            for (answer, cont) in queued {
                if Date().timeIntervalSince(answer.at) >= patience {
                    cont.resume(returning: .failed("Timed out waiting for app"))
                } else {
                    Task { cont.resume(returning: await performHandler(answer)) }
                }
            }
        }
    }

    private static var waiting: [(ActivityAnswer, CheckedContinuation<ActivityActionOutcome, Never>)] = []
    private static let patience: TimeInterval = 15

    static func performAndAwait(_ answer: ActivityAnswer, timeout: Duration = .seconds(12)) async -> ActivityActionOutcome {
        if let performHandler {
            return await performHandler(answer)
        }
        bootstrapBackgroundCore?()
        return await withCheckedContinuation { cont in
            waiting.append((answer, cont))
            Task { @MainActor in
                try? await Task.sleep(for: timeout)
                if let idx = waiting.firstIndex(where: { $0.0.id == answer.id }) {
                    let (_, expired) = waiting.remove(at: idx)
                    expired.resume(returning: .failed("Timed out"))
                }
            }
        }
    }
}
