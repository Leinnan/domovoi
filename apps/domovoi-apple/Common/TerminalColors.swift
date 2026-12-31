import App
import SwiftUI

extension MevTerminalLine {
    /// One row of the core's emulated screen.
    init(_ line: TerminalLineView) {
        self.init(spans: line.spans.map {
            MevTerminalSpan(text: $0.text, fg: $0.fg, bg: $0.bg, bold: $0.bold, italic: $0.italic, underline: $0.underline, inverse: $0.inverse)
        })
    }
}

extension MevTerminalGridModel {
    /// The core's screen for `MevTerminalGridView`. The shells draw their own
    /// "exited" and "lines back" chips, over their key input.
    init(_ screen: TerminalScreenView) {
        self.init(
            id: screen.id,
            lines: screen.lines.map(MevTerminalLine.init),
            rows: Int(screen.rows),
            cols: Int(screen.cols),
            cursorRow: Int(screen.cursorRow),
            cursorCol: Int(screen.cursorCol),
            cursorVisible: screen.cursorVisible,
            scrollbackOffset: Int(screen.scrollbackOffset),
            scrollbackMax: Int(screen.scrollbackMax)
        )
    }
}

extension TerminalScreenView {
    /// What's on screen as plain text, without trailing blanks or blank
    /// lines at the end: for Copy and Select Text.
    var plainText: String { MevTerminalGridModel(self).plainText }
}

extension TerminalAgentView {
    /// Short human-readable label for a detected CLI agent and its state.
    var label: String {
        let who = switch agent {
        case "claudeCode": "Claude Code"
        case "codex": "Codex"
        default: agent
        }
        let state = switch activity {
        case "needsInput": "needs input"
        case "working": "working"
        case "finished": "finished"
        case "idle": "idle"
        default: activity
        }
        return "\(who) · \(state)"
    }
}
