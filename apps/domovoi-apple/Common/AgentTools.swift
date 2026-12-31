import App
import SwiftUI

/// The MCP servers and skill switches every agent gets, for all projects or
/// for one. The core owns the lists and what is saved; a sensitive value is
/// typed here and goes no further than the save.
struct AgentToolsSection: View {
    @ObservedObject var core: Core

    private var tools: ToolsView { core.view.settings.tools }
    private var connected: Bool { core.view.connection.state == "connected" }

    private func act(_ action: String, _ name: String = "", _ value: String = "") {
        core.update(.agentTools(action: action, name: name, value: value))
    }

    var body: some View {
        Group {
            if !connected {
                Section { Text("Connect to the server to manage its tools.").foregroundStyle(.secondary) }
            } else if !tools.supported {
                Section { Text("Update Domovoi on this server to manage its tools.").foregroundStyle(.secondary) }
            } else {
                Section {
                    Picker("Settings for", selection: Binding(get: { tools.scope }, set: { act("scope", "", $0) })) {
                        ForEach(tools.scopes, id: \.value) { Text($0.label).tag($0.value) }
                    }
                }
                servers
                skills
            }
        }
        .onAppear { core.update(.loadSettings(section: "tools")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "tools")) }
        }
    }

    private var servers: some View {
        Section {
            if !tools.loaded {
                HStack(spacing: Space.s) {
                    ProgressView().controlSize(.small)
                    Text("Loading tools…").foregroundStyle(.secondary)
                }
            }
            ForEach(tools.servers, id: \.name) { row in
                ToolServerRow(row: row, act: act)
            }
            HStack(spacing: Space.m) {
                Button("Add Server…") { act("add") }
                Button("Import…") { act("import") }
                    .help("List the servers Claude, Codex and OpenCode have on this machine")
            }
            .buttonStyle(.borderless)
        } header: {
            Text("MCP Servers")
        } footer: {
            Text("Every agent gets these servers at its next turn, and asks before it uses their tools as it does for others. A thread can switch them for itself.")
        }
    }

    @ViewBuilder private var skills: some View {
        if !tools.skills.isEmpty {
            Section {
                ForEach(tools.skills, id: \.name) { row in
                    HStack {
                        Toggle(isOn: Binding(get: { row.enabled }, set: { act("skill", row.name, $0 ? "on" : "off") })) {
                            ToolLabel(name: row.name, detail: row.detail)
                        }
                        if row.switchedHere {
                            Button("Use Default") { act("skill", row.name, "default") }
                                .buttonStyle(.borderless).font(TypeRole.meta)
                        }
                    }
                }
            } header: {
                Text("Skills")
            } footer: {
                Text("A skill that is off is hidden from Claude, Codex, OpenCode and Pi. Other agents have no switch for skills.")
            }
        }
    }
}

private struct ToolLabel: View {
    let name: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text(name)
            if !detail.isEmpty {
                Text(detail).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(2)
            }
        }
    }
}

private struct ToolServerRow: View {
    let row: ToolServerRowView
    let act: (String, String, String) -> Void
    @State private var confirmRemove = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Toggle(isOn: Binding(get: { row.enabled }, set: { act("switch", row.name, $0 ? "on" : "off") })) {
                ToolLabel(name: row.name, detail: row.detail)
            }
            HStack(spacing: Space.m) {
                if row.inherited {
                    Text("From all projects").foregroundStyle(.secondary)
                }
                if row.switchedHere {
                    Button("Use Default") { act("switch", row.name, "default") }
                }
                if row.editable {
                    Button("Edit…") { act("edit", row.name, "") }
                    Button("Remove…", role: .destructive) { confirmRemove = true }
                }
                if !row.authLabel.isEmpty {
                    Text(row.authLabel)
                        .foregroundStyle(row.auth == "signedIn" ? AnyShapeStyle(.secondary) : AnyShapeStyle(Tint.caution))
                }
                // While one is under way its own block has the buttons.
                if row.signIn.map({ !$0.waiting && !$0.error.isEmpty }) ?? true {
                    if row.auth == "required" || row.auth == "expired" {
                        Button("Sign In") { act("signIn", row.name, "") }
                    } else if row.auth == "signedIn" {
                        Button("Sign Out") { act("signOut", row.name, "") }
                    }
                }
            }
            .buttonStyle(.borderless)
            .font(TypeRole.meta)
            if let signIn = row.signIn {
                ToolSignIn(name: row.name, signIn: signIn, act: act)
            }
        }
        .confirmationDialog("Remove \(row.name)?", isPresented: $confirmRemove) {
            Button("Remove", role: .destructive) { act("remove", row.name, "") }
        } message: {
            Text("Its saved values are deleted from the server.")
        }
    }
}

