import AppIntents
import Foundation

// A Live Activity's buttons. Each is a `LiveActivityIntent`: it runs in the
// app's process, where the core answers; the widget, which this file is
// compiled into too, only shows the buttons. An answer names the request it
// was shown for, so a late tap never answers a newer one.

/// Allow on an approval. The device must be unlocked first, as for the
/// notification's Allow: a locked phone lets nobody approve a command.
struct AllowApprovalIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Allow an Approval"
    static let isDiscoverable = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "Thread") var threadId: String
    @Parameter(title: "Server") var serverId: String
    @Parameter(title: "Request") var requestId: String
    /// Allow this kind of request for the rest of the session.
    @Parameter(title: "For the Session") var forSession: Bool

    init() {}

    init(threadId: String, serverId: String?, requestId: String?, forSession: Bool = false) {
        self.threadId = threadId
        self.serverId = serverId ?? ""
        self.requestId = requestId ?? ""
        self.forSession = forSession
    }

    func perform() async throws -> some IntentResult {
        await ActivityAnswers.send(ActivityAnswer(thread: threadId, server: serverId, request: requestId, kind: .decision(forSession ? "acceptForSession" : "accept")))
        return .result()
    }
}

/// Decline on an approval: allowed on a locked phone (it permits nothing).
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
        await ActivityAnswers.send(ActivityAnswer(thread: threadId, server: serverId, request: requestId, kind: .decision("decline")))
        return .result()
    }
}

/// One of the answers a question offers.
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
        await ActivityAnswers.send(ActivityAnswer(thread: threadId, server: serverId, request: requestId, kind: .answer(question: questionId, text: answer)))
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
        await ActivityAnswers.send(ActivityAnswer(thread: threadId, server: serverId, request: "", kind: .stop))
        return .result()
    }
}

/// What a Live Activity's button said.
struct ActivityAnswer: Sendable {
    enum Kind: Sendable {
        /// `accept`, `acceptForSession` or `decline`.
        case decision(String)
        case answer(question: String, text: String)
        case stop
    }

    var thread: String
    /// The server's own id (empty: not known).
    var server: String
    /// The request answered (empty: whichever the thread waits on).
    var request: String
    var kind: Kind
    var at = Date()
}

/// Where a button's answer goes: the app sets `deliver` once its core is
/// there (the system may start the app for an answer); until then answers
/// wait, but not for long.
@MainActor
enum ActivityAnswers {
    static var deliver: ((ActivityAnswer) -> Void)? {
        didSet {
            guard let deliver else { return }
            // One that waited longer may no longer answer what is asked.
            for answer in waiting where Date().timeIntervalSince(answer.at) < patience { deliver(answer) }
            waiting.removeAll()
        }
    }
    private static var waiting: [ActivityAnswer] = []
    private static let patience: TimeInterval = 60

    static func send(_ answer: ActivityAnswer) {
        if let deliver { deliver(answer) } else { waiting.append(answer) }
    }
}
