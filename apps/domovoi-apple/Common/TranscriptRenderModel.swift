@preconcurrency import App
import Foundation
import SwiftUI

/// The measures of a reply's prose. The Mac draws plain replies with TextKit and
/// the rest with SwiftUI: both take their sizes and gaps from here, so a reply
/// with a table in it reads as the ones around it do.
enum Prose {
    /// Room added to the body's own line height.
    #if os(iOS)
    static let lineSpacing: CGFloat = 4
    #else
    static var lineSpacing: CGFloat { ChatMetrics.bodyLine - 17 + Reading.line.extra }
    #endif
    /// Inline code, against the text it stands in.
    static let codeRatio: CGFloat = 0.9
    static let codeFill = 0.06
    /// How far the tile behind inline code reaches past the code.
    static let codeInset: CGFloat = 3
    /// The gap between the code and the character beside it: the tile, and a
    /// point that keeps it off that character.
    static let codeRoom: CGFloat = codeInset + 1

    /// From a list item's marker to its text: room for "99.".
    static let listIndent: CGFloat = 26

    #if os(macOS)
    static func headingSize(level: UInt32) -> CGFloat {
        switch level {
        case 0, 1: ChatMetrics.heading1
        case 2: ChatMetrics.heading2
        case 3: ChatMetrics.heading3
        default: ChatMetrics.heading4
        }
    }
    #endif

    /// The gap between two blocks, from the kind of one to the kind of the next.
    static func gap(after previous: String, before next: String) -> CGFloat {
        if next == "heading" { return ChatMetrics.headingAbove }
        if previous == "heading" { return ChatMetrics.headingBelow }
        if previous == "list_item", next == "list_item" { return ChatMetrics.listGap }
        return ChatMetrics.paragraphGap
    }
}

/// Fast, thread-safe markdown run styling usable off the main thread.
func styledMarkdown(_ runs: [MarkdownRun], fallback: String) -> AttributedString {
    guard !runs.isEmpty else { return AttributedString(fallback) }
    return runs.reduce(into: AttributedString()) { text, run in
        var part = AttributedString(run.text)
        var intent: InlinePresentationIntent = []
        if run.bold { intent.insert(.stronglyEmphasized) }
        if run.italic { intent.insert(.emphasized) }
        if run.strike { intent.insert(.strikethrough) }
        if run.code {
            intent.insert(.code)
            part.backgroundColor = Color.primary.opacity(Prose.codeFill)
        }
        if !intent.isEmpty { part.inlinePresentationIntent = intent }
        if let link = run.link {
            part.link = URL(string: link)
        } else if let wsPath = run.workspaceLink,
                  let encoded = wsPath.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed),
                  let url = URL(string: "domovoi-artifact://workspace?path=\(encoded)") {
            part.link = url
        }
        text += part
    }
}

/// Styled text with its inline code in `font`: monospaced letters read larger than
/// the text around them.
func proseText(_ text: AttributedString, code font: Font) -> AttributedString {
    var text = text
    for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
        text[run.range].font = font
    }
    return text
}

/// Thread-safe cached formatting for turn durations and timestamps, called off
/// the main thread when building `PreparedItem`s instead of during SwiftUI body passes.
enum TurnTime {
    private static let lock = NSLock()
    private static let todayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .none
        f.timeStyle = .short
        return f
    }()
    private static let otherDayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .short
        return f
    }()

    /// "14:37", with the day when it was another one and `dated`.
    static func moment(_ ms: Int64, dated: Bool) -> String {
        guard ms > 0 else { return "" }
        let date = Date(timeIntervalSince1970: Double(ms) / 1000)
        lock.lock()
        defer { lock.unlock() }
        return (dated && !Calendar.current.isDateInToday(date) ? otherDayFormatter : todayFormatter).string(from: date)
    }

    static func duration(_ ms: Int64) -> String {
        let s = Int(ms / 1000)
        if s < 60 { return "\(s)s" }
        if s < 3600 { return "\(s / 60)m \(String(format: "%02d", s % 60))s" }
        return "\(s / 3600)h \(String(format: "%02d", s % 3600 / 60))m"
    }

    /// "14:37 · 5m 04s"; a side of it that isn't known is left out.
    static func text(started: Int64, duration ms: Int64) -> String {
        guard started > 0 else { return ms > 0 ? duration(ms) : "" }
        let date = Date(timeIntervalSince1970: Double(started) / 1000)
        lock.lock()
        let time: String
        if Calendar.current.isDateInToday(date) {
            time = todayFormatter.string(from: date)
        } else {
            time = otherDayFormatter.string(from: date)
        }
        lock.unlock()
        return ms > 0 ? "\(time) · \(duration(max(1000, ms)))" : time
    }
}