/// A sign-in under way or just failed.
private struct ToolSignIn: View {
    let name: String
    let signIn: ToolSignInView
    let act: (String, String, String) -> Void
    @State private var address = ""

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if !signIn.error.isEmpty {
                Text(signIn.error).font(TypeRole.meta).foregroundStyle(Tint.danger)
            }
            if signIn.waiting {
                if let url = URL(string: signIn.url) {
                    Link(destination: url) { Label("Open Sign-In Page", systemImage: "safari") }
                }
                Text("The sign-in returns to the server's machine. From another device the browser ends on a page it cannot open: copy its address and paste it here.")
                    .font(TypeRole.meta).foregroundStyle(.secondary)
                TextField("Address", text: $address, prompt: Text("Address the browser ended on"))
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.URL)
                    #endif
            } else if signIn.error.isEmpty {
                ProgressView().controlSize(.small)
            }
            HStack(spacing: Space.m) {
                if signIn.waiting {
                    Button("Complete Sign-In") { act("completeSignIn", name, address) }
                        .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                Button(signIn.waiting || signIn.error.isEmpty ? "Cancel" : "Dismiss") { act("cancelSignIn", name, "") }
            }
            .font(TypeRole.meta)
        }
        // The link too: a plain one in a form row hands its tap to the row.
        .buttonStyle(.borderless)
        .onChange(of: signIn.url) { address = "" }
    }
}

/// The editor and the import list of `AgentToolsSection`, put on the form
/// that holds it.
struct AgentToolsSheets: ViewModifier {
    @ObservedObject var core: Core

    private var tools: ToolsView { core.view.settings.tools }

    private func act(_ action: String, _ name: String = "") {
        core.update(.agentTools(action: action, name: name, value: ""))
    }

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(
            get: { tools.editor != nil || tools.importOpen },
            set: { if !$0 { closeAll() } }
        )) {
            NavigationStack {
                if let editor = tools.editor {
                    ToolEditor(editor: editor, connected: core.view.connection.state == "connected", update: { core.update($0) })
                        .id(editor.id)
                } else {
                    ToolImportList(tools: tools, act: act)
                }
            }
            #if os(macOS)
            .frame(minWidth: 520, minHeight: 480)
            #endif
        }
    }

    /// One close takes away the editor, the next the list under it.
    private func closeAll() {
        if tools.editor != nil { act("close") }
        if tools.importOpen { act("close") }
    }
}

private struct ToolImportList: View {
    let tools: ToolsView
    let act: (String, String) -> Void

    var body: some View {
        Form {
            Section {
                if tools.importing {
                    ProgressView().controlSize(.small)
                } else if tools.imports.isEmpty {
                    Text("Claude, Codex and OpenCode have no other servers on this machine.").foregroundStyle(.secondary)
                }
                ForEach(tools.imports, id: \.name) { row in
                    HStack {
                        VStack(alignment: .leading, spacing: Space.xs) {
                            ToolLabel(name: row.name, detail: row.detail)
                            Text(row.from).font(TypeRole.meta).foregroundStyle(.secondary)
                            if !row.unsupported.isEmpty {
                                Text(row.unsupported).font(TypeRole.meta).foregroundStyle(Tint.caution)
                            }
                        }
                        Spacer()
                        Button("Import…") { act("import", row.name) }
                            .disabled(!row.unsupported.isEmpty)
                    }
                }
            } footer: {
                Text("The agents' own files stay as they are. Values that look secret are not copied: you enter them.")
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Import MCP Servers")
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Done") { act("close", "") } }
        }
    }
}

private struct ToolEditor: View {
    private struct Row: Identifiable {
        let id = UUID()
        var name: String
        var value: String
        var sensitive: Bool
        var saved: Bool
    }

    let editor: ToolEditorView
    let connected: Bool
    let update: (Event) -> Void

    @State private var name: String
    @State private var kind: String
    @State private var command: String
    @State private var args: String
    @State private var url: String
    @State private var clientID: String
    @State private var rows: [Row]

    init(editor: ToolEditorView, connected: Bool, update: @escaping (Event) -> Void) {
        self.editor = editor
        self.connected = connected
        self.update = update
        _name = State(initialValue: editor.name)
        _kind = State(initialValue: editor.kind)
        _command = State(initialValue: editor.command)
        _args = State(initialValue: editor.args)
        _url = State(initialValue: editor.url)
        _clientID = State(initialValue: editor.oauthClientId)
        _rows = State(initialValue: editor.variables.map {
            Row(name: $0.name, value: $0.value, sensitive: $0.sensitive, saved: $0.saved)
        })
    }

