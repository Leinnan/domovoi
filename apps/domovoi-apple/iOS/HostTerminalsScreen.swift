import App
import SwiftUI
import UIKit

/// The server's Terminals workspace on iPhone: every terminal it keeps —
/// the threads' terminals and standalone shells — found again after
/// detaching. A shell opened from another device starts in watch mode; an
/// explicit Take Control writes to it. The screen draws from the shared
/// core emulator, the way the thread's terminals do.
struct HostTerminalsScreen: View {
    @ObservedObject var core: Core
    /// Where the navigation stack can go (a thread's terminal opens there).
    var open: ((Screen) -> Void)? = nil
    @State private var name = ""
    @State private var cwd = ""
    @State private var typing = false
    @State private var renaming: String?
    /// A standalone shell's screen, pushed over the list.
    @State private var detail = false
    /// A new or reopened shell was requested; push into it when selected.
    @State private var awaitingNew = false
    @State private var selectedBefore: String?
    /// The shell a destructive confirmation is open about.
    @State private var stopping: WorkspaceTerminalEntryView?
    @State private var removing: WorkspaceTerminalEntryView?
    /// The screen's text in a sheet, to select part of it.
    @State private var selecting: String?
    /// 11 points at the default text size, following the user's setting.
    @ScaledMetric(relativeTo: .caption) private var baseSize: CGFloat = 11
    /// The terminal's own text size, on top of the system's (Larger / Smaller Text).
    @AppStorage("terminalTextScale") private var textScale: Double = 1
    private var fontSize: CGFloat { baseSize * textScale }
    private let inset = Space.tight

    private var workspace: WorkspaceTerminalsView { core.view.workspaceTerminals }
    private var selected: WorkspaceTerminalEntryView? {
        workspace.entries.first(where: { $0.selected })
    }
    private var screen: TerminalScreenView? { workspace.screens.first }

    private var cell: CGSize { MevTerminalFont.cellSize(for: MevTerminalFont.font(size: fontSize)) }

    var body: some View {
        content
            .navigationTitle("Terminals")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { actionsMenu }
            .onChange(of: workspace.selected) { _, next in
                if awaitingNew, let next, next != selectedBefore {
                    awaitingNew = false
                    detail = true
                }
                selectedBefore = next
            }
            .confirmationDialog("Stop this shell?", isPresented: asking($stopping), presenting: stopping) { entry in
                Button("Stop Shell", role: .destructive) { core.update(.workspaceStop(terminalId: entry.id)) }
            } message: { entry in
                Text("“\(entry.name)” and its processes end. Its record stays on the server.")
            }
            .confirmationDialog("Remove this shell's record?", isPresented: asking($removing), presenting: removing) { entry in
                Button("Remove", role: .destructive) {
                    core.update(.workspaceRemove(terminalId: entry.id))
                    if selected?.id == entry.id { detail = false }
                }
            } message: { entry in
                Text("The record of “\(entry.name)” is deleted from the server.")
            }
            .alert("Rename Terminal", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
                TextField("Terminal name", text: Binding(get: { renaming ?? "" }, set: { renaming = $0 }))
                Button("Cancel", role: .cancel) { renaming = nil }
                Button("Rename") {
                    let label = (renaming ?? "").trimmingCharacters(in: .whitespaces)
                    if !label.isEmpty, let entry = selected {
                        core.update(.workspaceRename(terminalId: entry.id, label: label))
                    }
                    renaming = nil
                }
            }
            .sheet(item: Binding(get: { selecting.map(WorkspaceSelectableText.init) }, set: { selecting = $0?.text })) { item in
                SelectTextSheet(text: item.text)
            }
    }

    @ViewBuilder
    private var content: some View {
        if !workspace.asked {
            ContentUnavailableView("Terminals", systemImage: "terminal", description: Text("Asking the server for its terminals…"))
        } else if !workspace.available {
            ContentUnavailableView(
                "Needs a newer server",
                systemImage: "terminal",
                description: Text("Update the server to see and keep shells here.")
            )
        } else {
            list
        }
    }