/// Precomputed markdown block built on `CoreEngine.queue`, avoiding synchronous
/// `AttributedString` construction and newline counting on the main thread.
struct PreparedMarkdownBlock: @unchecked Sendable {
    static let codeFoldAbove = 30
    static let codeFoldedLines = 20

    let block: MarkdownBlock
    let attributedText: AttributedString
    let codeLineCount: Int
    let foldedCode: AttributedString?
    let fullCode: AttributedString?
    let cacheKey: String

    init(block: MarkdownBlock, cacheKey: String) {
        self.block = block
        self.cacheKey = cacheKey
        switch block.kind {
        case "code", "html_source", "html_document", "svg_document":
            let count = CodeHighlight.lineCount(block.text)
            self.codeLineCount = count
            self.attributedText = AttributedString()
            if count > Self.codeFoldAbove {
                self.foldedCode = CodeHighlight.text(block.spans, fallback: block.text, maxLines: Self.codeFoldedLines)
                self.fullCode = nil
            } else {
                let highlighted = CodeHighlight.text(block.spans, fallback: block.text)
                self.foldedCode = nil
                self.fullCode = highlighted
            }
        case "rule":
            self.attributedText = AttributedString()
            self.codeLineCount = 0
            self.foldedCode = nil
            self.fullCode = nil
        default:
            self.attributedText = styledMarkdown(block.runs, fallback: block.text)
            self.codeLineCount = 0
            self.foldedCode = nil
            self.fullCode = nil
        }
    }

    func codeText(expanded: Bool) -> AttributedString {
        if !expanded, let foldedCode { return foldedCode }
        if let fullCode { return fullCode }
        return CodeHighlight.cachedText(cacheKey: cacheKey, spans: block.spans, fallback: block.text, maxLines: nil)
    }
}

struct PreparedTableCell: @unchecked Sendable {
    let attributedText: AttributedString
    let alignment: String
}

struct PreparedTableRow: @unchecked Sendable {
    let header: Bool
    let cells: [PreparedTableCell]
}

/// Pre-grouped markdown segments: consecutive table rows are merged once off the main thread.
enum PreparedMarkdownSegment: Identifiable, @unchecked Sendable {
    case block(Int, PreparedMarkdownBlock)
    case table(Int, [PreparedTableRow], columns: Int)

    /// The kind of block it is, for the gap beside it.
    var kind: String {
        switch self {
        case .block(_, let prepared): prepared.block.kind
        case .table: "table"
        }
    }

    var id: Int {
        switch self {
        case .block(let i, _), .table(let i, _, _): return i
        }
    }

