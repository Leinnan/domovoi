import App
import SwiftUI

/// The symbol of a row in the `@` list.
extension MentionItemView {
    var symbol: String {
        switch kind {
        case "thread": "bubble.left.and.text.bubble.right"
        case "bot": "person.crop.circle"
        case "machine": "desktopcomputer"
        case "model": "sparkles"
        case "directory": "folder"
        default: "doc"
        }
    }

    /// What VoiceOver reads: the kind, the name, and where it is.
    var spokenLabel: String {
        switch kind {
        case "model": "Model \(label), \(detail)\(provider.isEmpty ? "" : ", \(provider)")"
        case "thread": "Thread \(label), \(detail)"
        case "machine": "Machine \(label)"
        case "bot": "Bot \(label)"
        case "directory": "Folder \(label)"
        default: "File \(label)"
        }
    }
}

/// A user message with its mentions drawn as chips: a model, a thread
/// (which opens it), a machine. Plain runs stay as they were typed.
struct MentionText: View {
    let segments: [TextSegmentView]
    let open: (String) -> Void
    @Environment(\.findQuery) private var findQuery

    var body: some View {
        Text(attributed.marking(findQuery))
            .environment(\.openURL, OpenURLAction { url in
                guard url.scheme == "domovoi-thread", let id = url.absoluteString
                    .dropFirst("domovoi-thread:".count)
                    .removingPercentEncoding
                else { return .systemAction }
                open(id)
                return .handled
            })
    }

    private var attributed: AttributedString {
        var out = AttributedString()
        for segment in segments {
            guard segment.kind != "text" else {
                out += AttributedString(segment.text)
                continue
            }
            let mark = switch segment.kind {
            case "thread": "💬"
            case "machine": "🖥"
            default: "✦"
            }
            var chip = AttributedString("\u{2009}\(mark) \(segment.text)\u{2009}")
            chip.foregroundColor = .accentColor
            chip.backgroundColor = Color.accentColor.opacity(0.14)
            chip.font = .body.weight(.medium)
            if segment.kind == "thread",
               let id = segment.target.addingPercentEncoding(withAllowedCharacters: .alphanumerics),
               let url = URL(string: "domovoi-thread:\(id)") {
                chip.link = url
            }
            out += chip
        }
        return out
    }
}

/// The tasks this thread's agent delegated, at a glance: how many work and
/// are done, and a menu to open or stop each.
struct DelegatesStrip: View {
    let delegates: [DelegateView]
    let send: (Event) -> Void
    let open: (String) -> Void

    var body: some View {
        Menu {
            ForEach(delegates, id: \.threadId) { delegate in
                Section("\(delegate.title) · \(delegate.model)") {
                    Button { open(delegate.threadId) } label: {
                        Label("Open (\(delegate.progress))", systemImage: "arrow.up.right.square")
                    }
                    if delegate.canStop {
                        Button(role: .destructive) { send(.stopDelegate(threadId: delegate.threadId)) } label: {
                            Label("Stop", systemImage: "stop.circle")
                        }
                    }
                }
            }
            if delegates.contains(where: \.canStop) {
                Divider()
                Button(role: .destructive) { send(.stopAllDelegates) } label: {
                    Label("Stop All Active", systemImage: "stop.fill")
                }
            }
        } label: {
            Label(summary, systemImage: "person.2")
                .font(TypeRole.meta)
                .lineLimit(1)
        }
        .menuStyle(.button)
        .buttonStyle(.borderless)
        .fixedSize()
        .accessibilityLabel("Delegated tasks: \(summary)")
    }

    /// "Delegated · 2 working · 1 waiting · 3 done".
    private var summary: String {
        let count = { (statuses: [String]) in delegates.filter { statuses.contains($0.status) }.count }
        let parts = [
            (count(["working"]), "working"),
            (count(["approval"]), "waiting"),
            (count(["failed"]), "failed"),
            (count(["interrupted"]), "stopped"),
            (count(["completed", "idle"]), "done"),
        ]
        let text = parts.filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: " · ")
        return text.isEmpty ? "Delegated" : "Delegated · \(text)"
    }
}
