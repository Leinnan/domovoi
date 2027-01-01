@preconcurrency import App
import Foundation

/// What a transcript needs besides its lines, from a thread or a side chat.
struct TranscriptChrome: Equatable {
    let id: String
    let status: String
    let working: Bool
    let loading: Bool
    let hasEarlier: Bool
    let loadingEarlier: Bool
    let itemsEmpty: Bool
    let pendingSends: [PendingSendView]
    let workingSinceMs: Int64
    let workingActivity: WorkingActivityView?
    let queued: [QueuedMessageView]
    let queueHeld: Bool
    let backgroundTasks: [BackgroundTaskView]
    let findActiveItemId: String?
    let findQuery: String
    let parent: ThreadLinkView?
    let canMergeBack: Bool
    let canAskSideChat: Bool
    let limitResets: String
    let limitPlan: String
    let subscriptionChoice: SubscriptionChoiceView?
    let untrustedFolder: UntrustedFolderView?
    let emptyHint: ThreadChrome?
    let showsHint: Bool
    let isSideChatEmpty: Bool

    init(_ thread: ThreadChrome) {
        id = thread.id
        status = thread.status
        working = thread.working
        loading = thread.loading
        hasEarlier = thread.hasEarlier
        loadingEarlier = thread.loadingEarlier
        itemsEmpty = thread.itemsEmpty
        pendingSends = thread.pendingSends
        workingSinceMs = thread.workingSinceMs
        workingActivity = thread.workingActivity
        queued = thread.queued
        queueHeld = thread.queueHeld
        backgroundTasks = thread.backgroundTasks
        findActiveItemId = thread.find?.activeItemId
        findQuery = thread.find?.query ?? ""
        parent = thread.parent
        canMergeBack = thread.canMergeBack
        canAskSideChat = thread.canAskSideChat
        limitResets = thread.limitResets
        limitPlan = thread.limitPlan
        subscriptionChoice = thread.subscriptionChoice
        untrustedFolder = thread.untrustedFolder
        emptyHint = thread
        showsHint = thread.showsHint
        isSideChatEmpty = false
    }

    init(sideChat chat: SideChatChrome) {
        id = chat.key
        status = chat.status
        working = chat.working
        loading = chat.loading
        hasEarlier = chat.hasEarlier
        loadingEarlier = chat.loadingEarlier
        itemsEmpty = chat.itemsEmpty
        pendingSends = chat.pendingSends
        workingSinceMs = chat.workingSinceMs
        workingActivity = chat.workingActivity
        queued = []
        queueHeld = false
        backgroundTasks = []
        findActiveItemId = nil
        findQuery = ""
        parent = nil
        canMergeBack = false
        canAskSideChat = false
        limitResets = ""
        limitPlan = ""
        subscriptionChoice = nil
        untrustedFolder = nil
        emptyHint = nil
        showsHint = false
        isSideChatEmpty = chat.itemsEmpty && chat.pendingSends.isEmpty && !chat.working && !chat.loading
    }
}

/// One row of a transcript as a list draws it: a line of the thread, a piece of
/// a reply, or what stands around the thread (what is being sent, the working
/// line, the banners).
enum TranscriptRow: Identifiable {
    case parent(ThreadLinkView, canMergeBack: Bool)
    case loadingEarlier(loading: Bool)
    case emptyHint(ThreadChrome)
    case sideChatEmpty
    case line(PreparedTranscriptLine)
    case part(ReplyPart)
    case pendingSend(PendingSendView)
    case queued([QueuedMessageView], held: Bool)
    case working(status: String, since: Int64, activity: WorkingActivityView?, backgroundTasks: [BackgroundTaskView], threadId: String)
    case stopped(retryBlocked: Bool)
    case limitBanner(resets: String, plan: String)
    case subscriptionChoice(SubscriptionChoiceView)
    case untrustedFolder(UntrustedFolderView)

    var id: String {
        switch self {
        case .parent: return "parent"
        case .loadingEarlier: return "earlier"
        case .emptyHint: return "empty"
        case .sideChatEmpty: return "side-chat-empty"
        case .line(let line): return line.id
        case .part(let part): return part.id
        case .pendingSend(let pending): return "pending-\(pending.id)"
        case .queued: return "queued"
        case .working: return "working"
        case .stopped: return "stopped"
        case .limitBanner: return "limit"
        case .subscriptionChoice: return "subscription"
        case .untrustedFolder: return "untrusted-folder"
        }
    }

