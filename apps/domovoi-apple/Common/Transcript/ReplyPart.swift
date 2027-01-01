import CoreGraphics
@preconcurrency import App
import Foundation

/// A reply drawn as several rows: each run of its text, and each code block,
/// table or rule. A reply being written changes only its last row, and a block
/// that arrives in it is a new row, not another way to draw the whole reply.
struct ReplyPart: Identifiable, @unchecked Sendable {
    let prepared: PreparedItem
    /// Positions in `prepared.segments`.
    let segments: Range<Int>
    /// Paragraphs, headings, list items and quotes: one selection spans them.
    let isText: Bool
    let isFirst: Bool
    let isLast: Bool
    /// Room above the row besides the list's own: between the blocks of one
    /// reply as `Prose` has it, and a turn's room over its first row.
    let lead: CGFloat
    /// Changes when what the row draws does. Blocks that stay keep theirs
    /// while the reply is written.
    let token: UInt64

    /// By the first block, which a reply keeps as it grows.
    var id: String { "\(prepared.id)#\(prepared.segments[segments.lowerBound].id)" }

    /// The blocks of a text part.
    var blocks: ArraySlice<MarkdownBlock> {
        let first = prepared.segments[segments.lowerBound].id
        return prepared.item.blocks[first..<first + segments.count]
    }

    /// The caret goes after this part's text.
    var caret: Bool { isLast && prepared.item.streaming }

    private static let textKinds: Set<String> = ["paragraph", "heading", "list_item", "quote"]

    private static func isText(_ segment: PreparedMarkdownSegment) -> Bool {
        guard case .block(_, let block) = segment else { return false }
        return textKinds.contains(block.block.kind) && block.block.artifactId == nil
    }

    /// Nil for a row drawn whole: not a reply, nothing in it yet, or one the
    /// find bar counts in.
    static func split(_ prepared: PreparedItem, rowGap: CGFloat = ChatMetrics.rowGap) -> [ReplyPart]? {
        let item = prepared.item
        let segments = prepared.segments
        guard item.kind == "assistant", item.findMatches == 0, !segments.isEmpty else { return nil }
        var parts: [ReplyPart] = []
        var start = 0
        while start < segments.count {
            var end = start + 1
            let text = isText(segments[start])
            if text {
                while end < segments.count, isText(segments[end]) { end += 1 }
            }
            let isFirst = start == 0
            let isLast = end == segments.count
            var lead = prepared.turnLead
            if !isFirst {
                let above = segments[start - 1]
                var gap = Prose.gap(after: above.kind, before: segments[start].kind)
                // Text has its line spacing under its last line too.
                if isText(above) { gap += Prose.lineSpacing }
                lead = max(0, gap - rowGap)
            }
            var hasher = Hasher()
            hasher.combine(text)
            hasher.combine(lead)
            hasher.combine(isLast && item.streaming)
            hasher.combine(item.canForkHere)
            for segment in segments[start..<end] {
                switch segment {
                case .block(let index, let block):
                    hasher.combine(index)
                    hasher.combine(block.cacheKey)
                case .table(let index, let rows, _):
                    // A table is prepared again with its reply, so by what it says.
                    hasher.combine(index)
                    for row in rows {
                        for cell in row.cells { hasher.combine(cell.attributedText) }
                    }
                }
            }
            parts.append(ReplyPart(
                prepared: prepared, segments: start..<end, isText: text,
                isFirst: isFirst, isLast: isLast, lead: lead,
                token: UInt64(bitPattern: Int64(hasher.finalize()))
            ))
            start = end
        }
        return parts
    }
}
