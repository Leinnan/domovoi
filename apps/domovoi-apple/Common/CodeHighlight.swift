@preconcurrency import App
import Foundation
import SwiftUI

/// The core's highlighted code as styled text, with caching for repeated renders
/// and expanded blocks so main-thread scrolling never re-walks every character.
enum CodeHighlight {
    private final class CachedAttributedString: @unchecked Sendable {
        let value: AttributedString
        init(_ value: AttributedString) { self.value = value }
    }

    private nonisolated(unsafe) static let cache: NSCache<NSString, CachedAttributedString> = {
        let c = NSCache<NSString, CachedAttributedString>()
        c.countLimit = 256
        return c
    }()

    static func color(_ kind: String) -> Color? {
        switch kind {
        case "keyword": return .pink
        case "string": return .orange
        case "comment": return .secondary
        case "number": return .blue
        case "type": return .teal
        case "function": return .indigo
        case "added": return .green
        case "removed": return .red
        default: return nil
        }
    }

    /// `spans` as styled text, up to `maxLines` lines (nil: all); `fallback`
    /// plain when there are no spans.
    static func text(_ spans: [CodeSpan], fallback: String, maxLines: Int? = nil) -> AttributedString {
        guard !spans.isEmpty else {
            guard let maxLines else { return AttributedString(fallback) }
            return AttributedString(firstLines(fallback, maxLines: maxLines))
        }
        var out = AttributedString()
        var lines = 0
        for span in spans {
            var piece = span.text
            if let maxLines {
                var kept = Substring()
                for ch in piece {
                    if ch == "\n" {
                        lines += 1
                        if lines >= maxLines { break }
                    }
                    kept.append(ch)
                }
                piece = String(kept)
            }
            var part = AttributedString(piece)
            if let color = color(span.kind) { part.foregroundColor = color }
            if span.kind == "comment" { part.inlinePresentationIntent = .emphasized }
            out += part
            if let maxLines, lines >= maxLines { break }
        }
        return out
    }

    /// Cached lookup for highlighted code (used when expanding long code blocks
    /// on demand without recomputing on subsequent scrolls or re-renders).
    static func cachedText(cacheKey: String, spans: [CodeSpan], fallback: String, maxLines: Int? = nil) -> AttributedString {
        let key = "\(cacheKey)|\(maxLines ?? -1)" as NSString
        if let hit = cache.object(forKey: key) {
            return hit.value
        }
        let built = text(spans, fallback: fallback, maxLines: maxLines)
        cache.setObject(CachedAttributedString(built), forKey: key)
        return built
    }

    static func lineCount(_ text: String) -> Int {
        var count = 1
        for byte in text.utf8 where byte == 0x0A {
            count += 1
        }
        return count
    }

    private static func firstLines(_ text: String, maxLines: Int) -> String {
        guard maxLines > 0 else { return "" }
        var lines = 0
        var endIndex = text.startIndex
        for idx in text.indices {
            if text[idx] == "\n" {
                lines += 1
                if lines >= maxLines {
                    endIndex = idx
                    return String(text[..<endIndex])
                }
            }
        }
        return text
    }
}
