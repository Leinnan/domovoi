import App
import SwiftUI

/// A shortcut such as "⌘⇧K" drawn as keys.
typealias KeyCaps = MevKeyCaps

extension PaletteItemView {
    /// The command palette's symbol for the item's kind.
    var symbol: String {
        if id == "action:bots" { return "person.2" }
        if id == "action:new-bot" { return "plus" }
        if id == "action:scheduled-tasks" { return "calendar.badge.clock" }
        switch kind {
        case "thread": return "bubble.left"
        case "project": return "folder"
        case "file": return "doc"
        case "match": return "text.magnifyingglass"
        default: return "bolt"
        }
    }
}

extension PaletteView {
    /// Going to a file or searching the project (not the command list).
    var searchesFiles: Bool { mode == "files" || mode == "content" }

    /// The field's prompt in this mode.
    var prompt: String {
        !placeholder.isEmpty ? placeholder : searchesFiles ? (mode == "files" ? "Go to file" : "Search the project") : "Search threads, projects and actions"
    }

    /// The back chip's label in a file mode.
    var modeTitle: String { mode == "files" ? "Files" : "Search" }
}
