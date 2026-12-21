import App
import SwiftUI

/// Concurrent swimlane timeline, turn rollup stats, lineage family roster,
/// bulk stop, and read-only Antigravity child work. Shared by macOS and iOS.
struct AgentsRosterView: View {
    @ObservedObject var core: Core
    let thread: ThreadPageView
    let open: (String) -> Void
    @State private var showNativeWork = false

    private var agents: AgentsView? { thread.agents }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.m) {
                header
                if let agents {
                    rollupCard(agents)
                    ForEach(agents.rows, id: \.id) { row in
                        agentCard(row)
                    }
                } else {
                    Text("No subagents or delegated tasks on this thread yet.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, Space.s)
                }
                if thread.hasNativeChildWork || !thread.nativeChildWork.isEmpty {
                    NativeChildWorkSection(
                        items: thread.nativeChildWork,
                        loading: thread.nativeChildWorkLoading,
                        load: { core.update(.loadNativeChildWork) }
                    )
                }
            }
            .padding(Space.m)
        }
    }

    private var header: some View {
        HStack(spacing: Space.s) {
            Text("Agents & Swarm").font(TypeRole.cardTitle)
            Spacer()
            Button {
                core.update(.loadThreadFamily)
            } label: {
                Text(agents?.familyLoading == true ? "Loading…" : "Load family")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .disabled(agents?.familyLoading == true)

            if let agents, agents.activeCount > 0 || agents.waitingCount > 0 {
                Button(role: .destructive) {
                    core.update(.stopAllDelegates)
                } label: {
                    Text("Stop all")
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
    }

    private func rollupCard(_ agents: AgentsView) -> some View {
        let parts = [
            agents.activeCount > 0 ? "\(agents.activeCount) working" : "",
            agents.waitingCount > 0 ? "\(agents.waitingCount) waiting" : "",
            !agents.wallLabel.isEmpty ? "\(agents.wallLabel) wall" : "",
            (!agents.computeLabel.isEmpty && agents.computeLabel != agents.wallLabel) ? "\(agents.computeLabel) compute" : "",
            agents.costSummary,
        ].filter { !$0.isEmpty }
        return HStack {
            Text(parts.isEmpty ? "\(agents.rows.count) agents" : parts.joined(separator: " · "))
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
            Spacer()
            if agents.familyLoaded {
                Text("Family loaded").font(TypeRole.badge).foregroundStyle(.tertiary)
            }
        }
        .padding(Space.s)
        .cardSurface()
    }

    private func agentCard(_ row: AgentRowView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                Image(systemName: "person.2").font(IconRole.row).foregroundStyle(.secondary)
                Text(row.title).font(TypeRole.cardTitle).lineLimit(1)
                Text(originLabel(row.origin))
                    .font(TypeRole.badge)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(.quaternary, in: Capsule())
                Spacer()
                StatusDot(status: row.status)
            }
            // Concurrent mini-swimlane bar (0..=1000 per-mille)
            GeometryReader { geo in
                let total = max(1, geo.size.width)
                let start = CGFloat(row.laneStart) / 1000.0 * total
                let width = max(6, CGFloat(row.laneWidth) / 1000.0 * total)
                ZStack(alignment: .leading) {
                    Capsule().fill(.quaternary).frame(height: 6)
                    Capsule()
                        .fill(laneColor(row.status))
                        .frame(width: min(width, total - start), height: 6)
                        .offset(x: start)
                }
            }
            .frame(height: 6)
            let meta = [
                row.modelLabel,
                row.durationLabel,
                row.toolCalls == 1 ? "1 tool" : (row.toolCalls > 0 ? "\(row.toolCalls) tools" : ""),
                (row.statsLabel != row.modelLabel) ? row.statsLabel : "",
            ].filter { !$0.isEmpty }.joined(separator: " · ")
            if !meta.isEmpty {
                Text(meta).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
            }
            if !row.progress.isEmpty {
                Text(row.progress).font(TypeRole.meta).foregroundStyle(.tint).lineLimit(1)
            }
            if row.canStop || !row.childThreadId.isEmpty {
                HStack(spacing: Space.s) {
                    if row.canStop {
                        Button(role: .destructive) {
                            if row.origin == "delegated", !row.childThreadId.isEmpty {
                                core.update(.stopDelegate(threadId: row.childThreadId))
                            } else {
                                core.update(.stopSubagent(subagentId: row.id))
                            }
                        } label: {
                            Label("Stop", systemImage: "stop.circle")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                    if !row.childThreadId.isEmpty {
                        Button {
                            open(row.childThreadId)
                        } label: {
                            Label("Open", systemImage: "arrow.up.right.square")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                }
            }
        }
        .padding(Space.m)
        .cardSurface()
    }

    private func originLabel(_ origin: String) -> String {
        switch origin {
        case "native": "Native"
        case "remote": "Remote"
        default: "Delegated"
        }
    }

    private func laneColor(_ status: String) -> Color {
        switch status {
        case "waiting": Tint.caution
        case "running", "pending": .accentColor
        case "failed": Tint.danger
        case "cancelled", "interrupted": .secondary
        default: Tint.success
        }
    }
}

/// Read-only transcript for native Antigravity subagent child work.
struct NativeChildWorkSection: View {
    let items: [NativeChildWorkView]
    let loading: Bool
    let load: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack {
                Text("Native child work (read-only)").font(TypeRole.cardTitle)
                Spacer()
                Button(loading ? "Loading…" : (items.isEmpty ? "Load" : "Refresh")) { load() }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(loading)
            }
            ForEach(items, id: \.conversationId) { child in
                VStack(alignment: .leading, spacing: Space.xs) {
                    Text(child.role).font(.subheadline.weight(.semibold))
                    if !child.prompt.isEmpty {
                        Text(child.prompt).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(3)
                    }
                    ForEach(child.steps, id: \.index) { step in
                        VStack(alignment: .leading, spacing: 2) {
                            let head = ["#\(step.index)", step.kind, step.status, step.tools]
                                .filter { !$0.isEmpty }.joined(separator: " · ")
                            Text(head).font(TypeRole.badge).foregroundStyle(.secondary)
                            if !step.text.isEmpty {
                                Text(step.text).font(TypeRole.meta).lineLimit(6)
                            }
                        }
                    }
                    if child.truncated {
                        Text("Output truncated.").font(TypeRole.badge).foregroundStyle(.tertiary)
                    }
                }
                .padding(Space.m)
                .frame(maxWidth: .infinity, alignment: .leading)
                .cardSurface()
            }
        }
    }
}

/// Read-only bar shown in place of the composer inside a provider-native subagent thread.
struct ProviderSubagentBar: View {
    let thread: ThreadPageView
    let loadNativeWork: () -> Void
    let openParent: (String) -> Void
    @State private var showingWork = false

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: "person.2").foregroundStyle(.secondary)
            Text(thread.subagentMeta.isEmpty ? "Read-only subagent · Runs on its own" : "Read-only · \(thread.subagentMeta)")
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Spacer(minLength: Space.s)
            if thread.hasNativeChildWork {
                Button("Work") {
                    loadNativeWork()
                    showingWork = true
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .popover(isPresented: $showingWork) {
                    ScrollView {
                        NativeChildWorkSection(
                            items: thread.nativeChildWork,
                            loading: thread.nativeChildWorkLoading,
                            load: loadNativeWork
                        )
                        .padding(Space.m)
                    }
                    .frame(minWidth: 320, minHeight: 240, maxHeight: 420)
                }
            }
            if let parent = thread.parent {
                Button("Open parent") { openParent(parent.threadId) }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
        .glassChip(in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
    }
}

/// Actionable pending approval, question, or secret card bubbled up from a child thread.
struct BubbledRequestCard: View {
    let request: BubbledRequestView
    let respond: (String, String, String) -> Void
    let open: (String) -> Void

    private var relationTitle: String {
        switch request.relation {
        case "side_chat": "Side thread"
        case "fork": "Fork"
        default: "Subagent"
        }
    }

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: request.kind == "secret" ? "key.fill" : "hand.raised.fill")
                .foregroundStyle(Tint.caution)
            VStack(alignment: .leading, spacing: 1) {
                Text("\(relationTitle) · \(request.threadTitle) — \(request.title)")
                    .font(TypeRole.meta.weight(.semibold))
                    .lineLimit(1)
                if !request.detail.isEmpty {
                    Text(request.detail).font(TypeRole.badge).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: Space.s)
            if request.kind == "approval", !request.requestId.isEmpty {
                Button("Decline") { respond(request.threadId, request.requestId, "decline") }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                Button("Approve") { respond(request.threadId, request.requestId, "accept") }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
            }
            Button("Open") { open(request.threadId) }
                .buttonStyle(.borderless)
                .font(TypeRole.meta.weight(.semibold))
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
        .glassChip(tint: Tint.caution.opacity(0.18), in: RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
    }
}

/// Tappable floating pill showing active/total subagents on mobile.
struct AgentsPillButton: View {
    let agents: AgentsView
    let action: () -> Void

    private var label: String {
        let total = agents.rows.count
        if agents.activeCount > 0 || agents.waitingCount > 0 {
            return "\(agents.activeCount + agents.waitingCount)/\(total)"
        }
        return "\(total) done"
    }

    var body: some View {
        Button(action: action) {
            Label(label, systemImage: "person.2")
                .font(TypeRole.meta.weight(.medium))
                .monospacedDigit()
                .padding(.horizontal, Space.s)
                .padding(.vertical, Space.xs)
        }
        .buttonStyle(.bordered)
        .tint(agents.waitingCount > 0 ? Tint.caution : .accentColor)
        .accessibilityLabel("Agents: \(label)")
    }
}
