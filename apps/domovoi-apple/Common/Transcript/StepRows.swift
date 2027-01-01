import App
import SwiftUI

/// Steps of a turn (commands, edits, tools, thinking) folded under one
/// summary, which follows the step the agent is on. The reader opens and
/// closes it; it never does so by itself.
struct StepGroup: View, @MainActor Equatable {
    let group: PreparedStepGroup
    /// The find bar's current match: the group opens while it holds it.
    var revealing: String?
    var activityJump: UUID?
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    private var expanded: Bool? {
        get { TranscriptDisclosures.shared["group:\(group.id)"] }
        nonmutating set { TranscriptDisclosures.shared["group:\(group.id)"] = newValue }
    }

    /// What the steps did. Only the count of those that failed is in red: the
    /// rest of the group went well.
    private var summary: Text {
        let text = group.summary
        guard group.failed, text.hasSuffix(" failed"), let dot = text.range(of: " · ", options: .backwards) else {
            return Text(text).foregroundStyle(.secondary)
        }
        let done = Text(text[..<dot.upperBound]).foregroundStyle(.secondary)
        let failed = Text(text[dot.upperBound...]).foregroundStyle(Tint.danger)
        return Text("\(done)\(failed)")
    }

    /// O(1) equality check via precomputed `renderVersion`.
    static func == (a: Self, b: Self) -> Bool {
        a.group.renderVersion == b.group.renderVersion && a.revealing == b.revealing
            && a.activityJump == b.activityJump
    }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        let holdsMatch = revealing.map { id in group.items.contains { $0.id == id } } ?? false
        let open = holdsMatch || (expanded ?? false)
            VStack(alignment: .leading, spacing: Space.xs) {
                Button {
                    withAnimation(.snappy) { expanded = !open }
                    onLayoutChange?()
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                        DisclosureChevron(open: open)
                        Image(systemName: group.icon).font(IconRole.row).foregroundStyle(.secondary).iconColumn()
                        summary.font(TypeRole.step).lineLimit(2)
                        Spacer(minLength: 0)
                        StatusDot(status: group.running ? "running" : group.stopped ? "interrupted" : "")
                    }
                    .stepRow()
                }
                .buttonStyle(.plain)
                .accessibilityHint(open ? "Hides the steps" : "Shows the steps")
                if !open, !group.groupImages.isEmpty {
                    // The images the steps looked at show while they are folded.
                    GroupImageStrip(images: group.groupImages)
                        .padding(.leading, Space.disclosureIndent)
                }
                if open {
                    // The steps start under the header's icon, not its chevron.
                    VStack(alignment: .leading, spacing: Space.xxs) {
                        ForEach(group.items) { prepared in
                            ItemRow(prepared: prepared, retryBlocked: false, actions: actions, onLayoutChange: onLayoutChange).equatable()
                                .id(prepared.id)
                        }
                    }
                    .padding(.leading, Space.disclosureIndent)
                    .overlay(alignment: .leading) {
                        // A thread down the side, under the chevron, ties the
                        // steps to their summary.
                        Rectangle().fill(.quaternary).frame(width: 1).padding(.leading, Size.chevron / 2)
                    }
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }
            .padding(.top, group.startsTurn ? ChatMetrics.turnLead : 0)
        .onChange(of: activityJump, initial: true) {
            if activityJump != nil {
                expanded = true
                onLayoutChange?()
            }
        }
    }
}

/// Small thumbnails of the images a folded group of steps looked at; a tap
/// shows them full size, from that one.
struct GroupImageStrip: View {
    let images: [ImageView]
    @State private var gallery: ImageGallery?
    @Environment(\.showImages) private var showImages

    var body: some View {
        HStack(spacing: Space.xs) {
            ForEach(Array(images.enumerated()), id: \.offset) { i, image in
                ImageTile(image: image, side: 48) {
                    let shown = ImageGallery(images: images, start: i)
                    if let showImages { showImages(shown) } else { gallery = shown }
                }
                .id(image.url)
            }
        }
        .imageGallery($gallery)
    }
}

/// A step of the agent's work as one line: what it did, to what, and how it
/// went ("Read present.rs · src · lines 1–60", "Ran cargo test · exit 101").
/// Open, it shows what more there is: the command as run, the tool's
/// arguments, links, the file it read, the diff, the output. A step with
/// nothing more is a plain line with no disclosure.
struct StepRow: View {
    @Environment(\.findQuery) private var findQuery
    let prepared: PreparedItem
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    private var expanded: Bool? {
        get { TranscriptDisclosures.shared["step:\(prepared.id)"] }
        nonmutating set { TranscriptDisclosures.shared["step:\(prepared.id)"] = newValue }
    }
    @Environment(\.core) private var core
    @Environment(\.inSideChat) private var inSideChat
    @Environment(\.colorScheme) private var colorScheme

    private var item: ItemView { prepared.item }