    static func build(
        from blocks: [MarkdownBlock],
        itemId: String,
        version: UInt64,
        reusing previous: [PreparedMarkdownSegment] = []
    ) -> [PreparedMarkdownSegment] {
        guard !blocks.isEmpty else { return [] }
        // Fast prefix index for reusing unchanged blocks during streaming replies.
        var prevBlocks: [Int: PreparedMarkdownBlock] = [:]
        if !previous.isEmpty {
            prevBlocks.reserveCapacity(previous.count)
            for seg in previous {
                if case .block(let idx, let prepared) = seg {
                    prevBlocks[idx] = prepared
                }
            }
        }
        var out: [PreparedMarkdownSegment] = []
        out.reserveCapacity(blocks.count)
        var i = 0
        while i < blocks.count {
            let block = blocks[i]
            if block.kind == "table_row" {
                let start = i
                var rawRows: [MarkdownBlock] = [block]
                i += 1
                while i < blocks.count, blocks[i].kind == "table_row", !blocks[i].header {
                    rawRows.append(blocks[i])
                    i += 1
                }
                let columns = rawRows.map(\.cells.count).max() ?? 0
                let rows = rawRows.map { row -> PreparedTableRow in
                    let cells = (0..<columns).map { col -> PreparedTableCell in
                        let align = row.alignments.indices.contains(col) ? row.alignments[col] : "left"
                        let text: AttributedString
                        if col < row.cells.count {
                            let runs = row.cellRuns.indices.contains(col) ? row.cellRuns[col] : []
                            text = styledMarkdown(runs, fallback: row.cells[col])
                        } else {
                            text = AttributedString()
                        }
                        return PreparedTableCell(attributedText: text, alignment: align)
                    }
                    return PreparedTableRow(header: row.header, cells: cells)
                }
                out.append(.table(start, rows, columns: columns))
            } else {
                // Reuse unchanged blocks (and keep their stable cacheKey) so streaming
                // only re-prepares the modified tail blocks and preserves CodeHighlight hits.
                if let existing = prevBlocks[i], existing.block == block {
                    out.append(.block(i, existing))
                } else {
                    let prepared = PreparedMarkdownBlock(block: block, cacheKey: "\(itemId)#\(i)#\(version)")
                    out.append(.block(i, prepared))
                }
                i += 1
            }
        }
        return out
    }
}

#if os(macOS)
/// Per-item cache for AppKit TextKit 1 attributed strings and measured heights,
/// avoiding redundant builds and triple layout passes across `heightOfRow`, `configure`, and `layout()`.
final class MacTextMeasureCache: @unchecked Sendable {
    private let lock = NSLock()
    private var attributedByScale: [Int: NSAttributedString] = [:]
    private var heightByKey: [Int64: CGFloat] = [:]

    private static func scaleKey(_ scale: CGFloat) -> Int {
        Int((scale * 1000).rounded())
    }

    func attributed(scale: CGFloat, make: () -> NSAttributedString) -> NSAttributedString {
        let key = Self.scaleKey(scale)
        lock.lock()
        if let hit = attributedByScale[key] {
            lock.unlock()
            return hit
        }
        lock.unlock()
        let built = make()
        lock.lock()
        attributedByScale[key] = built
        lock.unlock()
        return built
    }

    func height(widthBucket: Int, scale: CGFloat) -> CGFloat? {
        let key = (Int64(widthBucket) << 20) | Int64(Self.scaleKey(scale) & 0xFFFFF)
        lock.lock()
        defer { lock.unlock() }
        return heightByKey[key]
    }

    func storeHeight(_ height: CGFloat, widthBucket: Int, scale: CGFloat) {
        let key = (Int64(widthBucket) << 20) | Int64(Self.scaleKey(scale) & 0xFFFFF)
        lock.lock()
        heightByKey[key] = height
        lock.unlock()
    }
}
#endif

/// A transcript item together with its precomputed render artifacts and O(1) version token.
struct PreparedItem: Identifiable, @unchecked Sendable {
    let item: ItemView
    let renderVersion: UInt64
    let segments: [PreparedMarkdownSegment]
    let caretInline: Bool
    /// True when an assistant message consists solely of simple prose/heading/list/quote blocks
    /// (no code blocks, tables, diagrams, or artifacts), eligible for fast AppKit text rendering.
    let isPureProseAssistant: Bool
    #if os(macOS)
    let macTextCache = MacTextMeasureCache()
    #endif

    var id: String { item.id }

    /// A day or a bot's name stands above it, and has the turn's room.
    var marked: Bool { item.mark.map { !$0.dayLabel.isEmpty || $0.botSpeaks } ?? false }

    /// The room above the row when it starts a turn. Under a group's or a fold's
    /// line, that line has it.
    var turnLead: CGFloat {
        item.startsTurn && item.group.isEmpty && item.fold.isEmpty && !marked ? ChatMetrics.turnLead : 0
    }

