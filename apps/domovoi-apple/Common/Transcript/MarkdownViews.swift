import App
import SwiftUI

// MARK: - Markdown

struct MarkdownBlocks: View {
    let segments: [PreparedMarkdownSegment]
    let blockCount: Int
    /// Inline selection; off on iPhone rows whose long press is a menu
    /// (with "Select Text" in it), where the two would fight.
    var selectable = true
    /// A reply still being written: a caret after its last text.
    var streaming = false
    var onLayoutChange: (() -> Void)? = nil
    var beforeOpenArtifact: (() -> Void)? = nil

    init(preparedSegments: [PreparedMarkdownSegment], blockCount: Int, selectable: Bool = true, streaming: Bool = false, onLayoutChange: (() -> Void)? = nil) {
        self.segments = preparedSegments
        self.blockCount = blockCount
        self.selectable = selectable
        self.streaming = streaming
        self.onLayoutChange = onLayoutChange
    }

    init(blocks: [MarkdownBlock], selectable: Bool = true, streaming: Bool = false, onLayoutChange: (() -> Void)? = nil, beforeOpenArtifact: (() -> Void)? = nil) {
        self.segments = PreparedMarkdownSegment.build(from: blocks, itemId: "adhoc", version: 0)
        self.blockCount = blocks.count
        self.selectable = selectable
        self.streaming = streaming
        self.onLayoutChange = onLayoutChange
        self.beforeOpenArtifact = beforeOpenArtifact
    }

    /// The gap over a segment. Text has its line spacing under its last line too,
    /// as TextKit gives it.
    private func gap(before position: Int) -> CGFloat {
        let previous = segments[position - 1].kind
        let gap = Prose.gap(after: previous, before: segments[position].kind)
        return ["paragraph", "heading", "list_item", "quote"].contains(previous) ? gap + Prose.lineSpacing : gap
    }

    /// Whether the caret can sit at the end of the last block's text.
    static func caretInline(_ blocks: [MarkdownBlock]) -> Bool {
        guard let last = blocks.last else { return false }
        return !["code", "html_document", "html_source", "table_row", "rule"].contains(last.kind)
    }

    var body: some View {
        let content = VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(segments.enumerated()), id: \.element.id) { position, segment in
                if position > 0 { Color.clear.frame(height: gap(before: position)) }
                switch segment {
                case .block(let index, let preparedBlock):
                    // Equatable: while a reply streams, its earlier blocks
                    // aren't laid out again.
                    MarkdownBlockView(prepared: preparedBlock, caret: streaming && index == blockCount - 1, onLayoutChange: onLayoutChange, beforeOpenArtifact: beforeOpenArtifact).equatable()
                case .table(_, let rows, let columns):
                    MarkdownTable(rows: rows, columns: columns).equatable()
                }
            }
        }
        if selectable { content.textSelection(.enabled) } else { content.selectableText() }
    }
}

struct MarkdownBlockView: View, @MainActor Equatable {
    @Environment(\.findQuery) private var findQuery
    let prepared: PreparedMarkdownBlock
    /// Ends with the streaming caret.
    var caret = false
    var onLayoutChange: (() -> Void)? = nil
    var beforeOpenArtifact: (() -> Void)? = nil
    @Environment(\.core) private var core
    @Environment(\.inSideChat) private var inSideChat
    @Environment(\.colorScheme) private var colorScheme
    #if os(macOS)
    @Environment(\.proseScale) private var proseScale
    #endif

    private var block: MarkdownBlock { prepared.block }

    #if os(macOS)
    private var textSize: CGFloat {
        ((block.kind == "heading" ? Prose.headingSize(level: block.level) : ChatMetrics.body) * proseScale).rounded()
    }
    #endif

    private var listIndent: CGFloat {
        #if os(macOS)
        (Prose.listIndent * proseScale).rounded()
        #else
        Prose.listIndent
        #endif
    }

    /// The Mac's sizes follow the transcript's text size; the iPhone's, the system's.
    private var textFont: Font {
        let heading = block.kind == "heading"
        #if os(macOS)
        return .system(size: textSize, weight: heading ? .semibold : .regular)
        #else
        guard heading else { return .body }
        return switch block.level {
        case 0, 1: .title2.weight(.semibold)
        case 2: .title3.weight(.semibold)
        default: .headline
        }
        #endif
    }

