@preconcurrency import App
import Foundation
import SwiftUI
#if os(macOS)
import AppKit
private typealias PlatformFont = NSFont
private typealias PlatformColor = NSColor
#else
import UIKit
private typealias PlatformFont = UIFont
private typealias PlatformColor = UIColor
#endif

/// The core's highlighted code as styled text. Builds `NSMutableAttributedString`
/// directly in a single pass to avoid O(n²) `AttributedString` concatenation and
/// intermediate `[MevCodeSpan]` array copies.
enum CodeHighlight {
    static func color(_ kind: String) -> Color? { MevCodeHighlight.color(for: kind) }

    #if os(macOS)
    static func nsColor(_ kind: String) -> NSColor? {
        switch kind {
        case "keyword": .systemPink
        case "string": .systemOrange
        case "comment": .secondaryLabelColor
        case "number": .systemBlue
        case "type": .systemTeal
        case "function": .systemIndigo
        case "added": .systemGreen
        case "removed": .systemRed
        default: nil
        }
    }
    #else
    static func uiColor(_ kind: String) -> UIColor? {
        switch kind {
        case "keyword": .systemPink
        case "string": .systemOrange
        case "comment": .secondaryLabel
        case "number": .systemBlue
        case "type": .systemTeal
        case "function": .systemIndigo
        case "added": .systemGreen
        case "removed": .systemRed
        default: nil
        }
    }
    #endif

    private static func platformColor(_ kind: String) -> PlatformColor? {
        #if os(macOS)
        nsColor(kind)
        #else
        uiColor(kind)
        #endif
    }

    /// Builds an `NSAttributedString` directly from `spans` in O(n) time.
    static func attributedString(
        spans: [CodeSpan],
        fallback: String,
        fontSize: CGFloat = 11.5,
        maxLines: Int? = nil
    ) -> NSAttributedString {
        #if os(macOS)
        let baseFont = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let italicFont = NSFontManager.shared.convert(baseFont, toHaveTrait: .italicFontMask)
        let defaultColor = NSColor.labelColor
        #else
        let baseFont = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let italicFont = baseFont.fontDescriptor.withSymbolicTraits(.traitItalic)
            .map { UIFont(descriptor: $0, size: fontSize) } ?? baseFont
        let defaultColor = UIColor.label
        #endif
        let baseAttrs: [NSAttributedString.Key: Any] = [
            .font: baseFont,
            .foregroundColor: defaultColor,
        ]
        guard !spans.isEmpty else {
            let text = maxLines.map { firstLines(fallback, maxLines: $0) } ?? fallback
            return NSAttributedString(string: text, attributes: baseAttrs)
        }
        let result = NSMutableAttributedString()
        result.beginEditing()
        var lines = 0
        for span in spans {
            let piece: String
            if let maxLines {
                var cut: String.Index?
                for idx in span.text.indices where span.text[idx] == "\n" {
                    lines += 1
                    if lines >= maxLines {
                        cut = idx
                        break
                    }
                }
                piece = cut.map { String(span.text[..<$0]) } ?? span.text
            } else {
                piece = span.text
            }
            if !piece.isEmpty {
                var attrs = baseAttrs
                if let color = platformColor(span.kind) {
                    attrs[.foregroundColor] = color
                }
                if span.kind == "comment" {
                    attrs[.font] = italicFont
                }
                result.append(NSAttributedString(string: piece, attributes: attrs))
            }
            if let maxLines, lines >= maxLines { break }
        }
        result.endEditing()
        return result
    }

    /// `spans` as styled text, up to `maxLines` lines (nil: all); `fallback`
    /// plain when there are no spans.
    static func text(_ spans: [CodeSpan], fallback: String, maxLines: Int? = nil) -> AttributedString {
        guard !spans.isEmpty else {
            guard let maxLines else { return AttributedString(fallback) }
            return AttributedString(firstLines(fallback, maxLines: maxLines))
        }
        let ns = NSMutableAttributedString()
        ns.beginEditing()
        var lines = 0
        for span in spans {
            let piece: String
            if let maxLines {
                var cut: String.Index?
                for idx in span.text.indices where span.text[idx] == "\n" {
                    lines += 1
                    if lines >= maxLines {
                        cut = idx
                        break
                    }
                }
                piece = cut.map { String(span.text[..<$0]) } ?? span.text
            } else {
                piece = span.text
            }
            if !piece.isEmpty {
                var attrs: [NSAttributedString.Key: Any] = [:]
                if let color = platformColor(span.kind) {
                    attrs[.foregroundColor] = color
                }
                ns.append(NSAttributedString(string: piece, attributes: attrs))
            }
            if let maxLines, lines >= maxLines { break }
        }
        ns.endEditing()
        #if os(macOS)
        return (try? AttributedString(ns, including: \.appKit)) ?? AttributedString(fallback)
        #else
        return (try? AttributedString(ns, including: \.uiKit)) ?? AttributedString(fallback)
        #endif
    }

    private final class Box: @unchecked Sendable {
        let value: AttributedString
        init(_ value: AttributedString) { self.value = value }
    }

    private nonisolated(unsafe) static let cache: NSCache<NSString, Box> = {
        let cache = NSCache<NSString, Box>()
        cache.countLimit = 256
        return cache
    }()

    static func cachedText(cacheKey: String, spans: [CodeSpan], fallback: String, maxLines: Int? = nil) -> AttributedString {
        let key = "\(cacheKey)|\(maxLines ?? -1)" as NSString
        if let hit = cache.object(forKey: key) {
            return hit.value
        }
        let built = text(spans, fallback: fallback, maxLines: maxLines)
        cache.setObject(Box(built), forKey: key)
        return built
    }

    static func lineCount(_ text: String) -> Int { MevCodeHighlight.lineCount(text) }

    private static func firstLines(_ text: String, maxLines: Int) -> String {
        guard maxLines > 0 else { return "" }
        var lines = 0
        for idx in text.indices where text[idx] == "\n" {
            lines += 1
            if lines >= maxLines {
                return String(text[..<idx])
            }
        }
        return text
    }
}
