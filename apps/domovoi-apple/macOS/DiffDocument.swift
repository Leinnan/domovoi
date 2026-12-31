import App
import AppKit

/// Color palette for diffs, tuned for high legibility in both light and dark
/// appearances (matching `gitrs-mac` contrast hierarchy).
enum DiffPalette {
    static func baseBackground(dark: Bool) -> NSColor {
        dark ? NSColor.textBackgroundColor : NSColor.textBackgroundColor
    }

    static func gutterBackground(dark: Bool) -> NSColor {
        NSColor.controlBackgroundColor.blended(withFraction: dark ? 0.25 : 0.15, of: baseBackground(dark: dark))
            ?? baseBackground(dark: dark)
    }

    static func addRow(dark: Bool) -> NSColor {
        NSColor.systemGreen.withAlphaComponent(dark ? 0.13 : 0.10)
    }

    static func delRow(dark: Bool) -> NSColor {
        NSColor.systemRed.withAlphaComponent(dark ? 0.13 : 0.10)
    }

    static func addGutter(dark: Bool) -> NSColor {
        NSColor.systemGreen.withAlphaComponent(dark ? 0.24 : 0.20)
    }

    static func delGutter(dark: Bool) -> NSColor {
        NSColor.systemRed.withAlphaComponent(dark ? 0.24 : 0.20)
    }

    static func ctxGutter(dark: Bool) -> NSColor {
        NSColor.labelColor.withAlphaComponent(dark ? 0.035 : 0.03)
    }

    static func addWord(dark: Bool) -> NSColor {
        NSColor.systemGreen.withAlphaComponent(dark ? 0.34 : 0.28)
    }

    static func delWord(dark: Bool) -> NSColor {
        NSColor.systemRed.withAlphaComponent(dark ? 0.34 : 0.28)
    }

    static func hunkRow(dark: Bool) -> NSColor {
        NSColor.controlAccentColor.withAlphaComponent(dark ? 0.12 : 0.08)
    }

    static func fillerRow(dark: Bool) -> NSColor {
        NSColor.labelColor.withAlphaComponent(dark ? 0.05 : 0.04)
    }

    static let lineNumber: NSColor = .secondaryLabelColor
    static let addMarker: NSColor = .systemGreen
    static let delMarker: NSColor = .systemRed
    static let hunkText: NSColor = .secondaryLabelColor
    static let separator: NSColor = .separatorColor

    static func syntax(_ kind: SyntaxKind) -> NSColor? {
        switch kind {
        case .plain: nil
        case .comment: .secondaryLabelColor
        case .string: .systemOrange
        case .keyword: .systemPink
        case .number: .systemBlue
        case .type: .systemTeal
        case .function: .systemIndigo
        }
    }
}

struct DiffRowMeta {
    let kind: DiffLineKind?
    let isHunk: Bool
    let isFiller: Bool
    let hunkIndex: Int
    let oldLine: UInt32?
    let newLine: UInt32?
    let utf16Start: Int
    let utf16Length: Int
    let source: DiffLineView?
    let hunkHeader: String?
}

final class DiffDocument {
    let attributed: NSAttributedString
    let rows: [DiffRowMeta]
    let hunkRowIndices: [Int]
    let maxLineNumber: UInt32
    let totalLines: Int
    let displayedLines: Int
    let truncatedForDisplay: Bool
    let font: NSFont
    let hunkFont: NSFont
    let gutterFont: NSFont
    let baseLineHeight: CGFloat
    let hunkLineHeight: CGFloat
    let glyphWidth: CGFloat
    let isDark: Bool
    let fontSize: CGFloat
    let estimatedMaxCodeWidth: CGFloat