    init(item: ItemView, renderVersion: UInt64, previous: PreparedItem? = nil) {
        self.item = item
        self.renderVersion = renderVersion
        let segments = PreparedMarkdownSegment.build(
            from: item.blocks,
            itemId: item.id,
            version: renderVersion,
            reusing: previous?.segments ?? []
        )
        self.segments = segments
        if let last = item.blocks.last {
            self.caretInline = !["code", "html_document", "html_source", "table_row", "rule"].contains(last.kind)
        } else {
            self.caretInline = false
        }
        if item.kind == "assistant", !item.blocks.isEmpty {
            self.isPureProseAssistant = item.blocks.allSatisfy { block in
                switch block.kind {
                case "paragraph", "heading", "list_item", "quote", "rule":
                    return block.artifactId == nil
                default:
                    return false
                }
            }
        } else {
            self.isPureProseAssistant = false
        }
    }

    var selectableBody: String {
        guard !item.blocks.isEmpty else { return item.text }
        return item.blocks.map { block in
            if !block.cells.isEmpty {
                return block.cells.enumerated().map { index, source in
                    let runs = block.cellRuns.indices.contains(index) ? block.cellRuns[index] : []
                    return runs.isEmpty ? source : runs.map(\.text).joined()
                }.joined(separator: " | ")
            }
            return block.runs.isEmpty ? block.text : block.runs.map(\.text).joined()
        }.joined(separator: "\n\n")
    }
}

/// Precomputed metadata for a folded group of agent steps.
struct PreparedStepGroup: @unchecked Sendable {
    let id: String
    let summary: String
    let items: [PreparedItem]
    let renderVersion: UInt64
    let icon: String
    let running: Bool
    let stopped: Bool
    let failed: Bool
    let groupImages: [ImageView]
    /// It has the turn's room above it.
    let startsTurn: Bool

    /// From what the group shows, so that a rebuild of the lines redraws only
    /// the groups that changed.
    static func version(id: String, summary: String, items: [PreparedItem]) -> UInt64 {
        var hasher = Hasher()
        hasher.combine(id)
        hasher.combine(summary)
        for item in items { hasher.combine(item.renderVersion) }
        return UInt64(bitPattern: Int64(hasher.finalize()))
    }

    init(id: String, summary: String, items: [PreparedItem], renderVersion: UInt64) {
        self.id = id
        self.summary = summary
        self.items = items
        self.renderVersion = renderVersion
        self.running = items.contains { $0.item.status == "running" || $0.item.status == "waiting" }
        self.stopped = items.contains { $0.item.status == "interrupted" }
        self.failed = items.contains { $0.item.status == "failed" || $0.item.badgeTone == "failed" }
        self.groupImages = items.first?.item.groupImages ?? []
        self.startsTurn = items.first.map { $0.item.startsTurn && $0.item.fold.isEmpty && !$0.marked } ?? false
        if items.contains(where: { $0.item.kind == "file_change" }) {
            self.icon = "pencil.line"
        } else if items.contains(where: { $0.item.icon == "command" }) {
            self.icon = "terminal"
        } else if items.contains(where: { ["read", "search", "list"].contains($0.item.icon) }) {
            self.icon = "doc.text.magnifyingglass"
        } else if items.contains(where: { $0.item.icon == "image" }) {
            self.icon = "photo"
        } else if items.contains(where: { ["web", "fetch"].contains($0.item.icon) }) {
            self.icon = "globe"
        } else if items.allSatisfy({ $0.item.kind == "reasoning" }) {
            self.icon = "brain"
        } else {
            self.icon = "wrench.and.screwdriver"
        }
    }
}

/// The line a finished turn's work folds under.
struct PreparedFold: @unchecked Sendable {
    let id: String
    let summary: String
    let startsTurn: Bool
    fileprivate let version: UInt64
    var open = false

    var renderVersion: UInt64 { version << 1 | (open ? 1 : 0) }
}

/// The day a row starts and the bot that speaks in it, above the row.
struct PreparedMark: @unchecked Sendable {
    let rowId: String
    let mark: RowMarkView
    let startsTurn: Bool
    /// The fold the row is under, unless the row is what the fold starts with.
    fileprivate let fold: String
    let renderVersion: UInt64

