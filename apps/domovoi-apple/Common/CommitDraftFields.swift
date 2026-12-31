import App
import SwiftUI

/// What the next commit says: its subject and description, and the button that
/// has the server's commit message model write them. The core keeps the text
/// for each workspace; the fields load it again when it replaced theirs.
struct CommitDraftFields: View {
    let commit: CommitDraftView
    var compact: Bool = false
    let send: (Event) -> Void
    @State private var subject = ""
    @State private var description = ""

    private var replacing: Binding<Bool> {
        Binding(get: { commit.commitConfirming }, set: { if !$0 { send(.confirmCommitGeneration(replace: false)) } })
    }

    var body: some View {
        Group {
            if compact {
                VStack(alignment: .leading, spacing: Space.xs) {
                    HStack(spacing: Space.xs) {
                        TextField("Subject", text: $subject, prompt: Text("Summary (required)"))
                            .textFieldStyle(.roundedBorder)
                            .labelsHidden()
                            .multilineTextAlignment(.leading)
                            .accessibilityLabel("Commit subject")
                            .onChange(of: subject) { _, text in
                                if text != commit.commitSubject { send(.setCommitSubject(text: text)) }
                            }
                            .disabled(commit.commitLocked)
                        Text("\(subject.count)/72")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(subject.count > 72 ? Tint.caution : .secondary)
                            .fixedSize()
                            .help("Keep the subject within 72 characters; 50 reads best.")
                    }
                    TextField("Description", text: $description, prompt: Text("Description (optional)"), axis: .vertical)
                        .textFieldStyle(.roundedBorder)
                        .lineLimit(2...5)
                        .labelsHidden()
                        .multilineTextAlignment(.leading)
                        .accessibilityLabel("Commit description")
                        .onChange(of: description) { _, text in
                            if text != commit.commitDescription { send(.setCommitDescription(text: text)) }
                        }
                        .disabled(commit.commitLocked)
                    if let error = commit.commitError {
                        ErrorRow(error).font(TypeRole.meta)
                    }
                }
            } else {
                // The prompts name the fields: a label beside them would push the
                // text to the trailing edge on the Mac and not show on iOS.
                TextField("Subject", text: $subject, prompt: Text("Subject"))
                    .labelsHidden()
                    .multilineTextAlignment(.leading)
                    .accessibilityLabel("Commit subject")
                    .onChange(of: subject) { _, text in
                        if text != commit.commitSubject { send(.setCommitSubject(text: text)) }
                    }
                    .disabled(commit.commitLocked)
                TextField("Description", text: $description, prompt: Text("Description (optional)"), axis: .vertical)
                    .lineLimit(3...10)
                    .labelsHidden()
                    .multilineTextAlignment(.leading)
                    .accessibilityLabel("Commit description")
                    .onChange(of: description) { _, text in
                        if text != commit.commitDescription { send(.setCommitDescription(text: text)) }
                    }
                    .disabled(commit.commitLocked)
                if commit.commitGenerateOffered { generate }
                if let error = commit.commitError {
                    ErrorRow(error).font(TypeRole.meta)
                }
            }
        }
        .onAppear(perform: reload)
        .onChange(of: commit.commitWorkspace) { reload() }
        .onChange(of: commit.commitRevision) { reload() }
    }

    @ViewBuilder
    private var generate: some View {
        if let model = commit.commitGenerating {
            HStack(spacing: Space.s) {
                ProgressView().controlSize(.small)
                Text("Generating with \(model)…").foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .combine)
        } else {
            VStack(alignment: .leading, spacing: Space.xs) {
                Button("Generate", systemImage: "sparkles") { send(.generateCommitMessage) }
                    .disabled(!commit.canGenerateCommit)
                    .confirmationDialog("Replace the commit message?", isPresented: replacing, titleVisibility: .visible) {
                        Button("Replace", role: .destructive) { send(.confirmCommitGeneration(replace: true)) }
                    } message: {
                        Text("The generated subject and description take the place of what is written here.")
                    }
                if let hint = commit.commitGenerateHint {
                    Text(hint).font(TypeRole.meta).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func reload() {
        subject = commit.commitSubject
        description = commit.commitDescription
    }
}