    private var openDiagramArtifact: (() -> Void)? {
        guard !inSideChat, let id = block.artifactId, id.hasPrefix("plan-diagram:"), let core, let threadID = core.view.threadId else { return nil }
        return {
            beforeOpenArtifact?()
            core.update(.openArtifact(threadId: threadID, artifactId: id, version: nil, dark: colorScheme == .dark))
        }
    }

    static func == (a: Self, b: Self) -> Bool {
        a.prepared.cacheKey == b.prepared.cacheKey && a.prepared.block == b.prepared.block && a.caret == b.caret
    }

    /// The block's precomputed styled text, with the caret after it while the reply streams.
    private var renderedText: Text {
        #if os(macOS)
        let body = Text(proseText(prepared.attributedText.marking(findQuery), code: .system(size: (textSize * Prose.codeRatio).rounded(), design: .monospaced)))
        #else
        // `subheadline` is 0.9 of the body and follows the system's text size with it.
        let body = Text(block.kind == "heading" ? prepared.attributedText.marking(findQuery) : proseText(prepared.attributedText.marking(findQuery), code: .system(.subheadline, design: .monospaced)))
        #endif
        guard caret else { return body }
        let mark = Text(" ▍").foregroundStyle(.tint)
        return Text("\(body)\(mark)")
    }

    var body: some View {
        Group {
            switch block.kind {
            case "heading":
                renderedText
                    .accessibilityAddTraits(.isHeader)
                    .frame(maxWidth: Reading.column, alignment: .leading)
            case "code" where block.fenceClosed && block.language.lowercased() == "mermaid":
                DiagramPreview(source: block.text, openArtifact: openDiagramArtifact)
            case let kind where !inSideChat && !caret && block.artifactId != nil && ["html_document", "svg_document", "code"].contains(kind):
                let artifactId = block.artifactId ?? ""
                let threadId = core?.view.threadId ?? ""
                ArtifactCard(
                    title: block.artifactTitle.isEmpty ? ArtifactStyle.label(for: block.artifactKind) : block.artifactTitle,
                    kind: block.artifactKind.isEmpty ? "html" : block.artifactKind,
                    version: block.artifactVersion,
                    open: {
                        core?.update(.openArtifact(threadId: threadId, artifactId: artifactId, version: block.artifactVersion > 0 ? block.artifactVersion : nil, dark: colorScheme == .dark))
                    },
                    viewCode: {
                        core?.update(.openArtifact(threadId: threadId, artifactId: artifactId, version: block.artifactVersion > 0 ? block.artifactVersion : nil, dark: colorScheme == .dark))
                        core?.update(.setArtifactViewMode(mode: "code"))
                    }
                )
            case let kind where (kind == "html_document" && !caret) || (kind == "code" && block.fenceClosed && block.language.lowercased() == "html"):
                VStack(alignment: .leading, spacing: Space.s) {
                    HtmlArtifactButton(source: block.text)
                    CodeBlock(prepared: prepared, languageOverride: "html", onLayoutChange: onLayoutChange).equatable()
                }
            case "code", "html_source", "html_document", "svg_document":
                CodeBlock(prepared: prepared, onLayoutChange: onLayoutChange).equatable()
            case "list_item":
                HStack(alignment: .firstTextBaseline, spacing: 0) {
                    if let checked = block.taskChecked {
                        Image(systemName: checked ? "checkmark.square" : "square")
                            .foregroundStyle(.secondary)
                            .padding(.trailing, Space.xs)
                            .frame(minWidth: listIndent, alignment: .leading)
                            .accessibilityLabel(checked ? "Completed" : "Incomplete")
                    } else {
                        Text(block.continuation ? " " : block.ordered ? "\(block.number)." : "•")
                            .foregroundStyle(.secondary).monospacedDigit()
                            .padding(.trailing, Space.xs)
                            .frame(minWidth: listIndent, alignment: .leading)
                    }
                    renderedText
                }
                .padding(.leading, CGFloat(min(block.level + block.quoteDepth, 6)) * Space.l)
                .frame(maxWidth: Reading.column, alignment: .leading)
            case "quote":
                HStack(spacing: Space.s) {
                    Capsule().fill(.tertiary).frame(width: Space.xxs)
                    renderedText.foregroundStyle(.secondary)
                }
                // Nested quotes step in as far as nested list items.
                .padding(.leading, CGFloat(min(block.quoteDepth > 0 ? block.quoteDepth - 1 : 0, 5)) * Space.l)
                .frame(maxWidth: Reading.column, alignment: .leading)
            case "rule":
                Divider().padding(.vertical, Space.xs)
            default:
                renderedText.frame(maxWidth: Reading.column, alignment: .leading)
            }
        }
        .font(textFont)
        .lineSpacing(Prose.lineSpacing)
        .environment(\.openURL, OpenURLAction { url in
            if !inSideChat, url.scheme == "domovoi-artifact",
               let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
               let path = comps.queryItems?.first(where: { $0.name == "path" })?.value,
               let threadId = core?.view.threadId {
                core?.update(.openArtifactWorkspacePath(threadId: threadId, path: path, dark: colorScheme == .dark))
                return .handled
            }
            return .systemAction
        })
    }
}