    init(
        attributed: NSAttributedString,
        rows: [DiffRowMeta],
        hunkRowIndices: [Int],
        maxLineNumber: UInt32,
        totalLines: Int,
        displayedLines: Int,
        truncatedForDisplay: Bool,
        font: NSFont,
        hunkFont: NSFont,
        gutterFont: NSFont,
        baseLineHeight: CGFloat,
        hunkLineHeight: CGFloat,
        glyphWidth: CGFloat,
        isDark: Bool,
        fontSize: CGFloat,
        estimatedMaxCodeWidth: CGFloat
    ) {
        self.attributed = attributed
        self.rows = rows
        self.hunkRowIndices = hunkRowIndices
        self.maxLineNumber = maxLineNumber
        self.totalLines = totalLines
        self.displayedLines = displayedLines
        self.truncatedForDisplay = truncatedForDisplay
        self.font = font
        self.hunkFont = hunkFont
        self.gutterFont = gutterFont
        self.baseLineHeight = baseLineHeight
        self.hunkLineHeight = hunkLineHeight
        self.glyphWidth = glyphWidth
        self.isDark = isDark
        self.fontSize = fontSize
        self.estimatedMaxCodeWidth = estimatedMaxCodeWidth
    }
}

enum DiffDocumentBuilder {
    /// Soft line cap before offering "Show all lines" so giant patches don't stall layout.
    static let defaultDisplayLimit = 5_000

    /// Fast cache key that avoids full deep equality comparisons over every line on SwiftUI updates.
    static func fingerprint(
        file: DiffFileView,
        fontSize: CGFloat,
        isDark: Bool,
        mode: String,
        displayLimit: Int?
    ) -> String {
        var h: UInt64 = 0xcbf2_9ce4_8422_2325
        func mix(_ value: UInt64) {
            h ^= value
            h = h &* 0x0000_0100_0000_01b3
        }
        func mixString(_ s: String) {
            mix(UInt64(s.utf8.count))
            for b in s.utf8.prefix(64) { mix(UInt64(b)) }
            if s.utf8.count > 64 {
                for b in s.utf8.suffix(32) { mix(UInt64(b)) }
            }
        }
        mixString(file.path)
        mixString(file.oldPath ?? "")
        mix(UInt64(file.additions))
        mix(UInt64(file.deletions))
        mix(UInt64(file.hunks.count))
        var lineTotal = 0
        for hunk in file.hunks {
            lineTotal += hunk.lines.count
            mixString(hunk.header)
            if let first = hunk.lines.first {
                mixString(first.text)
                mix(UInt64(first.syntax.count))
                mix(UInt64(first.words.count))
            }
            if hunk.lines.count > 1, let last = hunk.lines.last {
                mixString(last.text)
                mix(UInt64(last.syntax.count))
                mix(UInt64(last.words.count))
            }
            if hunk.lines.count > 2 {
                let mid = hunk.lines[hunk.lines.count / 2]
                mixString(mid.text)
                mix(UInt64(mid.syntax.count))
                mix(UInt64(mid.words.count))
            }
        }
        mix(UInt64(lineTotal))
        mix(UInt64(Int(fontSize * 10)))
        mix(isDark ? 1 : 0)
        mix(UInt64(displayLimit ?? 0))
        mixString(mode)
        return "\(file.path)|\(mode)|\(lineTotal)|\(String(h, radix: 16))"
    }

    static func buildUnified(
        file: DiffFileView,
        fontSize: CGFloat,
        isDark: Bool,
        displayLimit: Int? = defaultDisplayLimit
    ) -> DiffDocument {
        let key = fingerprint(file: file, fontSize: fontSize, isDark: isDark, mode: "u", displayLimit: displayLimit)
        if let hit = DiffDocumentCache.shared.object(forKey: key as NSString) {
            return hit
        }
        let entries = flattenUnified(file: file)
        let doc = assemble(entries: entries, fontSize: fontSize, isDark: isDark, displayLimit: displayLimit)
        DiffDocumentCache.shared.setObject(doc, forKey: key as NSString, cost: max(doc.attributed.length, 1))
        return doc
    }

