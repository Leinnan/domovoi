@preconcurrency import App
import Foundation
import SwiftUI

/// Fast, thread-safe markdown run styling usable off the main thread.
func styledMarkdown(_ runs: [MarkdownRun], fallback: String) -> AttributedString {
    guard !runs.isEmpty else { return AttributedString(fallback) }
    return runs.reduce(into: AttributedString()) { text, run in
        var part = AttributedString(run.text)
        var intent: InlinePresentationIntent = []
        if run.bold { intent.insert(.stronglyEmphasized) }
        if run.italic { intent.insert(.emphasized) }
        if run.strike { intent.insert(.strikethrough) }
        if run.code { intent.insert(.code) }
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

    static func duration(_ ms: Int64) -> String {
        let s = Int(ms / 1000)
        if s < 60 { return "\(s) s" }
        if s < 3600 { return "\(s / 60) min \(s % 60) s" }
        return "\(s / 3600) h \(s % 3600 / 60) min"
    }

    static func footer(started: Int64, duration ms: Int64) -> String {
        let date = Date(timeIntervalSince1970: Double(started) / 1000)
        lock.lock()
        let time: String
        if Calendar.current.isDateInToday(date) {
            time = todayFormatter.string(from: date)
        } else {
            time = otherDayFormatter.string(from: date)
        }
        lock.unlock()
        return "\(time) · \(duration(ms))"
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
    let turnFooter: String?
    /// True when an assistant message consists solely of simple prose/heading/list/quote blocks
    /// (no code blocks, tables, diagrams, or artifacts), eligible for fast AppKit text rendering.
    let isPureProseAssistant: Bool
    #if os(macOS)
    let macTextCache = MacTextMeasureCache()
    #endif

    var id: String { item.id }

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
        if item.runDurationMs > 0, item.group.isEmpty {
            self.turnFooter = TurnTime.footer(started: item.runStartedMs, duration: item.runDurationMs)
        } else {
            self.turnFooter = nil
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
    let turnFooter: String?
    let groupImages: [ImageView]

    init(id: String, summary: String, items: [PreparedItem], renderVersion: UInt64) {
        self.id = id
        self.summary = summary
        self.items = items
        self.renderVersion = renderVersion
        self.running = items.contains { $0.item.status == "running" || $0.item.status == "waiting" }
        self.stopped = items.contains { $0.item.status == "interrupted" }
        self.failed = items.contains { $0.item.status == "failed" || $0.item.badgeTone == "failed" }
        self.groupImages = items.first?.item.groupImages ?? []
        if let last = items.last?.item, last.runDurationMs > 0 {
            self.turnFooter = TurnTime.footer(started: last.runStartedMs, duration: last.runDurationMs)
        } else {
            self.turnFooter = nil
        }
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

/// A line of the transcript with precomputed render data: either a standalone row
/// or a folded turn step group.
enum PreparedTranscriptLine: Identifiable, @unchecked Sendable {
    case item(PreparedItem)
    case group(PreparedStepGroup)

    var id: String {
        switch self {
        case .item(let prepared): return prepared.id
        case .group(let group): return "group-\(group.id)"
        }
    }

    var renderVersion: UInt64 {
        switch self {
        case .item(let prepared): return prepared.renderVersion
        case .group(let group): return group.renderVersion
        }
    }

    func contains(_ itemID: String) -> Bool {
        switch self {
        case .item(let prepared): return prepared.id == itemID
        case .group(let group): return "group-\(group.id)" == itemID || group.items.contains { $0.id == itemID }
        }
    }

    var firstItemId: String? {
        switch self {
        case .item(let prepared): return prepared.id
        case .group(let group): return group.items.first?.id
        }
    }

    static func lines(_ items: [PreparedItem], nextVersion: () -> UInt64) -> ([PreparedTranscriptLine], [String: Int]) {
        var out: [PreparedTranscriptLine] = []
        var itemToLine: [String: Int] = [:]
        itemToLine.reserveCapacity(items.count)
        var i = 0
        while i < items.count {
            let groupId = items[i].item.group
            let lineIndex = out.count
            if groupId.isEmpty {
                itemToLine[items[i].id] = lineIndex
                out.append(.item(items[i]))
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
            let group = PreparedStepGroup(id: groupId, summary: summary, items: members, renderVersion: nextVersion())
            out.append(.group(group))
        }
        return (out, itemToLine)
    }
}
