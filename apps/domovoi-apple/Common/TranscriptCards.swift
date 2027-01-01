import App
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// A plan the agent proposed: folded to its first lines when long, with
/// copy, save and share, and Implement while it can be carried out.
struct PlanItemCard: View {
    let item: ItemView
    var preparedSegments: [PreparedMarkdownSegment]? = nil
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    private var expanded: Bool {
        get { TranscriptDisclosures.shared["plan:\(item.id)"] ?? false }
        nonmutating set { TranscriptDisclosures.shared["plan:\(item.id)"] = newValue }
    }
    @State private var fullHeight: CGFloat = 0
    @State private var saving = false
    @State private var savePath = ""

    /// About eight lines of the plan.
    private static let foldedHeight: CGFloat = 180
    /// Folding only pays when it hides more than a couple of lines.
    private static let foldSlack: CGFloat = 40
    /// The same rule `PlanFoldLayout` applies, from the text's height as last seen.
    /// It only drives the fade and accessibility; the card's size comes from the
    /// layout, which decides in the same pass that measures the text.
    private var long: Bool { fullHeight > Self.foldedHeight + Self.foldSlack }
    private var folded: Bool { long && !expanded }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.s) {
                Label("Plan", systemImage: "list.bullet.clipboard").font(TypeRole.cardTitle).foregroundStyle(Tint.plan)
                if item.superseded {
                    Text("Superseded")
                        .badgeCapsule()
                        .foregroundStyle(.secondary)
                        .help("A later plan replaced this one")
                }
                Spacer(minLength: Space.s)
                menu
            }
            PlanFoldLayout(expanded: expanded, foldedHeight: Self.foldedHeight, slack: Self.foldSlack, spacing: Space.s, controlSpacing: Space.m) {
                Group {
                    if let preparedSegments {
                        MarkdownBlocks(preparedSegments: preparedSegments, blockCount: item.blocks.count, selectable: false, onLayoutChange: onLayoutChange)
                    } else {
                        MarkdownBlocks(blocks: item.blocks, selectable: false, onLayoutChange: onLayoutChange)
                    }
                }
                    .fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fullHeight = $0 }
                    .frame(minHeight: 0, alignment: .top)
                    .clipped()
                    .mask {
                        if folded {
                            LinearGradient(stops: [.init(color: .black, location: 0.7), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom)
                        } else {
                            Rectangle()
                        }
                    }
                if item.canImplement {
                    Button { actions.send(.implementPlan(planId: item.planId)) } label: {
                        Label("Implement Plan", systemImage: "play.fill")
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(Tint.plan)
                    .cardControlSize()
                    .help("Leave plan mode and have the agent carry out this plan")
                }
                Button {
                    withAnimation(.snappy) { expanded.toggle() }
                    onLayoutChange?()
                } label: { Text(expanded ? "Collapse" : "Show Full Plan").tapTarget() }
                .buttonStyle(.borderless)
                .font(.callout)
                // Collapses to nothing while the layout leaves it out.
                .frame(minWidth: 0, minHeight: 0)
                .clipped()
                .accessibilityHidden(!long)
            }
        }
        .padding(Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface()
        .opacity(item.superseded ? 0.55 : 1)
        .alert("Save Plan to Workspace", isPresented: $saving) {
            TextField("plans/<name>.md", text: $savePath)
            Button("Save") { actions.send(.savePlan(itemId: item.id, path: savePath.trimmingCharacters(in: .whitespaces))) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("A path in the thread's folder. Left empty, it goes under plans/.")
        }
    }

    private var menu: some View {
        Menu {
            Button { Platform.copy(item.text) } label: { Label("Copy Markdown", systemImage: "doc.on.doc") }
            Button {
                savePath = ""
                saving = true
            } label: { Label("Save to Workspace…", systemImage: "square.and.arrow.down") }
            ShareLink(item: item.text, subject: Text("Plan")) { Label("Share…", systemImage: "square.and.arrow.up") }
            #if os(macOS)
            Button("Export Markdown…", action: export)
            #endif
        } label: {
            Image(systemName: "ellipsis.circle").iconGlyph().foregroundStyle(.secondary)
        }
        .iconMenu()
        .fixedSize()
        .accessibilityLabel("Plan actions")
    }

    #if os(macOS)
    /// The plan's markdown as a file wherever the reader picks.
    private func export() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.init(filenameExtension: "md") ?? .plainText]
        panel.nameFieldStringValue = "plan.md"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        try? item.text.write(to: url, atomically: true, encoding: .utf8)
    }
    #endif
}

