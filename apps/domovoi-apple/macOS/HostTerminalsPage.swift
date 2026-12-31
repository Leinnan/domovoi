import App
import SwiftUI

/// The server's Terminals workspace: every terminal it keeps (the threads'
/// terminals and standalone shells), found again after detaching. A shell
/// opens in watch mode here; Take Control writes to it.
struct HostTerminalsPage: View {
    @ObservedObject var core: Core
    @State private var name = ""
    @State private var cwd = ""
    @State private var renaming: String?
    /// The shell a question is open about, kept should the selection move.
    @State private var stopping: WorkspaceTerminalEntryView?
    @State private var removing: WorkspaceTerminalEntryView?

    private var workspace: WorkspaceTerminalsView { core.view.workspaceTerminals }
    private var selected: WorkspaceTerminalEntryView? { workspace.entries.first { $0.selected } }

    var body: some View {
        Group {
            if !workspace.asked {
                ContentUnavailableView("Terminals", systemImage: "terminal", description: Text("Asking the server for its terminals…"))
            } else if !workspace.available {
                ContentUnavailableView("Needs a Newer Server", systemImage: "terminal", description: Text("Update the server to see and keep shells here."))
            } else {
                HSplitView {
                    sidebar.frame(minWidth: 200, idealWidth: 260, maxWidth: 380, maxHeight: .infinity)
                    detail.frame(minWidth: 280, maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .navigationTitle("Terminals")
        .onAppear { core.update(.openHostTerminals) }
        // Nobody looks at the screens any more: the server stops sending them.
        .onDisappear { core.update(.closeHostTerminals) }
        .confirmationDialog("Stop this shell?", isPresented: asking($stopping), presenting: stopping) { entry in
            Button("Stop Shell", role: .destructive) { core.update(.workspaceStop(terminalId: entry.id)) }
        } message: { entry in
            Text("“\(entry.name)” and its processes end. Its record stays on the server.")
        }
        .confirmationDialog("Remove this shell's record?", isPresented: asking($removing), presenting: removing) { entry in
            Button("Remove", role: .destructive) { core.update(.workspaceRemove(terminalId: entry.id)) }
        } message: { entry in
            Text("The record of “\(entry.name)” is deleted from the server.")
        }
    }

    private func asking(_ entry: Binding<WorkspaceTerminalEntryView?>) -> Binding<Bool> {
        Binding(get: { entry.wrappedValue != nil }, set: { if !$0 { entry.wrappedValue = nil } })
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: Space.s) {
                TextField("Name (optional)", text: $name).onSubmit(create)
                TextField("Starting directory (optional)", text: $cwd).onSubmit(create)
                Button("New Terminal", systemImage: "plus", action: create)
            }
            .textFieldStyle(.roundedBorder)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.m)
            Divider()
            List {
                ForEach(workspace.entries, id: \.id) { entry in
                    Button { open(entry) } label: { HostTerminalRow(entry: entry) }
                        .buttonStyle(.plain)
                        .listRowBackground(
                            RoundedRectangle(cornerRadius: Radius.chip)
                                .fill(entry.selected ? Color.accentColor.opacity(0.2) : Color.clear)
                        )
                        .accessibilityAddTraits(entry.selected ? [.isSelected] : [])
                }
            }
            .overlay {
                if workspace.entries.isEmpty {
                    Text("No terminals on this server yet.").font(TypeRole.meta).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func create() {
        core.update(.workspaceDraft(name: name.trimmingCharacters(in: .whitespaces), cwd: cwd.trimmingCharacters(in: .whitespaces)))
        TerminalFocus.requested = true
        core.update(.workspaceNewTerminal)
        name = ""
        cwd = ""
    }

    private func open(_ entry: WorkspaceTerminalEntryView) {
        renaming = nil
        if let threadId = entry.threadId {
            // It lives with its conversation: the thread opens, with it on top.
            core.update(.workspaceOpenThreadTerminal(threadId: threadId, terminalId: entry.id))
        } else {
            TerminalFocus.requested = true
            core.update(.workspaceSelect(terminalId: entry.id))
        }
    }

    @ViewBuilder private var detail: some View {
        if let entry = selected, let screen = workspace.screens.first(where: { $0.id == entry.id }) {
            VStack(spacing: 0) {
                actions(entry, screen)
                Divider()
                TerminalScreen(screen: screen, input: .workspace(core, terminalId: entry.id))
            }
        } else {
            ContentUnavailableView("No Terminal", systemImage: "terminal", description: Text("Pick one in the list, or start a new one."))
        }
    }

    private func actions(_ entry: WorkspaceTerminalEntryView, _ screen: TerminalScreenView) -> some View {
        HStack(spacing: Space.s) {
            Text(entry.name).font(TypeRole.rowTitle).lineLimit(1)
            if entry.running, screen.watching {
                Text("Watching").badgeCapsule().foregroundStyle(.secondary)
            }
            Spacer(minLength: Space.s)
            if entry.running {
                if screen.watching {
                    Button("Take Control") {
                        TerminalFocus.requested = true
                        core.update(.workspaceTakeControl(terminalId: entry.id))
                    }
                    .help("Type into this shell")
                } else {
                    Button("Watch") { core.update(.workspaceWatch(terminalId: entry.id)) }
                        .help("Keep it on screen without typing into it")
                }
                Button("Detach") { core.update(.workspaceDetach(terminalId: entry.id)) }
                    .help("Put it away here; the shell keeps running")
                Button("Stop…") { stopping = entry }
            } else {
                Button("Open Fresh Shell") {
                    TerminalFocus.requested = true
                    core.update(.workspaceReopenFresh(terminalId: entry.id))
                }
                Button("Remove…") { removing = entry }
            }
            Button { renaming = entry.name } label: { Image(systemName: "pencil").font(IconRole.pencil) }
                .buttonStyle(.icon)
                .help("Rename terminal")
                .accessibilityLabel("Rename \(entry.name)")
                .popover(isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
                    RenameTerminalForm(name: Binding(get: { renaming ?? "" }, set: { renaming = $0 })) { label in
                        core.update(.workspaceRename(terminalId: entry.id, label: label))
                        renaming = nil
                    } cancel: { renaming = nil }
                }
        }
        .controlSize(.small)
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
    }
}

private struct HostTerminalRow: View {
    let entry: WorkspaceTerminalEntryView

    private var state: String? {
        if !entry.running {
            return entry.restored ? "restored" : entry.exitCode.map { "ended (\($0))" } ?? "ended"
        }
        return entry.open && entry.watching ? "watching" : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                Circle().fill(entry.running ? Tint.success : Color.secondary).frame(width: Size.dot, height: Size.dot)
                    .accessibilityLabel(entry.running ? "Running" : "Ended")
                Text(entry.name).font(TypeRole.rowTitle).lineLimit(1)
                if let title = entry.title, !title.isEmpty {
                    Text(title).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            HStack(spacing: Space.s) {
                if entry.threadId != nil { Text("thread") }
                if let state { Text(state) }
                if let agent = entry.agent { Text(agent.label) }
                Text(entry.subtitle).lineLimit(1).truncationMode(.head)
            }
            .font(TypeRole.meta)
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .help(entry.subtitle)
    }
}
