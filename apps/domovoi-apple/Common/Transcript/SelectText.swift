import App
import SwiftUI
#if os(iOS)
import UIKit
#endif

/// A message's text, selectable a word at a time.
/// Text to select from, as a sheet's item.
struct SelectedText: Identifiable {
    let id = UUID()
    let text: String
    /// The reply it is from, when it can be asked about in a side chat.
    var itemId: String? = nil
}

/// A row's text to select from. A reply's selection (or all of it) can be
/// asked about in a side chat, which opens once this sheet has gone.
struct SelectTextSheet: View {
    let text: String
    var itemId: String? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.core) private var core
    @State private var selection = ""
    @State private var asking: String?

    var body: some View {
        NavigationStack {
            selectable
                .navigationTitle("Select Text")
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                    ToolbarItem(placement: .primaryAction) { Button("Copy All") { Platform.copy(text) } }
                    #if os(iOS)
                    if itemId != nil {
                        ToolbarItem(placement: .bottomBar) {
                            Button { ask(selection) } label: {
                                Label(selection.isEmpty ? "Ask about This Message" : "Ask about Selection", systemImage: "text.bubble")
                                    .labelStyle(.titleAndIcon)
                            }
                        }
                    }
                    #endif
                }
        }
        .onDisappear {
            guard let itemId, let quote = asking else { return }
            core?.update(.askInSideChat(itemId: itemId, quote: quote, question: nil))
        }
    }

    private func ask(_ quote: String) {
        asking = quote
        dismiss()
    }

    private var selectable: some View {
        #if os(iOS)
        let (asking, dismiss) = ($asking, dismiss)
        let onAsk: (@MainActor (String) -> Void)?
        if itemId == nil {
            onAsk = nil
        } else {
            onAsk = { quote in
                asking.wrappedValue = quote
                dismiss()
            }
        }
        return SelectableText(text: text, selection: $selection, onAsk: onAsk)
        #else
        return ScrollView {
            Text(text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.l)
        }
        #endif
    }
}

#if os(iOS)
/// Read-only text whose selection the sheet can read, with Ask in its edit menu.
private struct SelectableText: UIViewRepresentable {
    let text: String
    @Binding var selection: String
    let onAsk: (@MainActor (String) -> Void)?

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.backgroundColor = .clear
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.textContainerInset = UIEdgeInsets(top: Space.l, left: Space.l, bottom: Space.l, right: Space.l)
        view.delegate = context.coordinator
        view.text = text
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.parent = self
        if view.text != text { view.text = text }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: SelectableText
        init(_ parent: SelectableText) { self.parent = parent }

        private func selected(_ view: UITextView, _ range: NSRange) -> String {
            range.length > 0 ? (view.text as NSString).substring(with: range) : ""
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            parent.selection = selected(view, view.selectedRange)
        }

        func textView(_ view: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
            let quote = selected(view, range)
            guard let onAsk = parent.onAsk, !quote.isEmpty else { return nil }
            let ask = UIAction(title: "Ask", image: UIImage(systemName: "text.bubble")) { _ in onAsk(quote) }
            return UIMenu(children: [ask] + suggestedActions)
        }
    }
}
#endif
