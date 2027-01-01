import App
import SwiftUI
#if os(iOS)
import UIKit
#endif

// MARK: - Diffs

/// One file's diff. Long lines scroll sideways rather than widening what holds
/// it; give it the width, not a scroll view around it (the Mac's view has its
/// own, and inside another it doesn't know how wide to be).
struct DiffFileBody: View {
    let file: DiffFileView
    /// "Ask About This Line" on a line's long press / context menu.
    var onLine: ((DiffLineView) -> Void)?
    var wraps: Bool = false
    var onFetchLfs: (() -> Void)? = nil
    var onOpenInFiles: (() -> Void)? = nil
    #if os(macOS)
    var maxHeight: CGFloat? = 600
    var compactSingleGutter: Bool = true
    var showStickyHunk: Bool = true
    var findTrigger: Int = 0
    var jumpHunkTrigger: (id: Int, delta: Int) = (0, 0)
    var showAllLines: Bool = false
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onExpandContext: (() -> Void)? = nil
    var canExpandContext: Bool = false
    #endif

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            if let images = file.images {
                DiffImagePreview(
                    path: file.path,
                    change: file.change,
                    images: images,
                    showCompareModes: false,
                    maxImageHeight: 280,
                    onFetchLfs: onFetchLfs,
                    onOpenInFiles: onOpenInFiles
                )
                if !file.hunks.isEmpty {
                    Divider()
                }
            }
            if !file.hunks.isEmpty {
                NativeDiffView(
                    file: file,
                    maxHeight: maxHeight,
                    wraps: wraps,
                    compactSingleGutter: compactSingleGutter,
                    showStickyHunk: showStickyHunk,
                    findTrigger: findTrigger,
                    jumpHunkTrigger: jumpHunkTrigger,
                    showAllLines: showAllLines,
                    onAskLine: onLine,
                    onAskSelection: onAskSelection,
                    onExpandContext: onExpandContext,
                    canExpandContext: canExpandContext
                )
            }
        }
        #else
        VStack(alignment: .leading, spacing: 0) {
            if let images = file.images {
                DiffImagePreview(
                    path: file.path,
                    change: file.change,
                    images: images,
                    showCompareModes: false,
                    maxImageHeight: 260,
                    onFetchLfs: onFetchLfs,
                    onOpenInFiles: onOpenInFiles
                )
                if !file.hunks.isEmpty {
                    Divider()
                }
            }
            if !file.hunks.isEmpty {
                if wraps {
                    lines
                } else {
                    ScrollView(.horizontal) {
                        lines.fixedSize(horizontal: true, vertical: false)
                    }
                    .defaultScrollAnchor(.leading)
                }
            }
        }
        #endif
    }

    #if os(iOS)
    private var maxLineNumber: UInt32 {
        file.hunks.lazy
            .flatMap(\.lines)
            .compactMap { max($0.oldLine ?? 0, $0.newLine ?? 0) }
            .max() ?? 1
    }

    private var lines: some View {
        let digits = max(String(maxLineNumber).count, 2)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(file.hunks.enumerated()), id: \.offset) { _, hunk in
                if !hunk.header.isEmpty {
                    Text(hunk.header)
                        .font(TypeRole.monoSmall)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, Space.xxs)
                        .padding(.horizontal, Space.tight)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Tint.question.opacity(0.08))
                }
                ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                    if let onLine, line.kind != .note {
                        DiffLineRow(line: line, wraps: wraps, digits: digits)
                            .contextMenu {
                                Button("Ask About This Line", systemImage: "text.bubble") { onLine(line) }
                                Button("Copy Line", systemImage: "doc.on.doc") { Platform.copy(line.text) }
                            }
                    } else {
                        DiffLineRow(line: line, wraps: wraps, digits: digits)
                    }
                }
            }
        }
        .modifier(SelectableUnless(off: onLine != nil))
    }
    #endif
}

/// Text selection, unless long presses do something else.
private struct SelectableUnless: ViewModifier {
    let off: Bool

    func body(content: Content) -> some View {
        if off { content } else { content.textSelection(.enabled) }
    }
}

#if os(iOS)
private enum DiffLineText {
    static func styled(line: DiffLineView, fontSize: CGFloat, isDark: Bool) -> AttributedString {
        let display = expandTabs(line.text)
        guard !display.isEmpty else { return AttributedString("") }
        guard line.kind != .note else {
            var a = AttributedString(display)
            a.foregroundColor = .secondary
            return a
        }
        let hasSyntax = !line.syntax.isEmpty
        let hasWords = !line.words.isEmpty && (line.kind == .add || line.kind == .del)
        guard hasSyntax || hasWords else {
            return AttributedString(display)
        }
        // Work on original line text (before tab expansion) so UTF-8 span offsets stay exact.
        let ns = NSMutableAttributedString(string: line.text)
        let u8Map = UTF8OffsetMap(line.text)
        ns.beginEditing()
        if hasSyntax {
            let baseFont = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
            let italicFont = baseFont.fontDescriptor.withSymbolicTraits(.traitItalic)
                .map { UIFont(descriptor: $0, size: fontSize) } ?? baseFont
            for span in line.syntax {
                guard let kindKey = syntaxKey(span.kind),
                      let color = CodeHighlight.uiColor(kindKey),
                      let range = u8Map.nsRange(start: Int(span.start), end: Int(span.end)),
                      range.length > 0 else { continue }
                ns.addAttribute(.foregroundColor, value: color, range: range)
                if span.kind == .comment {
                    ns.addAttribute(.font, value: italicFont, range: range)
                }
            }
        }
        if hasWords {
            let wordBg = (line.kind == .add ? UIColor.systemGreen : UIColor.systemRed)
                .withAlphaComponent(isDark ? 0.34 : 0.26)
            for span in line.words {
                guard let range = u8Map.nsRange(start: Int(span.start), end: Int(span.end)),
                      range.length > 0 else { continue }
                ns.addAttribute(.backgroundColor, value: wordBg, range: range)
            }
        }
        ns.endEditing()
        let out = (try? AttributedString(ns, including: \.uiKit)) ?? AttributedString(line.text)
        return line.text.contains("\t") ? replaceTabs(in: out) : out
    }