    var id: String { "mark-\(rowId)" }
}

/// What stands for a message no person typed.
struct PreparedAsked: @unchecked Sendable {
    let item: PreparedItem
    let mark: RowMarkView
    /// A line above has the turn's room.
    let marked: Bool
    var open = false

    var id: String { item.id }
    /// What `FoldState` knows it by.
    var key: String { "asked-\(item.id)" }
    var renderVersion: UInt64 { item.renderVersion << 1 | (open ? 1 : 0) }
}

/// The line that closes a turn, under its last row.
struct PreparedTurnEnd: @unchecked Sendable {
    let rowId: String
    let end: TurnEndView
    /// When the turn ran and for how long.
    let time: String
    /// The turn's reply, as Markdown, to copy.
    let reply: String
    /// The turn's rows, from the message that asked for it.
    let rows: ArraySlice<PreparedItem>
    fileprivate let version: UInt64
    /// Nothing comes after it: its buttons stay in view.
    var latest = false

    /// What was asked, quoted, and everything the agent answered, as Markdown.
    var markdown: String {
        rows.compactMap { row in
            let item = row.item
            switch item.kind {
            case .user: return item.text.split(separator: "\n", omittingEmptySubsequences: false).map { "> \($0)" }.joined(separator: "\n")
            case .assistant: return item.text
            default: return nil
            }
        }
        .filter { !$0.isEmpty }
        .joined(separator: "\n\n")
    }

    var id: String { "turn-end-\(rowId)" }
    var renderVersion: UInt64 { version << 1 | (latest ? 1 : 0) }
}

/// Which finished turns show their work.
struct FoldState: Equatable {
    /// The folds switched from how they start.
    var switched: Set<String> = []
    /// They start open: the person asked for it.
    var keepOpen = false

    func isOpen(_ id: String) -> Bool { switched.contains(id) != keepOpen }

    mutating func toggle(_ id: String) {
        if switched.remove(id) == nil { switched.insert(id) }
    }
}

/// A line of the transcript with precomputed render data: a standalone row, a
/// folded group of steps, or a line the core puts around a finished turn.
enum PreparedTranscriptLine: Identifiable, @unchecked Sendable {
    case item(PreparedItem)
    case group(PreparedStepGroup)
    case fold(PreparedFold)
    case turnEnd(PreparedTurnEnd)
    case mark(PreparedMark)
    case asked(PreparedAsked)

    var id: String {
        switch self {
        case .item(let prepared): return prepared.id
        case .group(let group): return "group-\(group.id)"
        case .fold(let fold): return fold.id
        case .turnEnd(let turn): return turn.id
        case .mark(let mark): return mark.id
        case .asked(let asked): return asked.id
        }
    }

    var renderVersion: UInt64 {
        switch self {
        case .item(let prepared): return prepared.renderVersion
        case .group(let group): return group.renderVersion
        case .fold(let fold): return fold.renderVersion
        case .turnEnd(let turn): return turn.renderVersion
        case .mark(let mark): return mark.renderVersion
        case .asked(let asked): return asked.renderVersion
        }
    }

    func contains(_ itemID: String) -> Bool {
        switch self {
        case .item(let prepared): return prepared.id == itemID
        case .group(let group): return "group-\(group.id)" == itemID || group.items.contains { $0.id == itemID }
        case .fold(let fold): return fold.id == itemID
        case .turnEnd(let turn): return turn.id == itemID
        case .mark(let mark): return mark.id == itemID
        case .asked(let asked): return asked.id == itemID
        }
    }

    var firstItemId: String? {
        switch self {
        case .item(let prepared): return prepared.id
        case .group(let group): return group.items.first?.id
        case .asked(let asked): return asked.id
        case .fold, .turnEnd, .mark: return nil
        }
    }

    /// The fold the line is under (empty: none).
    private var foldId: String {
        switch self {
        case .item(let prepared): return prepared.item.fold
        case .group(let group): return group.items.first?.item.fold ?? ""
        case .mark(let mark): return mark.fold
        case .asked(let asked): return asked.item.item.fold
        case .fold, .turnEnd: return ""
        }
    }

