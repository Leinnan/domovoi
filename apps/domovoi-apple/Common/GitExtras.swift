import App
import SwiftUI

/// A changed file in the Git view, with its change opened underneath. The
/// core owns whether it is open and loads its lines only when it is.
struct GitChangedFileRow: View {
    let file: ChangedFileView
    let diff: GitFileDiffView?
    let setExpanded: (Bool) -> Void
    let retry: () -> Void
    var root: String = ""
    var isLocal: Bool = false
    var wraps: Bool = false
    var onOpenInFiles: (() -> Void)? = nil
    var onOpenWide: (() -> Void)? = nil
    var onAskLine: ((DiffLineView) -> Void)? = nil
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onFetchLfs: (() -> Void)? = nil

    private var expanded: Bool { diff?.expanded ?? false }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { setExpanded(!expanded) } label: {
                HStack(spacing: Space.s) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.caption2.bold())
                        .foregroundStyle(.secondary)
                        .frame(width: Size.chevron)
                        .accessibilityHidden(true)
                    FileChangeRow(
                        path: file.path,
                        added: Int(file.insertions),
                        removed: Int(file.deletions),
                        oldPath: diff?.file?.oldPath,
                        change: diff?.file?.change ?? .modified
                    )
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .contextMenu {
                if let onOpenWide {
                    Button("Open in Wide View", systemImage: "arrow.up.left.and.arrow.down.right", action: onOpenWide)
                }
                if let onOpenInFiles {
                    Button("Open in Files", systemImage: "doc.text", action: onOpenInFiles)
                }
                Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(file.path) }
                if !root.isEmpty {
                    let full = (root as NSString).appendingPathComponent(file.path)
                    Button("Copy Full Path", systemImage: "doc.on.doc.fill") { Platform.copy(full) }
                    #if os(macOS)
                    if isLocal && FileManager.default.fileExists(atPath: full) {
                        Divider()
                        Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(full) }
                        Button("Open in Default App", systemImage: "arrow.up.forward.app") { LocalFileActions.openInDefaultApp(full) }
                    }
                    #endif
                }
            }
            .accessibilityLabel("\(file.path), +\(file.insertions), −\(file.deletions)")
            .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            .accessibilityHint("Shows or hides this file's changes")

            if expanded {
                Divider().padding(.top, Space.xs)
                detail
            }
        }
    }

    @ViewBuilder
    private var detail: some View {
        if let diff {
            if diff.loading {
                HStack(spacing: Space.s) {
                    ProgressView().controlSize(.small)
                    Text(diff.file == nil ? "Loading change…" : "Refreshing…")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, Space.xs)
            }
            if let error = diff.error {
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    Text(error)
                        .font(TypeRole.meta)
                        .foregroundStyle(Tint.danger)
                    Spacer(minLength: Space.s)
                    Button("Retry", systemImage: "arrow.clockwise", action: retry)
                        .controlSize(.small)
                }
                .padding(.vertical, Space.xs)
            } else if let shown = diff.file {
                if !shown.hunks.isEmpty || shown.images != nil {
                    #if os(macOS)
                    DiffFileBody(
                        file: shown,
                        onLine: onAskLine,
                        wraps: wraps,
                        onFetchLfs: onFetchLfs,
                        onOpenInFiles: onOpenInFiles,
                        onAskSelection: onAskSelection
                    )
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, Space.xs)
                    #else
                    DiffFileBody(
                        file: shown,
                        onLine: onAskLine,
                        wraps: wraps,
                        onFetchLfs: onFetchLfs,
                        onOpenInFiles: onOpenInFiles
                    )
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, Space.xs)
                    #endif
                } else if !diff.truncated {
                    Text(noLines(shown))
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, Space.s)
                }
            }
            if diff.truncated {
                Text(diff.file?.hunks.isEmpty == false
                     ? "Only part of this file's change fits; the rest is not shown."
                     : "This change is too large to show.")
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.caution)
                    .padding(.vertical, Space.xs)
            } else if !diff.loading, diff.error == nil, diff.file == nil {
                Text("No change to show.")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, Space.s)
            }
        } else {
            HStack(spacing: Space.s) {
                ProgressView().controlSize(.small)
                Text("Loading change…").font(TypeRole.meta).foregroundStyle(.secondary)
            }
            .padding(.vertical, Space.xs)
        }
    }

    private func noLines(_ file: DiffFileView) -> String {
        switch file.change {
        case .binary: "Binary file: its contents have no text diff."
        case .renamed: "Renamed without changes to its contents."
        case .added: "The added file is empty."
        case .deleted: "The deleted file was empty."
        case .modified: "No line changes to show."
        }
    }
}

