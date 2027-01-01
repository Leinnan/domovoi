import App
import SwiftUI

struct FindBar: View {
    @ObservedObject var core: Core
    let find: FindView
    @State private var query = ""
    @FocusState private var focused: Bool
    @ObservedObject private var focus = FindFocus.shared

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Find in thread", text: $query)
                .textFieldStyle(.plain)
                .focused($focused)
                .onSubmit { core.update(.findNext(forward: true)) }
                .onChange(of: query) { _, q in core.update(.findInThread(query: q)) }
            if !find.query.isEmpty {
                Text(find.total == 0 ? "No matches" : "\(find.active) of \(find.total)")
                    .font(TypeRole.note.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Button { core.update(.findNext(forward: false)) } label: { Image(systemName: "chevron.up") }
                .buttonStyle(.iconCompact)
                .help("Previous match (⇧⌘G)")
                .accessibilityLabel("Previous match")
                .disabled(find.total == 0)
            Button { core.update(.findNext(forward: true)) } label: { Image(systemName: "chevron.down") }
                .buttonStyle(.iconCompact)
                .help("Next match (⌘G)")
                .accessibilityLabel("Next match")
                .disabled(find.total == 0)
            Button("Done") { core.update(.closeFind) }
                .keyboardShortcut(.cancelAction)
        }
        .buttonStyle(.borderless)
        // The transcript's side margin, so the field lines up with the rows.
        .padding(.horizontal, Space.gutter)
        .padding(.vertical, Space.s)
        .onAppear {
            query = find.query
            focused = true
        }
        // ⌘F again while open: back to the field; and the query in step
        // with the core's.
        .onChange(of: focus.revision) { _, _ in focused = true }
        // The core's query only while the field isn't being typed in: a view
        // that answers an earlier keystroke must not put that text back.
        .onChange(of: find.query) { _, q in if !focused, q != query { query = q } }
    }
}

/// Requests to put the cursor in the find bar (⌘F while it's open).
@MainActor
final class FindFocus: ObservableObject {
    static let shared = FindFocus()
    @Published var revision = 0
}

extension AttributedString {
    /// With each place `query` is written marked, whatever its case.
    func marking(_ query: String) -> AttributedString {
        guard !query.isEmpty else { return self }
        var marked = self
        var from = marked.startIndex
        while from < marked.endIndex, let found = marked[from...].range(of: query, options: .caseInsensitive) {
            marked[found].backgroundColor = Color.yellow.opacity(0.4)
            from = found.upperBound
        }
        return marked
    }
}