    /// The lines there are to see: all but those in a closed fold. The fold that
    /// holds `revealing` (a search match) opens for it.
    static func shown(_ all: [PreparedTranscriptLine], folds: FoldState, revealing: String? = nil) -> [PreparedTranscriptLine] {
        var out: [PreparedTranscriptLine] = []
        out.reserveCapacity(all.count)
        let revealed = revealing.flatMap { id in all.first { !$0.foldId.isEmpty && $0.contains(id) }?.foldId }
        // Work without a line over it (its start isn't loaded) isn't folded.
        var closed: String?
        for line in all {
            if case .fold(var fold) = line {
                fold.open = folds.isOpen(fold.id) || fold.id == revealed
                closed = fold.open ? nil : fold.id
                out.append(.fold(fold))
            } else if closed == nil || line.foldId != closed {
                if case .asked(var asked) = line {
                    asked.open = folds.switched.contains(asked.key) || asked.id == revealing
                    out.append(.asked(asked))
                } else {
                    out.append(line)
                }
            }
        }
        if case .turnEnd(var turn)? = out.last {
            turn.latest = true
            out[out.count - 1] = .turnEnd(turn)
        }
        return out
    }

    static func lines(_ items: [PreparedItem]) -> ([PreparedTranscriptLine], [String: Int]) {
        var out: [PreparedTranscriptLine] = []
        var itemToLine: [String: Int] = [:]
        itemToLine.reserveCapacity(items.count)
        func closeTurn(_ at: Int) {
            let last = items[at]
            guard let end = last.item.turnEnd else { return }
            // The reply is the turn's last row, or close above it.
            let reply = end.replyId.isEmpty ? nil : items[...at].last { $0.id == end.replyId }
            out.append(.turnEnd(PreparedTurnEnd(
                rowId: last.id,
                end: end,
                time: TurnTime.text(started: end.startedMs, duration: end.durationMs),
                reply: reply?.item.text ?? "",
                rows: items[(items[...at].lastIndex { $0.item.kind == "user" } ?? at)...at],
                version: last.renderVersion
            )))
        }
        var i = 0
        while i < items.count {
            let row = items[i].item
            var marked = false
            if let mark = row.mark, !mark.dayLabel.isEmpty || mark.botSpeaks {
                marked = true
                out.append(.mark(PreparedMark(
                    rowId: row.id, mark: mark, startsTurn: row.startsTurn,
                    fold: row.foldSummary.isEmpty ? row.fold : "", renderVersion: items[i].renderVersion
                )))
            }
            if !row.foldSummary.isEmpty {
                out.append(.fold(PreparedFold(id: row.fold, summary: row.foldSummary, startsTurn: row.startsTurn && !marked, version: items[i].renderVersion)))
            }
            if let mark = row.mark, !mark.originKind.isEmpty {
                itemToLine[row.id] = out.count
                out.append(.asked(PreparedAsked(item: items[i], mark: mark, marked: marked || !row.fold.isEmpty)))
                closeTurn(i)
                i += 1
                continue
            }
            let groupId = row.group
            let lineIndex = out.count
            if groupId.isEmpty {
                itemToLine[items[i].id] = lineIndex
                out.append(.item(items[i]))
                closeTurn(i)
                i += 1
                continue
            }
            var members: [PreparedItem] = []
            while i < items.count, items[i].item.group == groupId {
                itemToLine[items[i].id] = lineIndex
                members.append(items[i])
                i += 1
            }
            let summary = members.first?.item.groupSummary ?? ""
            let group = PreparedStepGroup(id: groupId, summary: summary, items: members, renderVersion: PreparedStepGroup.version(id: groupId, summary: summary, items: members))
            out.append(.group(group))
            closeTurn(i - 1)
        }
        return (out, itemToLine)
    }
}

extension ItemView {
    /// Whether this version of a row changes which lines there are, and not only
    /// what its own line shows.
    func changesLines(from old: ItemView) -> Bool {
        group != old.group || groupSummary != old.groupSummary || fold != old.fold
            || foldSummary != old.foldSummary || turnEnd != old.turnEnd || mark != old.mark
    }
}