/// Shared detail body for macOS sticky-header diff cards (`GitPane` and `DiffPane`).
struct GitDiffDetailBody: View {
    let diff: GitFileDiffView?
    let retry: () -> Void
    #if os(macOS)
    var wraps: Bool = false
    var onAskLine: ((DiffLineView) -> Void)? = nil
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onFetchLfs: (() -> Void)? = nil
    var onOpenInFiles: (() -> Void)? = nil
    #endif

    var body: some View {
        if let diff {
            VStack(alignment: .leading, spacing: 0) {
                if diff.loading {
                    HStack(spacing: Space.s) {
                        ProgressView().controlSize(.small)
                        Text(diff.file == nil ? "Loading change…" : "Refreshing…")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                    .padding(.horizontal, Space.m)
                    .padding(.vertical, Space.xs)
                }
                if let error = diff.error {
                    HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                        Text(error)
                            .font(TypeRole.meta)
                            .foregroundStyle(Tint.danger)
                        Spacer(minLength: Space.s)
                        Button("Retry", systemImage: "arrow.clockwise", action: retry)
                            .controlSize(.small)
                    }
                    .padding(.horizontal, Space.m)
                    .padding(.vertical, Space.s)
                } else if let shown = diff.file {
                    if !shown.hunks.isEmpty || shown.images != nil {
                        #if os(macOS)
                        DiffFileBody(
                            file: shown,
                            onLine: onAskLine,
                            wraps: wraps,
                            onFetchLfs: onFetchLfs,
                            onOpenInFiles: onOpenInFiles,
                            onAskSelection: onAskSelection
                        )
                        .frame(maxWidth: .infinity, alignment: .leading)
                        #else
                        DiffFileBody(file: shown)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        #endif
                    } else if !diff.truncated {
                        Text(noLines(shown))
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, Space.m)
                            .padding(.vertical, Space.s)
                    }
                }
                if diff.truncated {
                    Text(diff.file?.hunks.isEmpty == false
                         ? "Only part of this file's change fits; the rest is not shown."
                         : "This change is too large to show.")
                        .font(TypeRole.meta)
                        .foregroundStyle(Tint.caution)
                        .padding(.horizontal, Space.m)
                        .padding(.vertical, Space.xs)
                } else if !diff.loading, diff.error == nil, diff.file == nil {
                    Text("No change to show.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, Space.m)
                        .padding(.vertical, Space.s)
                }
            }
        } else {
            HStack(spacing: Space.s) {
                ProgressView().controlSize(.small)
                Text("Loading change…").font(TypeRole.meta).foregroundStyle(.secondary)
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
        }
    }

    private func noLines(_ file: DiffFileView) -> String {
        switch file.change {
        case .binary: "Binary file: its contents have no text diff."
        case .renamed: "Renamed without changes to its contents."
        case .added: "The added file is empty."
        case .deleted: "The deleted file was empty."
        case .modified: "No line changes to show."
        }
    }
}

/// The repository's worktrees in the git panel: which branch each has, the
/// threads working there, removing one, and making a new one.
struct WorktreesSection: View {
    let git: GitPanelView
    var projectId: String? = nil
    var threadId: String? = nil
    var isLocal: Bool = false
    var standalone: Bool = false
    let update: (Event) -> Void
    @State private var removing: Removal?
    @State private var creating = false

    private struct Removal: Identifiable {
        let worktree: WorktreeView
        let force: Bool
        var id: String { worktree.path + (force ? "!" : "") }
    }