/// The plan text with its controls row under it, folding a long plan to its first
/// lines in one layout pass. Deciding from a height measured on an earlier pass
/// made a fresh card lay out unfolded first, and the macOS transcript sizes rows
/// before their first frame, so it caught that tall pass.
///
/// Subviews: the text, then Implement when shown, then the fold toggle last. The
/// toggle is laid out only when folding pays; otherwise it gets a zero size, so it
/// must accept one.
private struct PlanFoldLayout: Layout {
    var expanded: Bool
    var foldedHeight: CGFloat
    var slack: CGFloat
    var spacing: CGFloat
    var controlSpacing: CGFloat

    struct Cache {
        var width: CGFloat?
        var fullHeight: CGFloat = 0
    }

    private struct Plan {
        var textHeight: CGFloat
        var long: Bool
        var controls: [(LayoutSubview, CGSize)]
        var rowHeight: CGFloat
    }

    func makeCache(subviews: Subviews) -> Cache { Cache() }

    func updateCache(_ cache: inout Cache, subviews: Subviews) { cache = Cache() }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        guard let text = subviews.first else { return .zero }
        let width = proposal.width ?? text.sizeThatFits(.unspecified).width
        let plan = plan(width: width, subviews: subviews, cache: &cache)
        return CGSize(width: width, height: plan.textHeight + (plan.rowHeight > 0 ? spacing + plan.rowHeight : 0))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        guard let text = subviews.first else { return }
        let plan = plan(width: bounds.width, subviews: subviews, cache: &cache)
        text.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: plan.textHeight))
        if !plan.long, subviews.count > 1, let toggle = subviews.last {
            toggle.place(at: bounds.origin, proposal: .zero)
        }
        var x = bounds.minX
        let rowMidY = bounds.minY + plan.textHeight + spacing + plan.rowHeight / 2
        for (subview, size) in plan.controls {
            subview.place(at: CGPoint(x: x, y: rowMidY), anchor: .leading, proposal: ProposedViewSize(size))
            x += size.width + controlSpacing
        }
    }

    private func plan(width: CGFloat, subviews: Subviews, cache: inout Cache) -> Plan {
        if cache.width != width {
            cache.width = width
            cache.fullHeight = subviews[0].sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        }
        let long = cache.fullHeight > foldedHeight + slack
        var controls: [(LayoutSubview, CGSize)] = []
        for index in subviews.indices.dropFirst() where index < subviews.count - 1 || long {
            controls.append((subviews[index], subviews[index].sizeThatFits(.unspecified)))
        }
        return Plan(
            textHeight: long && !expanded ? foldedHeight : cache.fullHeight,
            long: long,
            controls: controls,
            rowHeight: controls.map(\.1.height).max() ?? 0
        )
    }
}

/// The agent's to-do list; folded, its header says how far along it is.
struct TodoCard: View {
    let item: ItemView
    var onLayoutChange: (() -> Void)? = nil
    private var expanded: Bool? {
        get { TranscriptDisclosures.shared["todo:\(item.id)"] }
        nonmutating set { TranscriptDisclosures.shared["todo:\(item.id)"] = newValue }
    }