    var body: some View {
        let isOpen = item.expandable && (expanded ?? !item.collapsed)
        VStack(alignment: .leading, spacing: 0) {
            if item.expandable {
                Button {
                    withAnimation(.snappy) { expanded = !isOpen }
                    // A file change's diff is built when its row opens.
                    if !isOpen, item.kind == "file_change" {
                        core?.update(.expandItem(id: item.id))
                    }
                    onLayoutChange?()
                } label: {
                    header(open: isOpen)
                }
                .buttonStyle(.plain)
                .accessibilityHint(isOpen ? "Hides the details" : "Shows the details")
            } else {
                header(open: nil)
            }
            if !item.images.isEmpty {
                // What the agent looked at shows without opening the step.
                MessageImages(images: item.images, single: 120)
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
            }
            if isOpen {
                details
                    .stepDetails()
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
                    .transition(.opacity)
            }
        }
    }

    private func header(open: Bool?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            // A plain line keeps the chevron's column, so the icons line up.
            DisclosureChevron(open: open ?? false).opacity(open == nil ? 0 : 1)
            Image(systemName: StepRow.symbol(item.icon, kind: item.kind.wire)).font(IconRole.row).foregroundStyle(iconTint).iconColumn()
            line(open: open ?? false)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !inSideChat, item.kind == "file_change", let artifactId = item.artifactId, !item.streaming {
                Button {
                    actions.send(.openArtifact(threadId: core?.view.threadId ?? "", artifactId: artifactId, version: item.artifactVersion > 0 ? item.artifactVersion : nil, dark: colorScheme == .dark))
                } label: {
                    Label("Preview", systemImage: "sparkles.rectangle.stack")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, Space.s)
                        .padding(.vertical, 3)
                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                        .foregroundStyle(Color.accentColor)
                }
                .buttonStyle(.borderless)
                .fixedSize()
            }
            // The exit badge says "exit 101" itself.
            if !item.badge.isEmpty, item.badge != exitCode.map({ "exit \($0)" }) {
                Text(item.badge)
                    .font(TypeRole.note.monospacedDigit())
                    .foregroundStyle(item.badgeTone == "failed" ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.secondary))
                    .lineLimit(1)
                    .fixedSize()
            }
            // A quiet check for success (as on Android and desktop); a pill only when it failed.
            if exitCode == 0 {
                Image(systemName: "checkmark")
                    .font(TypeRole.note)
                    .foregroundStyle(.secondary)
                    .help("Exited successfully")
                    .accessibilityLabel("Exited successfully")
            } else if let exitCode {
                Text("exit \(exitCode)")
                    .monospacedDigit()
                    .foregroundStyle(Tint.danger)
                    .badgeCapsule(tint: Tint.danger)
                    .fixedSize()
                    .help("Exited with code \(exitCode)")
            }
            StatusDot(status: item.status)
        }
        .stepRow()
        .accessibilityElement(children: .combine)
    }

    /// Verb, then what it worked on, then the detail; the detail gives way first.
    @ViewBuilder private func line(open: Bool) -> some View {
        let title = item.title
        let dimmed = item.status == "interrupted"
        HStack(alignment: .firstTextBaseline, spacing: Space.xs) {
            if !item.verb.isEmpty {
                Text(item.verb).font(TypeRole.step.weight(.medium)).foregroundStyle(dimmed ? .secondary : .primary)
                    .lineLimit(1).fixedSize()
            }
            if !title.isEmpty || item.verb.isEmpty {
                Text(AttributedString(title.isEmpty ? "…" : title).marking(findQuery))
                    .font(item.mono ? TypeRole.stepMono : TypeRole.step)
                    .foregroundStyle(item.verb.isEmpty && !dimmed ? .primary : .secondary)
                    .lineLimit(open ? 4 : 1)
                    .truncationMode(item.icon == "command" ? .tail : .middle)
                    .layoutPriority(1)
            }
            if !item.subtitle.isEmpty {
                Text(item.subtitle).font(TypeRole.note).foregroundStyle(.tertiary).lineLimit(1)
            }
        }
    }

    @ViewBuilder private var details: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if !item.text.isEmpty {
                Text(item.text)
                    .font(TypeRole.monoSmall)
                    .foregroundStyle(item.kind == "file_change" ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.secondary))
                    .textSelection(.enabled)
            }
            if !item.fields.isEmpty {
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Space.m, verticalSpacing: Space.xs) {
                    ForEach(Array(item.fields.enumerated()), id: \.offset) { _, field in
                        GridRow {
                            Text(field.label).font(TypeRole.note).foregroundStyle(.secondary).gridColumnAlignment(.trailing)
                            Text(field.value)
                                .font(field.mono ? TypeRole.monoSmall : TypeRole.note)
                                .lineLimit(item.truncated ? 12 : nil)
                                .textSelection(.enabled)
                        }
                    }
                }
            }
            if !item.links.isEmpty {
                VStack(alignment: .leading, spacing: Space.xs) {
                    ForEach(item.links, id: \.url) { link in
                        if let url = URL(string: link.url) {
                            Link(destination: url) {
                                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                                    Text(link.title).font(TypeRole.note).lineLimit(1)
                                    Text(link.host).font(TypeRole.metaSmall).foregroundStyle(.secondary).lineLimit(1)
                                }
                            }
                            .help(link.url)
                        }
                    }
                }
            }
            if !item.blocks.isEmpty {
                MarkdownBlocks(preparedSegments: prepared.segments, blockCount: item.blocks.count, selectable: true, streaming: false, onLayoutChange: onLayoutChange)
            }
            if let diff = item.diff {
                DiffPreview(file: diff) { openDetail(.diff) }
            }
            if let output = item.output, !output.isEmpty {
                if !item.fields.isEmpty || !item.text.isEmpty { Divider() }
                if item.kind == "command" {
                    OutputPreview(output: output) { openDetail(.output) }
                } else {
                    Text(output).font(TypeRole.monoSmall).lineLimit(item.truncated ? 40 : nil).selectable(limited: item.truncated)
                }
            } else if item.kind == "command", item.status == "running" {
                Text("Running…").font(TypeRole.note).foregroundStyle(.secondary)
            }
            if item.truncated {
                Button { actions.send(.expandItem(id: item.id)) } label: { Text("Show All").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
            }
        }
    }

    private func openDetail(_ kind: TranscriptDetail.Shown.Kind) {
        TranscriptDetail.shared.shown = .init(itemId: item.id, kind: kind, sideChat: inSideChat)
    }

    /// A finished command's exit code.
    private var exitCode: Int64? {
        item.kind == "command" && item.status != "running" ? item.exitCode : nil
    }

    private var iconTint: Color {
        if item.status == "failed" || item.badgeTone == "failed" { return Tint.danger }
        switch item.status {
        case "waiting": return Tint.caution
        case "running": return .accentColor
        default: return .secondary
        }
    }

    /// A step's icon from its kind of work.
    static func symbol(_ icon: String, kind: String) -> String {
        switch icon {
        case "read": return "doc.text"
        case "image": return "photo"
        case "search": return "magnifyingglass"
        case "list": return "folder"
        case "command": return "terminal"
        case "edit": return "pencil.line"
        case "web": return "globe"
        case "fetch": return "link"
        case "mcp": return "puzzlepiece.extension"
        case "skill": return "sparkles"
        case "agent": return "person.2"
        case "question": return "questionmark.bubble"
        case "wait": return "clock"
        case "tool": return "wrench.and.screwdriver"
        default:
            switch kind {
            case "command": return "terminal"
            case "file_change": return "pencil.line"
            default: return "wrench.and.screwdriver"
            }
        }
    }
}