    private static func syntaxKey(_ kind: SyntaxKind) -> String? {
        switch kind {
        case .plain: nil
        case .comment: "comment"
        case .string: "string"
        case .keyword: "keyword"
        case .number: "number"
        case .type: "type"
        case .function: "function"
        }
    }

    private static func expandTabs(_ text: String) -> String {
        text.contains("\t") ? text.replacingOccurrences(of: "\t", with: "    ") : text
    }

    private static func replaceTabs(in attr: AttributedString) -> AttributedString {
        var result = attr
        while let range = result.characters.firstIndex(of: "\t") {
            let next = result.index(afterCharacter: range)
            result.replaceSubrange(range..<next, with: AttributedString("    "))
        }
        return result
    }

    private struct UTF8OffsetMap {
        private let u8: [Int]
        private let u16: [Int]
        private let totalU8: Int
        private let totalU16: Int

        init(_ s: String) {
            var a = [0]
            var b = [0]
            a.reserveCapacity(s.utf8.count + 1)
            b.reserveCapacity(s.utf8.count + 1)
            var bytes = 0
            var units = 0
            for scalar in s.unicodeScalars {
                bytes += scalar.utf8.count
                units += scalar.utf16.count
                a.append(bytes)
                b.append(units)
            }
            u8 = a
            u16 = b
            totalU8 = bytes
            totalU16 = units
        }

        func nsRange(start: Int, end: Int) -> NSRange? {
            let s = max(0, min(start, totalU8))
            let e = max(s, min(end, totalU8))
            guard s < e else { return nil }
            let ls = offset(s)
            let le = offset(e)
            return ls < le ? NSRange(location: ls, length: le - ls) : nil
        }

        private func offset(_ target: Int) -> Int {
            if totalU8 == totalU16 { return target }
            var lo = 0
            var hi = u8.count - 1
            while lo <= hi {
                let mid = (lo + hi) >> 1
                let val = u8[mid]
                if val == target { return u16[mid] }
                if val < target { lo = mid + 1 } else { hi = mid - 1 }
            }
            return u16[max(0, min(hi, u16.count - 1))]
        }
    }
}
#endif

struct DiffLineRow: View {
    let line: DiffLineView
    var wraps: Bool = false
    var digits: Int = 3
    /// Number columns that grow with the text.
    @ScaledMetric(relativeTo: .caption) private var digitWidth: CGFloat = 8
    @ScaledMetric(relativeTo: .caption) private var markerWidth: CGFloat = 14
    @Environment(\.colorScheme) private var colorScheme
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var widthClass
    /// A phone: one number column (the new line's, or the old one for a
    /// removed line), so the code gets the width.
    private var oneGutter: Bool { widthClass == .compact }
    #else
    private let oneGutter = false
    #endif

    private var colWidth: CGFloat { CGFloat(max(digits, 2)) * digitWidth + 6 }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            if oneGutter {
                Text((line.newLine ?? line.oldLine).map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            } else {
                Text(line.oldLine.map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                Text(line.newLine.map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
            Text(marker)
                .frame(width: markerWidth)
                .foregroundStyle(markerColor)
            #if os(iOS)
            let styled = DiffLineText.styled(line: line, fontSize: 12, isDark: colorScheme == .dark)
            if wraps {
                Text(styled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Text(styled)
                    .fixedSize(horizontal: true, vertical: false)
            }
            #else
            Text(line.text).fixedSize()
            #endif
            Spacer(minLength: 0)
        }
        .padding(.vertical, 0.5)
        .font(TypeRole.code)
        .foregroundStyle(line.kind == .note ? Color.secondary : Color.primary)
        .background(background)
    }

    private var marker: String {
        switch line.kind {
        case .add: return "+"
        case .del: return "−"
        case .ctx, .note: return " "
        }
    }

    private var markerColor: Color {
        switch line.kind {
        case .add: return Tint.diffAdd
        case .del: return Tint.diffDel
        case .ctx, .note: return .secondary
        }
    }

    private var background: Color {
        switch line.kind {
        case .add: return Tint.diffAdd.opacity(colorScheme == .dark ? 0.14 : 0.11)
        case .del: return Tint.diffDel.opacity(colorScheme == .dark ? 0.14 : 0.11)
        case .ctx, .note: return .clear
        }
    }
}

extension View {
    /// On the Mac (26 and later), a hard top scroll edge under the toolbar.
    @ViewBuilder func macHardTopScrollEdge() -> some View {
        #if os(macOS)
        if #available(macOS 26.0, *) {
            self.scrollEdgeEffectStyle(.hard, for: .top)
        } else {
            self
        }
        #else
        self
        #endif
    }
}
