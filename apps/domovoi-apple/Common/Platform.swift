import App
import SwiftUI

/// The app's platform calls, named for what happened, on MevApplePlatform.
enum Platform {
    static func copy(_ text: String) { MevPasteboard.copy(text) }

    /// A phone (narrow margins), not an iPad or a Mac.
    #if os(iOS)
    @MainActor static var isPhone: Bool { MevPlatformSystem.isPhone }
    #else
    static let isPhone = false
    #endif

    /// A light tap when a turn ends while the user is watching it.
    @MainActor static func turnFinished() { MevHaptics.impact(.light) }

    /// Something needs the user (an approval, a question). Away in another
    /// app, the Mac's Dock icon bounces once.
    @MainActor static func needsAttention() { MevHaptics.needsAttention() }

    /// How many threads wait for the user, on the Dock icon (Mac only).
    @MainActor static func setAttentionBadge(_ count: Int) { MevHaptics.setAttentionBadge(count) }

    /// An answer went out: confirmed (Allow, Submit) or a firmer tap
    /// (Decline, Send).
    @MainActor static func answered(_ approved: Bool) {
        if approved { MevHaptics.notify(.success) } else { MevHaptics.impact(.medium) }
    }

    /// A tick when a choice changes (a mode, an effort level).
    @MainActor static func selectionChanged() { MevHaptics.selection() }

    static func pasteboardText() -> String? { MevPasteboard.string() }
}

extension View {
    /// A text-like button: `.link` on macOS, borderless on iOS.
    func linkButton() -> some View { mevLinkButton() }
}

private struct OpenThreadKey: EnvironmentKey {
    static let defaultValue: (@MainActor (String) -> Void)? = nil
}

private struct SelectTextKey: EnvironmentKey {
    static let defaultValue: (@MainActor (SelectedText) -> Void)? = nil
}

private struct OpenDiffKey: EnvironmentKey {
    static let defaultValue: @MainActor () -> Void = {}
}

private struct CoreKey: EnvironmentKey {
    static let defaultValue: Core? = nil
}

extension EnvironmentValues {
    /// Rows shown in a side chat, which offer no side chat or fork of their own.
    @Entry var inSideChat = false

    /// What the find bar is looking for: rows mark it in their text.
    @Entry var findQuery = ""

    /// The core, for views deep in rows that hold no reference to it
    /// (`DiagramPreview` asks it for the server's drawing).
    var core: Core? {
        get { self[CoreKey.self] }
        set { self[CoreKey.self] = newValue }
    }

    /// Shows the diff after a checkpoint's "View diff" (iOS pushes a screen;
    /// macOS shows the side panel, which the core already opened).
    var openDiff: @MainActor () -> Void {
        get { self[OpenDiffKey.self] }
        set { self[OpenDiffKey.self] = newValue }
    }

    /// Shows a row's text to select from, in a sheet the transcript holds:
    /// a sheet on the row itself went when the row scrolled out of the lazy
    /// stack (or moved into a step group) while a reply streamed.
    var selectText: (@MainActor (SelectedText) -> Void)? {
        get { self[SelectTextKey.self] }
        set { self[SelectTextKey.self] = newValue }
    }

    /// Opens another thread (a subagent's, a fork's parent): iOS pushes its
    /// screen; unset, the row selects it (the Mac shows it in place).
    var openThread: (@MainActor (String) -> Void)? {
        get { self[OpenThreadKey.self] }
        set { self[OpenThreadKey.self] = newValue }
    }
}