    static func buildSplit(
        file: DiffFileView,
        fontSize: CGFloat,
        isDark: Bool,
        displayLimit: Int? = defaultDisplayLimit,
        extraSpacingOld: [Int: CGFloat] = [:],
        extraSpacingNew: [Int: CGFloat] = [:]
    ) -> (old: DiffDocument, new: DiffDocument) {
        let hasExtra = !extraSpacingOld.isEmpty || !extraSpacingNew.isEmpty
        let oldKey = fingerprint(file: file, fontSize: fontSize, isDark: isDark, mode: "so", displayLimit: displayLimit)
        let newKey = fingerprint(file: file, fontSize: fontSize, isDark: isDark, mode: "sn", displayLimit: displayLimit)
        if !hasExtra,
           let cachedOld = DiffDocumentCache.shared.object(forKey: oldKey as NSString),
           let cachedNew = DiffDocumentCache.shared.object(forKey: newKey as NSString) {
            return (cachedOld, cachedNew)
        }
        let (oldEntries, newEntries) = flattenSplit(file: file)
        let oldDoc = assemble(
            entries: oldEntries,
            fontSize: fontSize,
            isDark: isDark,
            displayLimit: displayLimit,
            extraSpacing: extraSpacingOld
        )
        let newDoc = assemble(
            entries: newEntries,
            fontSize: fontSize,
            isDark: isDark,
            displayLimit: displayLimit,
            extraSpacing: extraSpacingNew
        )
        if !hasExtra {
            DiffDocumentCache.shared.setObject(oldDoc, forKey: oldKey as NSString, cost: max(oldDoc.attributed.length, 1))
            DiffDocumentCache.shared.setObject(newDoc, forKey: newKey as NSString, cost: max(newDoc.attributed.length, 1))
        }
        return (oldDoc, newDoc)
    }

    /// Pairs deleted and added lines between context lines, matching `gitrs-mac`.
    static func alignSplitLines(_ lines: [DiffLineView]) -> [(Int?, Int?)] {
        var out: [(Int?, Int?)] = []
        var start = 0
        while start < lines.count {
            var end = start
            while end < lines.count, lines[end].kind != .ctx && lines[end].kind != .note {
                end += 1
            }
            let changed = start..<end
            let dels = changed.prefix { lines[$0].kind == .del }
            let adds = changed.dropFirst(dels.count)
            let pairCount = max(dels.count, adds.count)
            for i in 0..<pairCount {
                let left = i < dels.count ? dels[dels.startIndex + i] : nil
                let right = i < adds.count ? adds[adds.startIndex + i] : nil
                out.append((left, right))
            }
            if end < lines.count {
                out.append((end, end))
                end += 1
            }
            start = end
        }
        return out
    }

    private enum FlatEntry {
        case hunk(index: Int, header: String)
        case line(hunkIndex: Int, line: DiffLineView)
        case filler(hunkIndex: Int)
    }

    private static func flattenUnified(file: DiffFileView) -> [FlatEntry] {
        var entries: [FlatEntry] = []
        let totalHint = file.hunks.reduce(0) { $0 + $1.lines.count + 1 }
        entries.reserveCapacity(totalHint)
        for (h, hunk) in file.hunks.enumerated() {
            if !hunk.header.isEmpty {
                entries.append(.hunk(index: h, header: hunk.header))
            }
            for line in hunk.lines {
                entries.append(.line(hunkIndex: h, line: line))
            }
        }
        return entries
    }

    private static func flattenSplit(file: DiffFileView) -> ([FlatEntry], [FlatEntry]) {
        var left: [FlatEntry] = []
        var right: [FlatEntry] = []
        let totalHint = file.hunks.reduce(0) { $0 + $1.lines.count + 1 }
        left.reserveCapacity(totalHint)
        right.reserveCapacity(totalHint)
        for (h, hunk) in file.hunks.enumerated() {
            if !hunk.header.isEmpty {
                left.append(.hunk(index: h, header: hunk.header))
                right.append(.hunk(index: h, header: hunk.header))
            }
            for (oldIdx, newIdx) in alignSplitLines(hunk.lines) {
                left.append(oldIdx.map { .line(hunkIndex: h, line: hunk.lines[$0]) } ?? .filler(hunkIndex: h))
                right.append(newIdx.map { .line(hunkIndex: h, line: hunk.lines[$0]) } ?? .filler(hunkIndex: h))
            }
        }
        return (left, right)
    }