    var body: some View {
        Form {
            if !editor.notes.isEmpty {
                Section {
                    ForEach(editor.notes, id: \.self) { Label($0, systemImage: "info.circle").font(TypeRole.meta) }
                }
            }
            Section {
                plain("Name", $name, prompt: "files")
                Picker("Reached by", selection: $kind) {
                    Text("Command").tag("stdio")
                    Text("Address").tag("http")
                }
                if kind == "http" {
                    plain("Address", $url, prompt: "https://example.com/mcp")
                    plain("OAuth Client ID", $clientID, prompt: "Optional")
                } else {
                    plain("Command", $command, prompt: "npx")
                }
            } footer: {
                if kind == "http" {
                    Text("A client ID is only for a server that asks for a sign-in and registers no apps by itself.")
                }
            }
            if kind != "http" {
                Section {
                    TextEditor(text: $args)
                        .font(TypeRole.monoSmall)
                        .frame(minHeight: 66)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .accessibilityLabel("Arguments")
                } header: {
                    Text("Arguments")
                } footer: {
                    Text("One a line.")
                }
            }
            Section {
                ForEach($rows) { $row in
                    VStack(alignment: .leading, spacing: Space.s) {
                        HStack {
                            plain("Name", $row.name, prompt: kind == "http" ? "Authorization" : "API_KEY")
                            Button(role: .destructive) { rows.removeAll { $0.id == row.id } } label: {
                                Image(systemName: "minus.circle")
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel("Remove \(row.name)")
                        }
                        if row.sensitive {
                            SecureField("Value", text: $row.value, prompt: Text(row.saved ? "Saved on the server (type to replace)" : "Required"))
                        } else {
                            plain("Value", $row.value, prompt: "")
                        }
                        Toggle("Sensitive", isOn: $row.sensitive)
                    }
                }
                Button(kind == "http" ? "Add Header" : "Add Variable") {
                    rows.append(Row(name: "", value: "", sensitive: true, saved: false))
                }
                .buttonStyle(.borderless)
            } header: {
                Text(kind == "http" ? "Headers" : "Environment Variables")
            } footer: {
                Text(editor.valuesNote)
            }
            if !editor.error.isEmpty {
                Section { Text(editor.error).foregroundStyle(Tint.danger) }
            }
        }
        .formStyle(.grouped)
        .navigationTitle(editor.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { update(.agentTools(action: "close", name: "", value: "")) }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(editor.saving ? "Saving…" : "Save") { save() }
                    .disabled(!connected || editor.saving)
            }
        }
    }

    private func save() {
        update(.saveToolServer(draft: ToolServerDraft(
            name: name, kind: kind, command: command, args: args, url: url,
            oauthClientId: clientID,
            variables: rows.map {
                ToolVariableDraft(name: $0.name, value: $0.value, sensitive: $0.sensitive, saved: $0.saved)
            })))
    }

    private func plain(_ title: String, _ text: Binding<String>, prompt: String) -> some View {
        TextField(title, text: text, prompt: Text(verbatim: prompt))
            .autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.never)
            #endif
    }
}

/// The sheets a thread's menu opens, as one modifier: the pages that hold
/// them are near the most the compiler type-checks in one expression.
struct ThreadMenuSheets: ViewModifier {
    let move: ThreadMoveView?
    let tools: ThreadToolsView?
    let send: (Event) -> Void

    func body(content: Content) -> some View {
        content
            .modifier(ThreadMoveSheet(move: move, send: send))
            .modifier(ThreadToolsSheet(tools: tools, send: send))
    }
}

/// A thread's own switches for the servers and skills of its agent.
private struct ThreadToolsSheet: ViewModifier {
    let tools: ThreadToolsView?
    let send: (Event) -> Void

    private func act(_ action: String, _ name: String = "", _ value: String = "") {
        send(.threadTools(action: action, name: name, value: value))
    }

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(get: { tools?.open == true }, set: { if !$0 { act("close") } })) {
            if let tools {
                NavigationStack {
                    Form {
                        if !tools.error.isEmpty {
                            Section { Text(tools.error).foregroundStyle(Tint.danger) }
                        } else if !tools.loaded {
                            Section { ProgressView().controlSize(.small) }
                        } else {
                            Section {
                                if tools.servers.isEmpty {
                                    Text("None. Add them in Settings, under Tools.").foregroundStyle(.secondary)
                                }
                                rows(tools.servers, "server")
                            } header: {
                                Text("MCP Servers")
                            } footer: {
                                Text("A change reaches the agent at its next turn.")
                            }
                            if !tools.skills.isEmpty {
                                Section("Skills") { rows(tools.skills, "skill") }
                            }
                        }
                    }
                    .formStyle(.grouped)
                    .navigationTitle("Tools")
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Done") { act("close") } }
                    }
                }
                .frame(idealWidth: 460, idealHeight: 420)
                .presentationDetents([.medium, .large])
            }
        }
    }

    private func rows(_ rows: [ThreadToolRowView], _ kind: String) -> some View {
        ForEach(rows, id: \.name) { row in
            Picker(selection: Binding(get: { row.choice }, set: { act(kind, row.name, $0) })) {
                Text(row.defaultLabel).tag("default")
                Text("On").tag("on")
                Text("Off").tag("off")
            } label: {
                ToolLabel(name: row.name, detail: row.detail)
            }
        }
    }
}
