import SwiftUI

/// The status glyph and its spoken meaning, shared by rows and avatar badges.
enum StatusStyle {
    static func symbol(_ status: String) -> String? {
        switch status {
        case "working": "ellipsis.circle.fill"
        case "approval": "hand.raised.fill"
        case "failed": "exclamationmark.circle.fill"
        case "interrupted": "stop.circle.fill"
        default: nil
        }
    }
    static func tint(_ status: String) -> Color {
        switch status {
        case "approval": Tint.caution
        case "failed": Tint.danger
        default: .secondary
        }
    }
    static func label(_ status: String) -> String {
        switch status {
        case "working": "Working"
        case "approval": "Needs your approval"
        case "failed": "Failed"
        case "interrupted": "Stopped"
        default: ""
        }
    }
}

struct StatusIcon: View {
    let status: String
    var unread: Bool = false
    var selected: Bool = false
    var quietIdleDot: Bool = false
    var slotSize: CGFloat = 14
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if status == "working", !reduceMotion {
                ProgressView()
                    .controlSize(.mini)
                    .tint(selected ? .white : nil)
            } else if let symbol = StatusStyle.symbol(status) {
                Image(systemName: symbol)
                    .foregroundStyle(selected ? .white : StatusStyle.tint(status))
            } else if unread {
                Circle()
                    .fill(selected ? Color.white : Color.accentColor)
                    .frame(width: ThreadListMetrics.unreadBadge - 1, height: ThreadListMetrics.unreadBadge - 1)
            } else if quietIdleDot {
                Circle()
                    .fill(selected ? Color.white.opacity(0.45) : Color.primary.opacity(0.22))
                    .frame(width: ThreadListMetrics.quietDot, height: ThreadListMetrics.quietDot)
            } else {
                Color.clear.frame(width: 1, height: 1)
            }
        }
        .frame(width: slotSize, height: slotSize)
        .font(.caption)
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityHidden(label.isEmpty)
    }
    private var label: String {
        let label = StatusStyle.label(status)
        return label.isEmpty && unread ? "Unread" : label
    }
}