    private static func assemble(
        entries: [FlatEntry],
        fontSize: CGFloat,
        isDark: Bool,
        displayLimit: Int?,
        extraSpacing: [Int: CGFloat] = [:]
    ) -> DiffDocument {
        let font = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let hunkFont = NSFont.monospacedSystemFont(ofSize: max(fontSize - 1, 10), weight: .regular)
        let italicFont = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask)
        let gutterFont = NSFont.monospacedDigitSystemFont(ofSize: max(fontSize - 1, 9.5), weight: .regular)
        let glyphWidth = ("0" as NSString).size(withAttributes: [.font: font]).width
        let baseLineHeight = ceil(font.ascender - font.descender + font.leading + 4)
        let hunkLineHeight = max(baseLineHeight, ceil(hunkFont.ascender - hunkFont.descender + hunkFont.leading + 8))

        let tabInterval = max(glyphWidth * 4, 16)
        func makeParagraphStyle(minHeight: CGFloat, maxHeight: CGFloat? = nil, spacingAfter: CGFloat = 0) -> NSMutableParagraphStyle {
            let p = NSMutableParagraphStyle()
            p.minimumLineHeight = minHeight
            if let maxHeight { p.maximumLineHeight = maxHeight }
            p.paragraphSpacing = spacingAfter
            p.defaultTabInterval = tabInterval
            p.tabStops = (1...16).map { NSTextTab(textAlignment: .left, location: CGFloat($0) * tabInterval) }
            p.lineBreakMode = .byWordWrapping
            return p
        }

        let codePara = makeParagraphStyle(minHeight: baseLineHeight)
        let hunkPara = makeParagraphStyle(minHeight: hunkLineHeight, maxHeight: hunkLineHeight)

        let totalLines = entries.count
        let limit = displayLimit.map { max($0, 1) } ?? totalLines
        let truncated = totalLines > limit
        let shown = truncated ? Array(entries.prefix(limit)) : entries

        // Single mutable string buffer + batched attribute passes (avoids per-line NSAttributedString allocations).
        let rawString = NSMutableString()
        var rows: [DiffRowMeta] = []
        rows.reserveCapacity(shown.count)
        var hunkRowIndices: [Int] = []
        var maxLineNum: UInt32 = 1
        var maxCols = 0

        struct PendingSpanRange {
            let range: NSRange
            let isHunk: Bool
            let isNote: Bool
            let syntax: [DiffSyntaxSpan]
            let words: [DiffWordSpan]
            let kind: DiffLineKind
            let rawText: String
            let rowIndex: Int
        }
        var pending: [PendingSpanRange] = []
        pending.reserveCapacity(shown.count)