    @ViewBuilder
    private var actionsMenu: some View {
        Menu {
            if let entry = selected, let screen {
                if entry.running {
                    if screen.watching {
                        Button("Take Control", systemImage: "hand.tap") {
                            typing = false
                            core.update(.workspaceTakeControl(terminalId: entry.id))
                        }
                    } else {
                        Button("Watch", systemImage: "eye") { core.update(.workspaceWatch(terminalId: entry.id)) }
                    }
                    Button("Detach", systemImage: "eject") {
                        core.update(.workspaceDetach(terminalId: entry.id))
                        detail = false
                    }
                    Button("Stop Shell", systemImage: "stop.circle", role: .destructive) {
                        stopping = entry
                    }
                } else {
                    Button("Open Fresh Shell", systemImage: "terminal") {
                        awaitingNew = true
                        selectedBefore = workspace.selected
                        core.update(.workspaceReopenFresh(terminalId: entry.id))
                    }
                    Button("Remove", systemImage: "trash", role: .destructive) {
                        removing = entry
                    }
                }
                Button("Copy Screen", systemImage: "doc.on.doc") { Platform.copy(screen.plainText) }
                Button("Select Text…", systemImage: "selection.pin.in.out") { selecting = screen.plainText }
                Button("Rename…", systemImage: "pencil") { renaming = entry.name }
                Section("Text Size") {
                    Button("Larger", systemImage: "textformat.size.larger") { textScale = min(2, textScale + 0.15) }
                        .disabled(textScale >= 2)
                    Button("Smaller", systemImage: "textformat.size.smaller") { textScale = max(0.6, textScale - 0.15) }
                        .disabled(textScale <= 0.6)
                    if textScale != 1 { Button("Default", systemImage: "arrow.counterclockwise") { textScale = 1 } }
                }
            }
        } label: { Image(systemName: "ellipsis.circle") }
            .accessibilityLabel("Terminal actions")
            .disabled(selected == nil)
    }

    private func asking(_ entry: Binding<WorkspaceTerminalEntryView?>) -> Binding<Bool> {
        Binding(get: { entry.wrappedValue != nil }, set: { if !$0 { entry.wrappedValue = nil } })
    }

