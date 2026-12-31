import Foundation

/// How the conversation reads on this Mac: its line height, column and code
/// size. Phones follow the system's text size and the screen's width.
enum Reading {
    static let lineKey = "readingLineHeight"
    static let widthKey = "readingWidth"
    static let codeKey = "readingCodeSize"

    enum Line: String, CaseIterable, Identifiable {
        case compact, standard, relaxed
        var id: String { rawValue }
        var label: String { rawValue.capitalized }
        /// Added to the standard line.
        var extra: CGFloat { self == .compact ? -2 : self == .relaxed ? 3 : 0 }
    }

    enum Width: String, CaseIterable, Identifiable {
        case standard, wide
        var id: String { rawValue }
        var label: String { rawValue.capitalized }
    }

    enum Code: String, CaseIterable, Identifiable {
        case small, standard, large
        var id: String { rawValue }
        var label: String { rawValue.capitalized }
        /// Against the code's standard size, in points.
        var extra: CGFloat { self == .small ? -1 : self == .large ? 2 : 0 }
    }

    #if os(macOS)
    private static func chosen<T: RawRepresentable<String>>(_ key: String, _ standard: T) -> T {
        UserDefaults.standard.string(forKey: key).flatMap(T.init(rawValue:)) ?? standard
    }

    private static let wideColumn: CGFloat = 960
    static var line: Line { chosen(lineKey, .standard) }
    static var column: CGFloat { chosen(widthKey, Width.standard) == .wide ? wideColumn : ChatMetrics.column }
    static var codeSize: CGFloat { ChatMetrics.step - 0.5 + chosen(codeKey, Code.standard).extra }
    #else
    static let column = ChatMetrics.column
    #endif
}