/// A markdown table: columns as wide as their content (up to 280 pt, then
/// wrapped), scrolling sideways when wider than the screen instead of
/// squeezing every cell.
struct MarkdownTable: View, @MainActor Equatable {
    @Environment(\.findQuery) private var findQuery
    let rows: [PreparedTableRow]
    let columns: Int

    static func == (a: Self, b: Self) -> Bool {
        guard a.columns == b.columns, a.rows.count == b.rows.count else { return false }
        for (ra, rb) in zip(a.rows, b.rows) {
            if ra.header != rb.header || ra.cells.count != rb.cells.count { return false }
            for (ca, cb) in zip(ra.cells, rb.cells) {
                if ca.alignment != cb.alignment || ca.attributedText != cb.attributedText { return false }
            }
        }
        return true
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            TableLayout(columns: columns, maxColumnWidth: 280) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    let fill = row.header ? Color.secondary.opacity(0.12) : index.isMultiple(of: 2) ? Color.secondary.opacity(0.04) : Color.clear
                    // Short rows padded, so every row has a cell per column.
                    ForEach(0..<columns, id: \.self) { column in
                        let cell = column < row.cells.count ? row.cells[column] : PreparedTableCell(attributedText: AttributedString(), alignment: "left")
                        Text(cell.attributedText.marking(findQuery))
                            .multilineTextAlignment(cell.alignment == "right" ? .trailing : cell.alignment == "center" ? .center : .leading)
                            .fontWeight(row.header ? .semibold : .regular)
                            .padding(.horizontal, Space.s)
                            .padding(.vertical, Space.tight)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: cell.alignment == "right" ? .topTrailing : cell.alignment == "center" ? .top : .topLeading)
                            .background(fill)
                    }
                }
            }
            .font(.callout)
            .clipShape(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
        }
    }
}

/// Cells in rows of `columns`, row-major. Each column is as wide as its
/// widest cell's one-line width, at most `maxColumnWidth`; each row as tall
/// as its tallest cell at its column's width. Measuring at the width a cell
/// is drawn at keeps wrapped cells from spilling into the rows below (as a
/// `Grid` in a sideways scroll view did).
struct TableLayout: Layout {
    let columns: Int
    let maxColumnWidth: CGFloat

    struct Sizes {
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func makeCache(subviews: Subviews) -> Sizes? { nil }

    private func sizes(_ subviews: Subviews, _ cache: inout Sizes?) -> Sizes {
        if let cache { return cache }
        guard columns > 0 else { return Sizes() }
        var widths = Array(repeating: CGFloat(0), count: columns)
        for (i, cell) in subviews.enumerated() {
            widths[i % columns] = max(widths[i % columns], min(cell.sizeThatFits(.unspecified).width, maxColumnWidth))
        }
        var heights: [CGFloat] = []
        for (i, cell) in subviews.enumerated() {
            let height = cell.sizeThatFits(ProposedViewSize(width: widths[i % columns], height: nil)).height
            if i % columns == 0 { heights.append(height) } else { heights[heights.count - 1] = max(heights[heights.count - 1], height) }
        }
        let sizes = Sizes(widths: widths, heights: heights)
        cache = sizes
        return sizes
    }