    private var list: some View {
        List {
            Section("New shell") {
                TextField("Name (optional)", text: $name)
                TextField("Starting directory (optional)", text: $cwd)
                Button("New Terminal") {
                    let trimmedName = name.trimmingCharacters(in: .whitespaces)
                    let trimmedCwd = cwd.trimmingCharacters(in: .whitespaces)
                    awaitingNew = true
                    selectedBefore = workspace.selected
                    core.update(.workspaceDraft(name: trimmedName, cwd: trimmedCwd))
                    core.update(.workspaceNewTerminal)
                    name = ""
                    cwd = ""
                }
                .disabled(!workspace.available)
            }
            Section("Terminals") {
                if workspace.entries.isEmpty {
                    Text("No terminals on this server yet.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
                ForEach(workspace.entries, id: \.id) { entry in
                    row(entry)
                }
            }
        }
        .navigationDestination(isPresented: $detail) {
            if let screen {
                screenView(screen)
                    .navigationTitle(selected?.name ?? "Terminal")
                    .navigationBarTitleDisplayMode(.inline)
            } else {
                ContentUnavailableView("No terminal", systemImage: "terminal", description: Text("Pick a shell in the list."))
            }
        }
    }

    @ViewBuilder
    private func row(_ entry: WorkspaceTerminalEntryView) -> some View {
        if let threadId = entry.threadId {
            // The thread's own terminal: opening it goes to the thread,
            // where the conversation and the terminal live together.
            Button {
                core.update(.workspaceOpenThreadTerminal(threadId: threadId, terminalId: entry.id))
                open?(.thread(threadId))
                open?(.terminal)
            } label: {
                rowLabel(entry)
            }
            .foregroundStyle(.primary)
        } else {
            Button {
                core.update(.workspaceSelect(terminalId: entry.id))
                detail = true
            } label: {
                rowLabel(entry)
            }
            .foregroundStyle(.primary)
        }
    }

    private func rowLabel(_ entry: WorkspaceTerminalEntryView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.s) {
                Circle().fill(entry.running ? Tint.success : Color.secondary)
                    .frame(width: Size.dot, height: Size.dot)
                Text(entry.name).font(TypeRole.rowTitle).lineLimit(1)
                if let title = entry.title, !title.isEmpty {
                    Text(title).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            HStack(spacing: Space.s) {
                if entry.threadId != nil {
                    Text("thread").font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if !entry.running {
                    let ended = entry.restored ? "restored" : entry.exitCode.map { "ended (\($0))" } ?? "ended"
                    Text(ended).font(TypeRole.meta).foregroundStyle(.secondary)
                } else if entry.open && entry.watching {
                    Text("watching").font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if let agent = entry.agent {
                    Text(agent.label).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                }
                if !entry.subtitle.isEmpty {
                    Text(entry.subtitle).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                        .truncationMode(.head)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    /// The selected terminal's screen, below the list.
    @ViewBuilder
    private func screenView(_ screen: TerminalScreenView) -> some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                MevTerminalGridView(model: MevTerminalGridModel(screen), fontSize: MevTerminalFont.clamp(fontSize), focused: typing, inset: inset) { rows, cols in
                    resize(rows, cols, screen)
                }
                // The grid measures when it appears: again for another
                // terminal, or one taken over from watching.
                .id("\(screen.id) \(screen.watching)")
                TerminalKeyInput(active: $typing, cellHeight: cell.height, readOnly: screen.watching || screen.exited) { key, text, ctrl, alt in
                    core.update(.workspaceKey(key: key, text: text, ctrl: ctrl, alt: alt))
                } paste: { text in
                    core.update(.workspacePaste(text: text))
                } scroll: { lines in
                    core.update(.workspaceScroll(lines: Int32(lines)))
                }
                .frame(width: geo.size.width, height: geo.size.height)
                if screen.scrollbackOffset > 0 {
                    Button {
                        core.update(.workspaceScroll(lines: -Int32(screen.scrollbackOffset)))
                    } label: {
                        Label("\(screen.scrollbackOffset) of \(max(screen.scrollbackMax, screen.scrollbackOffset)) lines back", systemImage: "arrow.down.to.line")
                            .font(TypeRole.meta.weight(.medium))
                            .padding(.horizontal, Space.m)
                            .frame(minHeight: Size.chip)
                            .glassChip()
                    }
                    .buttonStyle(.plain)
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                    .accessibilityLabel("Back to the live screen")
                }
                if screen.watching && !screen.exited {
                    HStack(spacing: Space.s) {
                        Text("Watching").font(TypeRole.meta)
                        Button("Take Control") {
                            if let entry = selected {
                                typing = false
                                core.update(.workspaceTakeControl(terminalId: entry.id))
                            }
                        }
                        .font(TypeRole.meta.weight(.semibold))
                        .buttonStyle(.borderless)
                    }
                    .padding(.horizontal, Space.m)
                    .frame(minHeight: Size.chip)
                    .glassChip()
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                }
                if screen.exited {
                    HStack(spacing: Space.s) {
                        Text(screen.hasSavedScreen ? "Last saved screen" : screen.restored ? "Ended after server restart" : "Shell ended").font(TypeRole.meta)
                        Button("Open Fresh Shell") {
                            if let entry = selected {
                                awaitingNew = true
                                selectedBefore = workspace.selected
                                core.update(.workspaceReopenFresh(terminalId: entry.id))
                            }
                        }
                        .font(TypeRole.meta.weight(.semibold))
                        .buttonStyle(.borderless)
                    }
                    .padding(.horizontal, Space.m)
                    .frame(minHeight: Size.chip)
                    .glassChip()
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                }
            }
            .clipped()
        }
    }

    private func resize(_ rows: Int, _ cols: Int, _ screen: TerminalScreenView) {
        guard !screen.watching else { return }
        // A phone's smallest: what the shell can still be read in.
        let cols = UInt32(max(20, cols)), rows = UInt32(max(4, rows))
        guard cols != screen.cols || rows != screen.rows else { return }
        core.update(.workspaceResize(terminalId: screen.id, rows: rows, cols: cols))
    }
}

private struct WorkspaceSelectableText: Identifiable {
    let text: String
    var id: String { text }
}
