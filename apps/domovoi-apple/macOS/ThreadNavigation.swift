import App
import AppKit
import Observation

/// Tracks recently visited threads for Back / Forward navigation (⌥⌘← / ⌥⌘→).
@MainActor
@Observable
final class ThreadHistory {
    static let shared = ThreadHistory()

    private static let maxEntries = 100
    private var entries: [String] = []
    private var cursor = -1
    private var navigating = false

    var canGoBack: Bool { cursor > 0 }
    var canGoForward: Bool { cursor >= 0 && cursor < entries.count - 1 }

    func record(_ threadId: String) {
        guard !threadId.isEmpty else { return }
        if navigating {
            navigating = false
            return
        }
        if cursor >= 0, cursor < entries.count, entries[cursor] == threadId {
            return
        }
        if cursor < entries.count - 1 {
            entries.removeSubrange((cursor + 1)...)
        }
        entries.append(threadId)
        if entries.count > Self.maxEntries {
            entries.removeFirst(entries.count - Self.maxEntries)
        }
        cursor = entries.count - 1
    }

    func goBack(core: Core) {
        guard canGoBack else { return }
        cursor -= 1
        navigating = true
        core.update(.selectThread(threadId: entries[cursor]))
    }

    func goForward(core: Core) {
        guard canGoForward else { return }
        cursor += 1
        navigating = true
        core.update(.selectThread(threadId: entries[cursor]))
    }

    func reset() {
        entries.removeAll()
        cursor = -1
        navigating = false
    }
}

/// Checks whether the macOS sidebar list or sidebar search field currently holds
/// keyboard focus, so switching chats via arrow keys does not steal focus away
/// into the composer. Mouse-clicked selections do hand the caret over, so
/// typing goes straight to the message field.
enum SidebarFocus {
    static let transcriptTableIdentifier = NSUserInterfaceItemIdentifier("domovoi.transcript.table")

    /// The kinds of events that mean a selection was made with the mouse.
    private static let mouseTypes: Set<NSEvent.EventType> = [
        .leftMouseDown, .leftMouseUp, .leftMouseDragged,
        .rightMouseDown, .rightMouseUp, .rightMouseDragged,
        .otherMouseDown, .otherMouseUp, .otherMouseDragged,
    ]

    /// Whether the event being processed is a mouse click, so a selection it
    /// triggers should put the cursor in the composer.
    @MainActor
    static var isMouseDrivenSelection: Bool {
        guard let event = NSApp.currentEvent else { return false }
        return mouseTypes.contains(event.type)
    }

    @MainActor
    static var isSidebarListFirstResponder: Bool {
        guard let responder = NSApp.keyWindow?.firstResponder as? NSView else { return false }
        if responder.identifier == transcriptTableIdentifier { return false }
        return responder is NSOutlineView || responder is NSTableView
    }

    @MainActor
    static var isSidebarFirstResponder: Bool {
        if isSidebarListFirstResponder { return true }
        if let textView = NSApp.keyWindow?.firstResponder as? NSTextView,
           textView.delegate is NSSearchField {
            return true
        }
        return false
    }
}