/// A row with a disclosure header (commands, file changes, tools, reasoning).
struct Collapsible<Content: View>: View {
    @Environment(\.findQuery) private var findQuery
    /// What `TranscriptDisclosures` knows it by.
    let key: String
    let title: String
    let icon: String
    var monospaced = false
    var status = ""
    let startCollapsed: Bool
    var trailing: String?
    var onLayoutChange: (() -> Void)? = nil
    @ViewBuilder let content: () -> Content
    private var expanded: Bool? {
        get { TranscriptDisclosures.shared[key] }
        nonmutating set { TranscriptDisclosures.shared[key] = newValue }
    }

    var body: some View {
        let isOpen = expanded ?? !startCollapsed
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy) { expanded = !isOpen }
                onLayoutChange?()
            } label: {
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    DisclosureChevron(open: isOpen)
                    Image(systemName: icon).font(IconRole.row).foregroundStyle(statusColor).iconColumn()
                    Text(AttributedString(title.isEmpty ? "…" : title).marking(findQuery))
                        .font(monospaced ? TypeRole.stepMono : TypeRole.step)
                        .foregroundStyle(.secondary)
                        .lineLimit(isOpen ? 4 : 1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let trailing { Text(trailing).font(TypeRole.note.monospacedDigit()).foregroundStyle(.secondary) }
                    StatusDot(status: status)
                }
                .stepRow()
            }
            .buttonStyle(.plain)
            if isOpen {
                // Under the header's icon, not its chevron.
                content()
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
                    .transition(.opacity)
            }
        }
    }

    private var statusColor: Color {
        switch status {
        case "failed": return Tint.danger
        case "waiting": return Tint.caution
        case "running": return .accentColor
        default: return .secondary
        }
    }
}

/// A step's state at the end of its row: a pulsing dot while it runs, an
/// orange one while it waits, "Stopped" when it was cut short.
struct StatusDot: View {
    let status: String

    var body: some View {
        switch status {
        case "running":
            Circle().fill(Color.accentColor).frame(width: Size.dot, height: Size.dot).pulsing()
                .accessibilityLabel("Running")
        case "waiting":
            Circle().fill(Tint.caution).frame(width: Size.dot, height: Size.dot).pulsing()
                .accessibilityLabel("Waiting")
        case "interrupted":
            Text("Stopped").font(TypeRole.badge).foregroundStyle(.secondary)
        default:
            EmptyView()
        }
    }
}