    var body: some View {
        Group {
            if standalone {
                VStack(alignment: .leading, spacing: Space.xs) {
                    HStack {
                        Text("Worktrees")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.secondary)
                        Spacer()
                        Button { creating = true } label: {
                            Label("New", systemImage: "plus")
                                .font(.caption)
                        }
                        .buttonStyle(.borderless)
                        .disabled(git.busy || git.branches.isEmpty)
                    }
                    .padding(.horizontal, Space.m)
                    .padding(.top, Space.xs)
                    VStack(spacing: 0) {
                        ForEach(Array(git.worktrees.enumerated()), id: \.element.path) { idx, worktree in
                            worktreeRow(worktree)
                                .padding(.horizontal, Space.m)
                                .padding(.vertical, Space.s)
                            if idx + 1 < git.worktrees.count {
                                Divider().padding(.leading, Space.m)
                            }
                        }
                    }
                    .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous).strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
                    .padding(.horizontal, Space.s)
                }
            } else {
                Section {
                    ForEach(git.worktrees, id: \.path) { worktree in
                        worktreeRow(worktree)
                    }
                    Button("New Worktree…", systemImage: "plus") { creating = true }
                        .disabled(git.busy || git.branches.isEmpty)
                } header: {
                    Text("Worktrees")
                }
            }
        }
        .confirmationDialog(
            removing.map { $0.force ? "Force remove the worktree of \($0.worktree.branch)?" : "Remove the worktree of \($0.worktree.branch)?" } ?? "",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible,
            presenting: removing
        ) { removal in
            Button(removal.force ? "Force Remove" : "Remove", role: .destructive) {
                update(.removeWorktree(path: removal.worktree.path, force: removal.force))
            }
        } message: { removal in
            let threads = removal.worktree.threads.count
            Text((removal.force ? "Its folder goes, uncommitted changes included." : "Its folder goes; a worktree with changes isn't removed.")
                + (threads > 0 ? " \(threads == 1 ? "A thread works" : "\(threads) threads work") there." : ""))
        }
        .sheet(isPresented: $creating) {
            NewWorktreeSheet(branches: git.branches, current: git.branch) { base, branch in
                update(.createWorktree(base: base, branch: branch))
            }
        }
    }

    private func worktreeRow(_ worktree: WorktreeView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Image(systemName: "arrow.triangle.branch").foregroundStyle(worktree.current ? Color.accentColor : .secondary)
                .iconColumn(Size.listIcon)
            VStack(alignment: .leading, spacing: Space.xxs) {
                HStack(spacing: Space.xs) {
                    Text((worktree.branch.isEmpty || worktree.detached) ? "Detached" : worktree.branch).lineLimit(1)
                    if worktree.current {
                        Text("This thread").font(TypeRole.metaSmall.weight(.semibold)).foregroundStyle(.tint)
                    }
                    if worktree.missing {
                        Text("Missing").font(TypeRole.metaSmall.weight(.semibold)).foregroundStyle(.red)
                    }
                }
                Text(worktree.path).font(TypeRole.monoSmall).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                if !worktree.threads.isEmpty {
                    Text("^[\(worktree.threads.count) thread](inflect: true)")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .help(worktree.threads.joined(separator: "\n"))
                }
            }
            Spacer(minLength: Space.s)
            Menu {
                if !worktree.missing {
                    if let projectId {
                        Button("New Thread Here", systemImage: "plus.bubble") {
                            update(.newThreadInWorktree(
                                projectId: projectId,
                                path: worktree.path,
                                branch: (worktree.branch.isEmpty || worktree.detached) ? nil : worktree.branch
                            ))
                        }
                    }
                    if let threadId, !worktree.current {
                        Button("Move Thread Here", systemImage: "arrow.right.square") {
                            update(.moveThreadToWorktree(threadId: threadId, path: worktree.path))
                        }
                    }
                    if projectId != nil || (threadId != nil && !worktree.current) {
                        Divider()
                    }
                }
                #if os(macOS)
                if isLocal && FileManager.default.fileExists(atPath: worktree.path) {
                    Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(worktree.path) }
                    Button("Open in Terminal", systemImage: "terminal") { LocalFileActions.openInTerminal(worktree.path) }
                    Divider()
                }
                #endif
                Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(worktree.path) }
                // The open thread's own worktree isn't removed from under it.
                if !worktree.current {
                    Divider()
                    Button("Remove…", role: .destructive) { removing = Removal(worktree: worktree, force: false) }
                    Button("Force Remove…", role: .destructive) { removing = Removal(worktree: worktree, force: true) }
                }
            } label: {
                Image(systemName: "ellipsis.circle").iconGlyph().foregroundStyle(.secondary)
            }
            .iconMenu()
            .fixedSize()
            .accessibilityLabel("Worktree actions")
        }
        .accessibilityElement(children: .combine)
    }
}