    func updateCache(_ cache: inout Sizes?, subviews: Subviews) { cache = nil }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes?) -> CGSize {
        let s = sizes(subviews, &cache)
        return CGSize(width: s.widths.reduce(0, +), height: s.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes?) {
        let s = sizes(subviews, &cache)
        guard columns > 0 else { return }
        var y = bounds.minY
        var x = bounds.minX
        for (i, cell) in subviews.enumerated() {
            let (row, column) = (i / columns, i % columns)
            guard row < s.heights.count else { break }
            if column == 0 { x = bounds.minX }
            cell.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: s.widths[column], height: s.heights[row]))
            x += s.widths[column]
            if column == columns - 1 { y += s.heights[row] }
        }
    }
}

struct CodeBlock: View, @MainActor Equatable {
    @Environment(\.findQuery) private var findQuery
    let prepared: PreparedMarkdownBlock
    var languageOverride: String? = nil
    var onLayoutChange: (() -> Void)? = nil
    @State private var copied = false
    /// By reply and position, which a streaming block keeps.
    private var disclosureKey: String {
        "code:" + String(prepared.cacheKey.prefix(upTo: prepared.cacheKey.lastIndex(of: "#") ?? prepared.cacheKey.endIndex))
    }
    private var expanded: Bool {
        get { TranscriptDisclosures.shared[disclosureKey] ?? false }
        nonmutating set { TranscriptDisclosures.shared[disclosureKey] = newValue }
    }

    /// Long lines wrap rather than scroll sideways.
    private var wraps: Bool {
        get { TranscriptDisclosures.shared["wrap:" + disclosureKey] ?? false }
        nonmutating set { TranscriptDisclosures.shared["wrap:" + disclosureKey] = newValue }
    }
    private var code: String { prepared.block.text }
    private var language: String { languageOverride ?? prepared.block.language }
    private var lineCount: Int { prepared.codeLineCount }

    /// Drawn again only when the prepared code block changes.
    static func == (a: Self, b: Self) -> Bool {
        a.prepared.cacheKey == b.prepared.cacheKey && a.languageOverride == b.languageOverride && a.prepared.block.text == b.prepared.block.text
    }

    private var shown: AttributedString {
        prepared.codeText(expanded: expanded)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(language.isEmpty ? "code" : language).font(TypeRole.badge).foregroundStyle(.secondary)
                Spacer()
                Button {
                    wraps.toggle()
                    onLayoutChange?()
                } label: {
                    Label("Wrap Lines", systemImage: "arrow.turn.down.left")
                        .labelStyle(.iconOnly)
                        .font(IconRole.action)
                        // Colours, not hierarchical styles: those would take the button's tint.
                        .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                        .frame(minWidth: Size.chip, minHeight: Size.chip)
                        .contentShape(Rectangle())
                        .tapTarget(width: true)
                }
                .buttonStyle(.borderless)
                .help(wraps ? "Don't Wrap Lines" : "Wrap Lines")
                .accessibilityAddTraits(wraps ? .isSelected : [])
                Button {
                    Platform.copy(code)
                    Platform.selectionChanged()
                    copied = true
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .labelStyle(.iconOnly)
                        .font(IconRole.action)
                        .contentTransition(.symbolEffect(.replace))
                        .foregroundStyle(copied ? Tint.success : .secondary)
                        .frame(minWidth: Size.chip, minHeight: Size.chip)
                        .contentShape(Rectangle())
                        .tapTarget(width: true)
                }
                .buttonStyle(.borderless)
                .help("Copy")
                .accessibilityLabel(copied ? "Copied" : "Copy code")
            }
            // The copy button sets the bar's height.
            .padding(.leading, Space.m)
            .padding(.trailing, Space.xs)
            .background(.fill.tertiary)
            if wraps {
                Text(shown.marking(findQuery))
                    .font(Reading.codeFont)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(Space.m)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                ScrollView(.horizontal) {
                    Text(shown.marking(findQuery))
                        .font(Reading.codeFont)
                        .fixedSize()
                        .padding(Space.m)
                }
                .defaultScrollAnchor(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if lineCount > PreparedMarkdownBlock.codeFoldAbove {
                Button {
                    withAnimation(.snappy) { expanded.toggle() }
                    onLayoutChange?()
                } label: {
                    Label(expanded ? "Show less" : "Show all \(lineCount) lines", systemImage: expanded ? "chevron.up" : "chevron.down")
                        .font(TypeRole.note.weight(.medium))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, Space.tight)
                        .contentShape(Rectangle())
                        .tapTarget()
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .background(.fill.tertiary)
            }
        }
        .background(.fill.quaternary)
        .clipShape(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.5))
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}