        for (idx, entry) in shown.enumerated() {
            let start = rawString.length
            let displayText: String
            let meta: DiffRowMeta
            switch entry {
            case let .hunk(hIdx, header):
                displayText = normalizeSingleLine(header)
                hunkRowIndices.append(idx)
                rawString.append(displayText)
                let len = rawString.length - start
                if idx + 1 < shown.count { rawString.append("\n") }
                meta = DiffRowMeta(
                    kind: nil, isHunk: true, isFiller: false, hunkIndex: hIdx,
                    oldLine: nil, newLine: nil, utf16Start: start, utf16Length: len,
                    source: nil, hunkHeader: displayText
                )
                pending.append(PendingSpanRange(
                    range: NSRange(location: start, length: len),
                    isHunk: true, isNote: false, syntax: [], words: [], kind: .ctx,
                    rawText: displayText, rowIndex: idx
                ))
            case let .filler(hIdx):
                rawString.append("")
                let len = 0
                if idx + 1 < shown.count { rawString.append("\n") }
                meta = DiffRowMeta(
                    kind: nil, isHunk: false, isFiller: true, hunkIndex: hIdx,
                    oldLine: nil, newLine: nil, utf16Start: start, utf16Length: len,
                    source: nil, hunkHeader: nil
                )
                pending.append(PendingSpanRange(
                    range: NSRange(location: start, length: len),
                    isHunk: false, isNote: false, syntax: [], words: [], kind: .ctx,
                    rawText: "", rowIndex: idx
                ))
            case let .line(hIdx, line):
                if let n = line.oldLine, n > maxLineNum { maxLineNum = n }
                if let n = line.newLine, n > maxLineNum { maxLineNum = n }
                displayText = normalizeSingleLine(line.text)
                let cols = columnCount(displayText)
                if cols > maxCols { maxCols = cols }
                rawString.append(displayText)
                let len = rawString.length - start
                if idx + 1 < shown.count { rawString.append("\n") }
                meta = DiffRowMeta(
                    kind: line.kind, isHunk: false, isFiller: false, hunkIndex: hIdx,
                    oldLine: line.oldLine, newLine: line.newLine, utf16Start: start, utf16Length: len,
                    source: line, hunkHeader: nil
                )
                pending.append(PendingSpanRange(
                    range: NSRange(location: start, length: len),
                    isHunk: false, isNote: line.kind == .note,
                    syntax: line.syntax, words: line.words, kind: line.kind,
                    rawText: displayText, rowIndex: idx
                ))
            }
            rows.append(meta)
        }

        let attributed = NSMutableAttributedString(
            string: rawString as String,
            attributes: [
                .font: font,
                .foregroundColor: NSColor.labelColor,
                .paragraphStyle: codePara,
            ]
        )
        attributed.beginEditing()
        let addWordColor = DiffPalette.addWord(dark: isDark)
        let delWordColor = DiffPalette.delWord(dark: isDark)

        for item in pending {
            let fullRange: NSRange
            if item.rowIndex + 1 < shown.count {
                fullRange = NSRange(location: item.range.location, length: item.range.length + 1)
            } else {
                fullRange = item.range
            }
            let extra = extraSpacing[item.rowIndex] ?? 0
            if item.isHunk {
                if fullRange.length > 0 {
                    attributed.addAttributes([
                        .font: hunkFont,
                        .foregroundColor: DiffPalette.hunkText,
                        .paragraphStyle: extra > 0
                            ? makeParagraphStyle(minHeight: hunkLineHeight, maxHeight: hunkLineHeight, spacingAfter: extra)
                            : hunkPara,
                    ], range: fullRange)
                }
                continue
            }
            if extra > 0 && fullRange.length > 0 {
                attributed.addAttribute(
                    .paragraphStyle,
                    value: makeParagraphStyle(minHeight: baseLineHeight, spacingAfter: extra),
                    range: fullRange
                )
            }
            if item.isNote {
                if item.range.length > 0 {
                    attributed.addAttribute(.foregroundColor, value: NSColor.secondaryLabelColor, range: item.range)
                }
                continue
            }
            // Linear UTF-8 byte -> UTF-16 offset mapping for syntax and word spans.
            if !item.syntax.isEmpty && !item.rawText.isEmpty {
                let mapper = UTF8ToUTF16Mapper(item.rawText)
                for span in item.syntax {
                    guard let color = DiffPalette.syntax(span.kind),
                          let local = mapper.nsRange(utf8Start: Int(span.start), utf8End: Int(span.end)),
                          local.length > 0 else { continue }
                    let r = NSRange(location: item.range.location + local.location, length: local.length)
                    attributed.addAttribute(.foregroundColor, value: color, range: r)
                    if span.kind == .comment {
                        attributed.addAttribute(.font, value: italicFont, range: r)
                    }
                }
            }
            if !item.words.isEmpty && !item.rawText.isEmpty && (item.kind == .add || item.kind == .del) {
                let wordBg = item.kind == .add ? addWordColor : delWordColor
                let mapper = UTF8ToUTF16Mapper(item.rawText)
                for span in item.words {
                    guard let local = mapper.nsRange(utf8Start: Int(span.start), utf8End: Int(span.end)),
                          local.length > 0 else { continue }
                    let r = NSRange(location: item.range.location + local.location, length: local.length)
                    attributed.addAttribute(.backgroundColor, value: wordBg, range: r)
                }
            }
        }
        attributed.endEditing()

