import App
import SwiftUI

/// What a row's view needs from the list that shows it.
struct TranscriptRowContext {
    let core: Core
    let sideChat: Bool
    let retryBlocked: Bool
    let working: Bool
    /// The item the find bar or a link is on: the group holding it opens.
    let revealing: String?
    /// Set on the row the working line jumped to.
    let activityJump: UUID?
    let toggleFold: @MainActor (String) -> Void
    let jumpToActivity: @MainActor (String) -> Void
    /// The row changed its own size (a disclosure).
    let layoutChanged: @MainActor () -> Void
}

extension TranscriptRow {
    /// The row as SwiftUI draws it (the Mac draws plain text rows itself).
    @MainActor func content(_ context: TranscriptRowContext) -> AnyView {
        let context = context
        let actions = TranscriptActions(send: { [weak core = context.core] in core?.update($0) })
        switch self {
        case .parent(let parent, let canMergeBack):
            return AnyView(ParentBanner(parent: parent, canMergeBack: canMergeBack, actions: actions))
        case .loadingEarlier(let loading):
            return AnyView(
                HStack(spacing: Space.s) {
                    if loading {
                        ProgressView().controlSize(.small)
                        Text("Loading earlier messages…").font(TypeRole.meta).foregroundStyle(.secondary)
                    } else {
                        Button("Load Earlier Messages") {
                            context.core.update(context.sideChat ? .loadEarlierSideChat : .loadEarlier)
                        }
                            .buttonStyle(.borderless)
                            .font(TypeRole.meta)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, Space.xs)
            )
        case .emptyHint(let chrome):
            return AnyView(EmptyThreadHint(thread: chrome))
        case .sideChatEmpty:
            return AnyView(SideChatEmptyHint())
        case .line(.item(let prepared)):
            return AnyView(ItemRow(prepared: prepared, retryBlocked: context.retryBlocked, actions: actions, onLayoutChange: context.layoutChanged).equatable())
        case .part(let part):
            return AnyView(ItemRow(prepared: part.prepared, retryBlocked: context.retryBlocked, actions: actions, part: part, onLayoutChange: context.layoutChanged).equatable())
        case .line(.group(let group)):
            return AnyView(
                StepGroup(
                    group: group,
                    revealing: context.revealing,
                    activityJump: context.activityJump,
                    actions: actions,
                    onLayoutChange: context.layoutChanged
                ).equatable()
            )
        case .line(.fold(let fold)):
            return AnyView(WorkFoldRow(fold: fold) { id in context.toggleFold(id) }.equatable())
        case .line(.mark(let mark)):
            return AnyView(ConversationMarkRow(mark: mark).equatable())
        case .line(.asked(let asked)):
            return AnyView(AskedRow(asked: asked) { id in context.toggleFold(id) }.equatable())
        case .line(.turnEnd(let turn)):
            return AnyView(TurnEndRow(turn: turn, actions: actions, onLayoutChange: context.layoutChanged).equatable())
        case .pendingSend(let pending):
            return AnyView(PendingSendRow(core: context.core, pending: pending))
        case .queued(let queued, let held):
            return AnyView(QueuedSection(queued: queued, held: held, actions: actions))
        case .working(let status, let since, let activity, let tasks, let threadId):
            let hasRunning = tasks.contains(where: \.running)
            return AnyView(
                VStack(alignment: .leading, spacing: Space.s) {
                    if context.working {
                        WorkingRow(status: status, since: since, hasBackgroundWork: hasRunning, activity: activity) { stepId in
                            context.jumpToActivity(stepId)
                        }
                    }
                    if hasRunning {
                        BackgroundActivity(tasks: tasks, actions: actions).id(threadId)
                    }
                }
            )
        case .stopped(let blocked):
            return AnyView(StoppedRow(retryBlocked: blocked, actions: actions))
        case .limitBanner(let resets, let plan):
            return AnyView(UsageLimitBanner(resets: resets, plan: plan, actions: actions))
        case .subscriptionChoice(let choice):
            return AnyView(SubscriptionChoiceCard(choice: choice) { actions.send($0) }.padding(Space.m).cardSurface())
        case .untrustedFolder(let folder):
            return AnyView(UntrustedFolderCard(folder: folder) { actions.send($0) }.padding(Space.m).cardSurface())
        }
    }
}