    var body: some View {
        let isOpen = expanded ?? !item.collapsed
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy) { expanded = !isOpen }
                onLayoutChange?()
            } label: {
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    DisclosureChevron(open: isOpen)
                    Image(systemName: "checklist").font(IconRole.row).iconColumn().accessibilityHidden(true)
                    Text(item.title.isEmpty ? "To-dos" : item.title)
                        .lineLimit(isOpen ? 3 : 1)
                    Spacer(minLength: Space.s)
                    if !isOpen, !item.progress.isEmpty {
                        Text(item.progress).font(TypeRole.note).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                .font(TypeRole.cardTitle)
                .cardRowInset()
            }
            .buttonStyle(.plain)
            .accessibilityValue(item.progress)
            if isOpen {
                // Under the header's icon, as in the other cards.
                TodoSteps(todos: item.todos)
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.bottom, Space.m)
                    .transition(.opacity)
            }
        }
        .padding(.horizontal, Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface()
    }
}

struct TodoSteps: View {
    let todos: [TodoView]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            ForEach(Array(todos.enumerated()), id: \.offset) { _, todo in
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    Image(systemName: todo.status == "completed" ? "checkmark.circle.fill" : todo.status == "in_progress" ? "circle.dotted.circle" : "circle")
                        .foregroundStyle(todo.status == "completed" ? Tint.success : todo.status == "in_progress" ? Color.accentColor : .secondary)
                    Text(todo.text)
                        .strikethrough(todo.status == "completed")
                        .foregroundStyle(todo.status == "completed" ? .secondary : .primary)
                        .fontWeight(todo.status == "in_progress" ? .medium : .regular)
                }
                .font(.callout)
                .accessibilityElement(children: .combine)
                .accessibilityValue(todo.status.replacingOccurrences(of: "_", with: " "))
            }
        }
    }
}

/// A note in the conversation (context compacted, continued with another
/// model); one with a summary opens to show it. One addressed to the reader
/// (`item.notice`) shows its words at once, a warning in its own color.
struct NoticeRow: View {
    let item: ItemView
    let preparedSegments: [PreparedMarkdownSegment]
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil

    var body: some View {
        if let mark = item.mark, !mark.undoRevision.isEmpty {
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                notice
                Button("Undo") { actions.send(.bots(action: .undoMemory(id: mark.undoBot, revision: mark.undoRevision))) }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Undo the tidied memory")
            }
        } else {
            notice
        }
    }

    @ViewBuilder
    private var notice: some View {
        if let notice = item.notice {
            let warning = notice.tone == "warning"
            VStack(alignment: .leading, spacing: Space.s) {
                // The title says "Warning" too, so color alone doesn't tell.
                Label(item.title, systemImage: warning ? "exclamationmark.triangle.fill" : "info.circle")
                    .font(TypeRole.step)
                    .foregroundStyle(warning ? AnyShapeStyle(Tint.caution) : AnyShapeStyle(.secondary))
                if !item.blocks.isEmpty {
                    MarkdownBlocks(preparedSegments: preparedSegments, blockCount: item.blocks.count, onLayoutChange: onLayoutChange)
                }
                if item.truncated {
                    Button { actions.send(.expandItem(id: item.id)) } label: { Text("Show All").tapTarget() }
                        .font(TypeRole.note)
                        .buttonStyle(.borderless)
                }
            }
            .padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .cardSurface()
        } else if item.text.isEmpty {
            // A line like the notices that open, its icon in the same place.
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                Image(systemName: "info.circle").font(IconRole.row).iconColumn().accessibilityHidden(true)
                Text(item.title)
            }
            .font(TypeRole.step)
            .foregroundStyle(.secondary)
            .padding(.leading, Space.disclosureIndent)
            .stepRow()
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
        } else {
            Collapsible(key: "notice:\(item.id)", title: item.title, icon: "info.circle", status: item.status, startCollapsed: item.collapsed, onLayoutChange: onLayoutChange) {
                Text(item.text)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}