        let estimatedMaxCodeWidth = CGFloat(maxCols) * glyphWidth + 24
        return DiffDocument(
            attributed: attributed,
            rows: rows,
            hunkRowIndices: hunkRowIndices,
            maxLineNumber: maxLineNum,
            totalLines: totalLines,
            displayedLines: shown.count,
            truncatedForDisplay: truncated,
            font: font,
            hunkFont: hunkFont,
            gutterFont: gutterFont,
            baseLineHeight: baseLineHeight,
            hunkLineHeight: hunkLineHeight,
            glyphWidth: glyphWidth,
            isDark: isDark,
            fontSize: fontSize,
            estimatedMaxCodeWidth: estimatedMaxCodeWidth
        )
    }

    /// Strips CR and replaces Unicode line/paragraph separators so one `DiffLineView`
    /// always maps to strictly one TextKit paragraph.
    private static func normalizeSingleLine(_ raw: String) -> String {
        guard raw.contains(where: { $0 == "\r" || $0 == "\n" || $0 == "\u{2028}" || $0 == "\u{2029}" }) else {
            return raw
        }
        var out = ""
        out.reserveCapacity(raw.utf8.count)
        for ch in raw {
            switch ch {
            case "\r": continue
            case "\n", "\u{2028}", "\u{2029}": out.append(" ")
            default: out.append(ch)
            }
        }
        return out
    }

    private static func columnCount(_ text: String) -> Int {
        var cols = 0
        for ch in text {
            cols += ch == "\t" ? 4 : 1
        }
        return cols
    }
}

/// Maps UTF-8 byte offsets within a single line to UTF-16 `NSRange`s in O(line length).
private struct UTF8ToUTF16Mapper {
    private let utf8Offsets: [Int]
    private let utf16Offsets: [Int]
    private let totalUtf8: Int
    private let totalUtf16: Int

    init(_ string: String) {
        var u8: [Int] = [0]
        var u16: [Int] = [0]
        u8.reserveCapacity(string.utf8.count + 1)
        u16.reserveCapacity(string.utf8.count + 1)
        var b = 0
        var w = 0
        for scalar in string.unicodeScalars {
            b += scalar.utf8.count
            w += scalar.utf16.count
            u8.append(b)
            u16.append(w)
        }
        self.utf8Offsets = u8
        self.utf16Offsets = u16
        self.totalUtf8 = b
        self.totalUtf16 = w
    }

    func nsRange(utf8Start: Int, utf8End: Int) -> NSRange? {
        let s = max(0, min(utf8Start, totalUtf8))
        let e = max(s, min(utf8End, totalUtf8))
        guard s < e else { return nil }
        let ls = utf16Offset(forUtf8: s)
        let le = utf16Offset(forUtf8: e)
        return ls < le ? NSRange(location: ls, length: le - ls) : nil
    }

    private func utf16Offset(forUtf8 target: Int) -> Int {
        // Fast path for pure ASCII lines where UTF-8 offset == UTF-16 offset.
        if totalUtf8 == totalUtf16 { return target }
        var lo = 0
        var hi = utf8Offsets.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let val = utf8Offsets[mid]
            if val == target { return utf16Offsets[mid] }
            if val < target { lo = mid + 1 } else { hi = mid - 1 }
        }
        let clamped = max(0, min(hi, utf16Offsets.count - 1))
        return utf16Offsets[clamped]
    }
}

private final class DiffDocumentCache {
    static let shared: NSCache<NSString, DiffDocument> = {
        let c = NSCache<NSString, DiffDocument>()
        c.countLimit = 96
        c.totalCostLimit = 64 * 1024 * 1024
        return c
    }()
}
