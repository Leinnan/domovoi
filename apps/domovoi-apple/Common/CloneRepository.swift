import App
import SwiftUI

/// Cloning a repository as a project: the sheet that asks what and where,
/// shown while the core says it is open.
struct CloneRepositorySheet: ViewModifier {
    @ObservedObject var core: Core

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(
            get: { core.view.cloneSheet.open },
            set: { if !$0 { core.update(.projectClone(action: "close", value: "")) } }
        )) {
            NavigationStack { CloneRepositoryForm(core: core) }
            #if os(macOS)
                .frame(width: 520, height: 520)
            #endif
        }
    }
}

private struct CloneRepositoryForm: View {
    @ObservedObject var core: Core
    @State private var source = ""

    private var sheet: ProjectCloneSheetView { core.view.cloneSheet }
    private var browser: FolderBrowserView { core.view.folderBrowser }

    private func act(_ action: String, _ value: String = "") {
        core.update(.projectClone(action: action, value: value))
    }

    var body: some View {
        Form {
            Section {
                TextField("Repository", text: $source, prompt: Text(verbatim: "owner/name or address"))
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.URL)
                    #endif
                    .onChange(of: source) { _, text in act("source", text) }
            } footer: {
                Text("owner/name is a repository on GitHub. Any other address is given to git as it is.")
            }
            Section {
                if !browser.parentPath.isEmpty {
                    Button { core.update(.browseFolders(path: browser.parentPath)) } label: {
                        Label("Enclosing Folder", systemImage: "arrow.turn.left.up")
                    }
                }
                if let error = browser.error {
                    Label(error, systemImage: "exclamationmark.triangle.fill").foregroundStyle(Tint.danger)
                }
                if browser.loading && browser.entries.isEmpty {
                    ProgressView().controlSize(.small)
                }
                ForEach(browser.entries, id: \.fullPath) { entry in
                    Button { core.update(.browseFolders(path: entry.fullPath)) } label: {
                        Label(entry.name, systemImage: "folder").frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            } header: {
                Text("Clone into \(browser.path)").textCase(nil).lineLimit(2).truncationMode(.head)
            }
            if !sheet.destination.isEmpty || !sheet.error.isEmpty {
                Section {
                    if !sheet.destination.isEmpty {
                        LabeledContent("New folder") {
                            Text(sheet.destination).font(TypeRole.monoSmall).lineLimit(2).truncationMode(.head)
                        }
                    }
                    if !sheet.error.isEmpty {
                        Text(sheet.error).foregroundStyle(Tint.danger)
                    }
                }
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Clone Repository")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { act("close") }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(sheet.starting ? "Starting…" : "Clone") { act("start", browser.path) }
                    .disabled(source.isEmpty || browser.path.isEmpty || browser.loading || sheet.starting)
            }
        }
        .onAppear { core.update(.browseFolders(path: browser.path)) }
    }
}

/// One clone under way, or one that did not finish, in a list of threads.
struct CloneRow: View {
    let row: ProjectCloneRowView
    let act: (String, String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                if row.running {
                    ProgressView().controlSize(.small)
                }
                Text(row.name).lineLimit(1)
                Spacer()
                Text(row.status).font(TypeRole.meta)
                    .foregroundStyle(row.running || row.error.isEmpty ? AnyShapeStyle(.secondary) : AnyShapeStyle(Tint.danger))
            }
            if !row.detail.isEmpty {
                Text(row.detail).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
            }
            if !row.error.isEmpty {
                Text(row.error).font(TypeRole.meta).foregroundStyle(.secondary).textSelection(.enabled)
            }
            HStack(spacing: Space.m) {
                if row.running {
                    Button("Cancel Clone") { act("cancel", row.projectId) }
                } else {
                    Button("Retry") { act("retry", row.projectId) }
                    Button("Remove") { act("remove", row.projectId) }
                }
            }
            .buttonStyle(.borderless)
            .font(TypeRole.meta)
        }
    }
}
