import Foundation
#if canImport(ActivityKit)
import ActivityKit

/// Unified "Mission Control" Live Activity representing all active and waiting
/// agents on a server in a single calm Dynamic Island / Lock Screen card.
/// Keys match `apps/server/src/push.rs` (`fleet_state`).
struct FleetActivityAttributes: ActivityAttributes {
    struct FocusThread: Codable, Hashable, Sendable {
        var threadId: String
        var serverId: String?
        var title: String
        var project: String
        /// `approval | working | plan_ready | failed | completed | interrupted`
        var status: String
        /// Multi-line clipped approval/question/secret prompt or outcome.
        var detail: String
        /// `approval | question | secret | app`
        var request: String?
        var requestId: String?
        /// `command | file | tool | secret | question`
        var approvalKind: String?
        var questionId: String?
        var options: [String]?
        var optionValues: [String]?
        var actionKind: String?
        var action: String?
        var tasksDone: Int?
        var tasksTotal: Int?
        var startedAtMs: Double
        /// Confirmed feedback after an inline action ("Allowed ✓", "Declined", etc.).
        var actionFeedback: String?

        var startedAt: Date { Date(timeIntervalSince1970: startedAtMs / 1000) }
        var isQuestion: Bool { status == "approval" && request == "question" }
        var isSecret: Bool { status == "approval" && request == "secret" }
        var isPlanReady: Bool { status == "plan_ready" }
        var canAnswerHere: Bool {
            status == "approval" && (request == nil || request == "approval")
        }
        var offeredAnswers: [(label: String, value: String)] {
            guard isQuestion, requestId != nil, questionId != nil,
                  let options, let optionValues,
                  options.count == optionValues.count,
                  (2...3).contains(options.count) else { return [] }
            return Array(zip(options, optionValues)).map { (label: $0.0, value: $0.1) }
        }
        var taskFraction: Double? {
            guard let done = tasksDone, let total = tasksTotal, total > 0 else { return nil }
            return min(1, Double(done) / Double(total))
        }
    }

    struct CompactThread: Codable, Hashable, Sendable {
        var threadId: String
        var title: String
        var status: String
        var shortDetail: String?
    }

    struct ContentState: Codable, Hashable, Sendable {
        var workingCount: Int
        var waitingCount: Int
        var planReadyCount: Int
        var failedCount: Int
        var activeSubagents: Int
        var focus: FocusThread?
        var secondary: [CompactThread]
        var totalTasksDone: Int?
        var totalTasksTotal: Int?
        var earliestStartedAtMs: Double?
        var limitResetAtMs: Double?
        var allDoneAtMs: Double?

        var isLive: Bool { workingCount > 0 || waitingCount > 0 }
        var hasAttention: Bool { waitingCount > 0 }
        var earliestStartedAt: Date? {
            earliestStartedAtMs.map { Date(timeIntervalSince1970: $0 / 1000) }
        }
        var limitResetAt: Date? {
            guard let ms = limitResetAtMs else { return nil }
            let date = Date(timeIntervalSince1970: ms / 1000)
            return date > .now ? date : nil
        }
        var allDoneAt: Date? {
            allDoneAtMs.map { Date(timeIntervalSince1970: $0 / 1000) }
        }
        var totalTaskFraction: Double? {
            guard let done = totalTasksDone, let total = totalTasksTotal, total > 0 else { return nil }
            return min(1, Double(done) / Double(total))
        }

        func topAttentionURL(fallbackServerId: String?) -> URL? {
            let tid = focus?.threadId
            let sid = focus?.serverId ?? fallbackServerId
            guard let tid, !tid.isEmpty else { return URL(string: "domovoi://") }
            var c = URLComponents()
            c.scheme = "domovoi"
            c.host = "thread"
            c.queryItems = [URLQueryItem(name: "id", value: tid)]
                + (sid.flatMap { $0.isEmpty ? nil : [URLQueryItem(name: "server", value: $0)] } ?? [])
            return c.url
        }
    }

    var serverId: String?
    var serverLabel: String
    var companion: WidgetCompanionLook?
}
#endif