/// A new worktree: the branch it starts from, and the branch it gets.
private struct NewWorktreeSheet: View {
    let branches: [String]
    let current: String?
    let create: (_ base: String, _ branch: String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var base = ""
    @State private var branch = ""

    var body: some View {
        NavigationStack {
            Form {
                Picker("Start From", selection: $base) {
                    ForEach(branches, id: \.self) { Text($0).tag($0) }
                }
                TextField("New branch (empty: check out the base)", text: $branch)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
            }
            .formStyle(.grouped)
            .navigationTitle("New Worktree")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") {
                        create(base, branch.trimmingCharacters(in: .whitespaces))
                        dismiss()
                    }
                    .disabled(base.isEmpty)
                }
            }
        }
        #if os(macOS)
        .frame(width: 420, height: 220)
        #endif
        .onAppear { base = current.flatMap { branches.contains($0) ? $0 : nil } ?? branches.first ?? "" }
    }
}

extension ScriptView {
    /// An SF Symbol for the script's kind of icon.
    var symbol: String {
        switch icon {
        case "test": "checkmark.seal"
        case "lint": "wand.and.stars"
        case "configure": "gearshape"
        case "build": "hammer"
        case "debug": "ladybug"
        default: "play"
        }
    }
}

/// The project's scripts, for the thread's toolbar: one runs in a new terminal.
struct ScriptsMenu: View {
    let scripts: [ScriptView]
    let run: (ScriptView) -> Void

    var body: some View {
        Menu {
            ForEach(scripts, id: \.id) { script in
                Button { run(script) } label: { Label(script.name, systemImage: script.symbol) }
                    .help(script.command)
            }
        } label: {
            Label("Run Script", systemImage: "play")
        }
        .help("Run a project script in a terminal")
    }
}

/// The scripts menu in a thread's toolbar, when the project has scripts. A
/// view of its own: it reads the panel, which changes with terminal output.
struct ScriptsToolbarButton: View {
    @ObservedObject var core: Core
    /// After the script starts (iOS shows the terminal).
    var ran: () -> Void = {}

    var body: some View {
        let scripts = core.view.panelGit.scripts
        if !scripts.isEmpty {
            ScriptsMenu(scripts: scripts) { script in
                core.update(.runScript(id: script.id))
                ran()
            }
        }
    }
}

/// A save that was refused because the file changed under the edit.
struct SaveConflictBar: View {
    let overwrite: () -> Void
    let reload: () -> Void

    var body: some View {
        HStack(spacing: Space.s) {
            Label("Changed on disk. Not saved.", systemImage: "exclamationmark.triangle")
                .font(TypeRole.meta)
                .foregroundStyle(Tint.caution)
            Spacer()
            Button("Reload", action: reload)
                .help("Drop your changes and show the file as it is now")
            Button("Overwrite", role: .destructive, action: overwrite)
                .help("Save your text over the file")
        }
        .padding(.horizontal, Space.s)
        .padding(.vertical, Space.xs)
    }
}

/// A file's text being changed: monospace, with Save (⌘S) and Cancel.
/// The caller keeps the text, so it knows when leaving would lose changes.
/// On iOS Save and Cancel are in the navigation bar, as in other editors;
/// on the Mac they're in a bar under the text.
struct FileEditor: View {
    @Binding var text: String
    let changed: Bool
    let save: () -> Void
    let cancel: () -> Void

    #if os(iOS)
    /// Where the text starts, editing or not: the preview pads its text by
    /// this, and the editor by this less the text view's own inset (5 pt at
    /// the sides, 8 pt above and below in UIKit), so Edit doesn't move it.
    static let inset: CGFloat = Space.m
    #endif

    var body: some View {
        #if os(iOS)
        TextEditor(text: $text)
            .font(TypeRole.code)
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .scrollContentBackground(.hidden)
            .padding(.horizontal, Self.inset - 5)
            .padding(.vertical, Self.inset - 8)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", action: save)
                        .keyboardShortcut("s")
                        .disabled(!changed)
                }
            }
        #else
        VStack(spacing: 0) {
            TextEditor(text: $text)
                .font(TypeRole.code)
                .autocorrectionDisabled()
                .scrollContentBackground(.hidden)
                .padding(Space.xs)
            Divider()
            HStack {
                if changed { Text("Edited").font(TypeRole.meta).foregroundStyle(.secondary) }
                Spacer()
                Button("Cancel", action: cancel)
                Button("Save", action: save)
                    .keyboardShortcut("s")
                    .buttonStyle(.borderedProminent)
                    .disabled(!changed)
                    .help("Save (⌘S)")
            }
            .padding(Space.s)
        }
        #endif
    }
}