    /// Version token used to invalidate cached heights and determine whether a visible cell needs reconfiguration.
    var cacheToken: UInt64 {
        switch self {
        case .line(let line): return line.renderVersion
        case .part(let part): return part.token
        case .parent(let link, let canMerge):
            var h = Hasher()
            h.combine(link.threadId); h.combine(link.title); h.combine(link.relation); h.combine(canMerge)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .loadingEarlier(let loading): return loading ? 1 : 0
        case .emptyHint(let chrome):
            var h = Hasher()
            h.combine(chrome.id); h.combine(chrome.projectTitle); h.combine(chrome.branch); h.combine(chrome.modelLabel); h.combine(chrome.interactionMode)
            h.combine(chrome.bot)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .sideChatEmpty: return 0
        case .pendingSend(let p):
            var h = Hasher()
            h.combine(p.id); h.combine(p.text); h.combine(p.state)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .queued(let items, let held):
            var h = Hasher()
            h.combine(held); h.combine(items.count)
            for item in items { h.combine(item.runId); h.combine(item.text); h.combine(item.canSteer) }
            return UInt64(bitPattern: Int64(h.finalize()))
        case .working(let status, let since, let activity, let tasks, let threadId):
            var h = Hasher()
            h.combine(status); h.combine(since); h.combine(activity?.kind); h.combine(activity?.stepItemId); h.combine(tasks.count); h.combine(threadId)
            for t in tasks { h.combine(t.id); h.combine(t.status); h.combine(t.progress); h.combine(t.label) }
            return UInt64(bitPattern: Int64(h.finalize()))
        case .stopped(let blocked): return blocked ? 1 : 0
        case .limitBanner(let resets, let plan):
            var h = Hasher()
            h.combine(resets); h.combine(plan)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .subscriptionChoice(let choice):
            var h = Hasher()
            h.combine(choice.title); h.combine(choice.detail); h.combine(choice.choices.count)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .untrustedFolder(let folder):
            var h = Hasher()
            h.combine(folder.folderPath); h.combine(folder.title)
            return UInt64(bitPattern: Int64(h.finalize()))
        }
    }

    func containsItem(_ itemId: String) -> Bool {
        if id == itemId { return true }
        switch self {
        case .line(let line): return line.contains(itemId)
        case .part(let part): return part.prepared.id == itemId
        default: return false
        }
    }

    /// A run of a reply's text, drawn by the platform's text view.
    var textPart: ReplyPart? {
        guard case .part(let part) = self, part.isText else { return nil }
        return part
    }

    /// A message of the person's that is text alone.
    var plainMessage: PreparedItem? {
        guard case .line(.item(let prepared)) = self else { return nil }
        let item = prepared.item
        let plain = item.kind == "user"
            && item.findMatches == 0
            && item.images.isEmpty
            && item.attachments.isEmpty
            && item.issueCard == nil
            && !item.text.isEmpty
        return plain ? prepared : nil
    }

    /// The rows of a thread, in order. `retryBlocked` is for the stopped line.
    static func rows(_ thread: TranscriptChrome, lines: [PreparedTranscriptLine], retryBlocked: Bool) -> [TranscriptRow] {
        var out: [TranscriptRow] = []
        out.reserveCapacity(lines.count + 8)
        if let parent = thread.parent {
            out.append(.parent(parent, canMergeBack: thread.canMergeBack))
        }
        if thread.hasEarlier || thread.loadingEarlier {
            out.append(.loadingEarlier(loading: thread.loadingEarlier))
        }
        if thread.showsHint && !thread.loading, let emptyHint = thread.emptyHint {
            out.append(.emptyHint(emptyHint))
        } else if thread.isSideChatEmpty {
            out.append(.sideChatEmpty)
        }
        for line in lines {
            if case .item(let prepared) = line, let parts = ReplyPart.split(prepared) {
                for part in parts { out.append(.part(part)) }
            } else {
                out.append(.line(line))
            }
        }
        for pending in thread.pendingSends {
            out.append(.pendingSend(pending))
        }
        if !thread.queued.isEmpty {
            out.append(.queued(thread.queued, held: thread.queueHeld))
        }
        if thread.working || !thread.backgroundTasks.isEmpty {
            out.append(.working(
                status: thread.status,
                since: thread.workingSinceMs,
                activity: thread.workingActivity,
                backgroundTasks: thread.backgroundTasks,
                threadId: thread.id
            ))
        }
        if !thread.working, thread.status == "interrupted", thread.pendingSends.isEmpty, !thread.itemsEmpty {
            out.append(.stopped(retryBlocked: retryBlocked))
        }
        if !thread.limitResets.isEmpty {
            out.append(.limitBanner(resets: thread.limitResets, plan: thread.limitPlan))
        }
        if let choice = thread.subscriptionChoice {
            out.append(.subscriptionChoice(choice))
        }
        if let folder = thread.untrustedFolder {
            out.append(.untrustedFolder(folder))
        }
        return out
    }
}
