import App
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Client-local theme override, saved on this device only.
enum AppAppearance: String, CaseIterable, Identifiable {
    case system
    case light
    case dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    var symbol: String {
        switch self {
        case .system: "circle.lefthalf.filled"
        case .light: "sun.max"
        case .dark: "moon"
        }
    }

    var colorScheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }

    #if os(macOS)
    var nsAppearance: NSAppearance? {
        switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }
    #endif
}

/// Client-local transcript text scale on macOS (iOS follows system Dynamic Type).
enum TranscriptTextScale: String, CaseIterable, Identifiable {
    case small
    case `default`
    case large
    case extraLarge

    var id: String { rawValue }

    var label: String {
        switch self {
        case .small: "Small"
        case .default: "Default"
        case .large: "Large"
        case .extraLarge: "Extra Large"
        }
    }

    #if os(macOS)
    /// The Mac's prose size against `ChatMetrics.body`: 13, 14, 16 and 18 pt.
    var factor: CGFloat {
        switch self {
        case .small: 13 / ChatMetrics.body
        case .default: 1
        case .large: 1.12
        case .extraLarge: 1.26
        }
    }
    #endif

    var dynamicTypeSize: DynamicTypeSize {
        switch self {
        case .small: .small
        case .default: .large
        case .large: .xLarge
        case .extraLarge: .xxLarge
        }
    }
}

enum AppPreferenceKeys {
    static let appearance = "appAppearance"
    static let transcriptTextScale = "transcriptTextScale"
    static let keepWorkOpen = "keepWorkOpen"
    /// The transcript goes to the end when a message is sent, and follows the
    /// reply; off, the message stands at the top and the reply grows under it.
    static let followOutput = "transcriptFollowOutput"
    static let readingLine = Reading.lineKey
    static let readingWidth = Reading.widthKey
    static let readingCode = Reading.codeKey
}

extension Reading {
    #if os(macOS)
    static var codeFont: Font { .system(size: codeSize, design: .monospaced) }
    #else
    static let codeFont = TypeRole.stepMono
    #endif
}

#if os(macOS)
/// Draws its content anew when a reading choice changes: every measured height
/// and cached line of the conversation belongs to the old one.
struct ReadingModifier: ViewModifier {
    @AppStorage(AppPreferenceKeys.readingLine) private var line = Reading.Line.standard.rawValue
    @AppStorage(AppPreferenceKeys.readingWidth) private var width = Reading.Width.standard.rawValue
    @AppStorage(AppPreferenceKeys.readingCode) private var code = Reading.Code.standard.rawValue

    func body(content: Content) -> some View {
        content.id("\(line)-\(width)-\(code)")
    }
}
#endif

/// Applies the device-local appearance override across the app and its windows.
struct AppAppearanceModifier: ViewModifier {
    @AppStorage(AppPreferenceKeys.appearance) private var rawAppearance = AppAppearance.system.rawValue

    private var appearance: AppAppearance {
        AppAppearance(rawValue: rawAppearance) ?? .system
    }

    func body(content: Content) -> some View {
        content
            .preferredColorScheme(appearance.colorScheme)
            #if os(macOS)
            .onChange(of: rawAppearance, initial: true) { _, _ in
                // Snapshot runs drive NSApp.appearance directly for light/dark sweeps.
                guard ProcessInfo.processInfo.environment["DOMOVOI_SNAPSHOT_DIR"] == nil else { return }
                NSApp.appearance = appearance.nsAppearance
            }
            #endif
    }
}

/// Applies the macOS device-local transcript text size.
struct TranscriptTextScaleModifier: ViewModifier {
    @AppStorage(AppPreferenceKeys.transcriptTextScale) private var rawScale = TranscriptTextScale.default.rawValue

    private var scale: TranscriptTextScale {
        TranscriptTextScale(rawValue: rawScale) ?? .default
    }

    func body(content: Content) -> some View {
        #if os(macOS)
        content.dynamicTypeSize(scale.dynamicTypeSize).environment(\.proseScale, scale.factor)
        #else
        content
        #endif
    }
}

/// A still companion avatar for server lists, pickers, and headers.
struct CompanionStill: View {
    let look: CompanionLook
    let size: CGFloat
    var mood: CompanionMood = .idle

    var body: some View {
        CompanionDrawing(look: look, pose: .pose(mood: mood, time: mood.stillTime, look: look, seed: 0, still: true))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
