import App
import SwiftUI

/// A provider instance being edited, or added (`instanceId` empty).
struct ProviderEditing: Identifiable {
    let id: String
    var edit: ProviderInstanceEdit
    let methods: [ChoiceView]
    let builtIn: Bool
    let hasKey: Bool

    /// The editor of `provider`'s settings as they are.
    static func of(_ p: ProviderView) -> ProviderEditing {
        let c = p.config
        return ProviderEditing(
            id: p.instanceId,
            edit: ProviderInstanceEdit(instanceId: p.instanceId, driver: p.driver, displayName: c.displayName, enabled: p.enabled, authMethod: c.authMethod,
                                       apiKey: "", gcpProject: c.gcpProject, gcpLocation: c.gcpLocation, binaryPath: c.binaryPath, configDir: c.configDir),
            methods: c.authMethods, builtIn: c.builtIn, hasKey: c.hasApiKey)
    }

    /// A new Antigravity instance: an API key or Vertex (the Google sign-in is the built-in one's).
    static func newAntigravity() -> ProviderEditing {
        ProviderEditing(
            id: "new",
            edit: ProviderInstanceEdit(instanceId: "", driver: "antigravity", displayName: "", enabled: true, authMethod: "gemini-api-key",
                                       apiKey: "", gcpProject: "", gcpLocation: "", binaryPath: "", configDir: ""),
            methods: [ChoiceView(value: "gemini-api-key", label: "Gemini API key"), ChoiceView(value: "agent-platform", label: "Agent Platform (Vertex AI)")],
            builtIn: false, hasKey: false)
    }

    /// Another Claude account, in a folder of its own on the server's machine.
    static func newClaude() -> ProviderEditing {
        ProviderEditing(
            id: "new-claude",
            edit: ProviderInstanceEdit(instanceId: "", driver: "claudeAgent", displayName: "", enabled: true, authMethod: "",
                                       apiKey: "", gcpProject: "", gcpLocation: "", binaryPath: "", configDir: ""),
            methods: [], builtIn: false, hasKey: false)
    }

    var isClaude: Bool { edit.driver == "claudeAgent" }

    var title: String {
        if edit.instanceId.isEmpty { return isClaude ? "New Claude Account" : "New Antigravity Account" }
        return "Edit \(edit.displayName.isEmpty ? edit.instanceId : edit.displayName)"
    }
}

/// A provider's sign-in, managed runtime and settings, inside its section of
/// the providers settings.
struct ProviderSetupRows: View {
    let provider: ProviderView
    let update: (Event) -> Void
    let edit: (ProviderEditing) -> Void
    /// Shows the Terminals workspace, once the core has the sign-in's terminal open there.
    let openTerminal: () -> Void
    @State private var redirect = ""
    @State private var signingOut = false
    @State private var confirmRemoveRuntime = false

    var body: some View {
        let s = provider.signIn
        if let choice = provider.subscriptionChoice { SubscriptionChoiceCard(choice: choice, send: update) }
        if provider.canAuthenticate && !provider.signedIn {
            if s.busy {
                if !s.url.isEmpty, let url = URL(string: s.url) {
                    Link(destination: url) { Label("Open Google Sign-In", systemImage: "safari") }
                }
                if s.takesRedirect {
                    // Google returns to the server's machine: from another device, paste where it went.
                    HStack {
                        TextField("Redirect URL from the browser", text: $redirect)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            .keyboardType(.URL)
                            #endif
                        // Borderless: in a form row a plain button takes the whole row's tap.
                        Button("Paste") { if let text = Platform.pasteboardText() { redirect = text } }
                            .buttonStyle(.borderless)
                    }
                    Button("Continue") {
                        update(.completeProviderSignIn(instanceId: provider.instanceId, callbackUrl: redirect))
                        redirect = ""
                    }
                    .disabled(redirect.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                Button("Cancel Sign-In", role: .cancel) { update(.cancelProviderSignIn(instanceId: provider.instanceId)) }
            } else if !provider.signInMethods.isEmpty {
                ForEach(provider.signInMethods, id: \.value) { method in
                    Button("Sign In: \(method.label)") {
                        update(.startProviderSignIn(instanceId: provider.instanceId, method: method.value))
                    }
                }
            } else {
                Button(provider.config.authMethod.hasPrefix("oauth") ? "Sign In with Google" : "Connect") {
                    update(.startProviderSignIn(instanceId: provider.instanceId, method: ""))
                }
            }
        }
        if !s.message.isEmpty && s.phase != "idle" {
            Text(s.message).font(TypeRole.meta).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
        if !s.terminalId.isEmpty {
            Button("Open Terminal") {
                update(.openProviderSignInTerminal(instanceId: provider.instanceId))
                openTerminal()
            }
        }
        if !provider.signOut.isEmpty {
            Button("Sign Out…", role: .destructive) { signingOut = true }
                .confirmationDialog("Sign out?", isPresented: $signingOut) {
                    Button("Sign Out", role: .destructive) { update(.signOutProvider(instanceId: provider.instanceId)) }
                } message: {
                    Text(provider.signOut)
                }
        }
        if provider.canInstall { runtime }
        if provider.config.editable {
            Button("Edit Settings…") { edit(.of(provider)) }
        }
        ProviderSwitchRows(provider: provider, update: update)
    }

    /// Domovoi's own install of the agent: offered when none is found, or to update the one it made.
    @ViewBuilder private var runtime: some View {
        let i = provider.install
        if i.busy {
            ProgressView(value: i.progress > 0 ? Double(i.progress) / 1000 : nil) {
                Text(i.message.isEmpty ? "Installing…" : i.message)
            } currentValueLabel: {
                Text(i.progressLabel)
            }
            Button("Cancel Install", role: .cancel) { update(.cancelProviderInstall(instanceId: provider.instanceId)) }
        } else {
            if !i.installedVersion.isEmpty {
                LabeledContent("Installed runtime", value: i.installedVersion)
            }
            if provider.version.isEmpty || i.updateAvailable {
                Button(i.updateAvailable ? "Update to \(i.offeredVersion)" : "Install Runtime") {
                    update(.installProvider(instanceId: provider.instanceId))
                }
            }
            if i.canRemove {
                Button("Remove Runtime", role: .destructive) { confirmRemoveRuntime = true }
                    .confirmationDialog("Remove Antigravity runtime?", isPresented: $confirmRemoveRuntime, titleVisibility: .visible) {
                        Button("Remove Runtime", role: .destructive) { update(.removeProviderInstall(instanceId: provider.instanceId)) }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text("Removes the downloaded runtime. Your Google sign-in and thread history are kept.")
                    }
            }
            if !i.message.isEmpty && i.phase != "idle" && i.phase != "succeeded" {
                Text(i.message).font(TypeRole.meta).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// Whether a provider is on, whether the sessions of its terminal CLI are
/// imported as threads, and the removal of those already imported (counted
/// first, then asked about in place).
struct ProviderSwitchRows: View {
    let provider: ProviderView
    let update: (Event) -> Void

    private var id: String { provider.instanceId }

    var body: some View {
        // Off, the server leaves the provider's CLI alone and runs nothing on it.
        // Not changeable when the server was started without it: its message says so.
        Toggle("Enabled", isOn: Binding(get: { provider.enabled }, set: { update(.setProviderEnabled(instanceId: id, enabled: $0)) }))
            .disabled(!provider.canSwitch)
        if provider.hasSessionImport {
            Toggle("Import Terminal Sessions", isOn: Binding(get: { provider.importsSessions }, set: { update(.setProviderSessionImport(instanceId: id, enabled: $0)) }))
                .disabled(!provider.enabled)
            let imported = provider.imported
            if imported.counted {
                Text(question(imported)).font(TypeRole.meta).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                if imported.removable > 0 {
                    Button("Remove", role: .destructive) { update(.removeImportedSessions(instanceId: id, includeContinued: false)) }
                }
                if imported.continued > 0 {
                    Button("Remove All, Continued Too", role: .destructive) { update(.removeImportedSessions(instanceId: id, includeContinued: true)) }
                }
                Button("Cancel", role: .cancel) { update(.dismissImportedSessions(instanceId: id)) }
            } else {
                Button("Remove Imported Sessions…", role: .destructive) { update(.countImportedSessions(instanceId: id)) }
                    .disabled(imported.busy)
                if !imported.notice.isEmpty {
                    Text(imported.notice).font(TypeRole.meta).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func question(_ imported: ImportedSessionsView) -> String {
        let sessions = imported.removable == 1 ? "1 imported session" : "\(imported.removable) imported sessions"
        if imported.removable == 0 && imported.continued == 0 { return "There are no imported sessions to remove." }
        if imported.continued == 0 { return "Remove \(sessions)? They can't be brought back." }
        return "Remove \(sessions)? \(imported.continued) more that you continued here can be kept. Removed sessions can't be brought back."
    }
}

/// An instance's settings: an Antigravity one's sign-in method and
/// credentials, or a Claude account's folder.
struct ProviderInstanceEditor: View {
    @State var editing: ProviderEditing
    let update: (Event) -> Void
    let done: () -> Void

    private var method: String { editing.edit.authMethod }
    private var usesKey: Bool { method == "gemini-api-key" || method == "agent-platform" }
    private var usesProject: Bool { method == "oauth-business" || method == "agent-platform" }
    private var isNew: Bool { editing.edit.instanceId.isEmpty }

    var body: some View {
        Form {
            if !editing.builtIn {
                TextField("Name", text: $editing.edit.displayName, prompt: Text(editing.isClaude ? "Claude (work)" : "Antigravity (work)"))
            }
            if editing.isClaude {
                Section {
                    TextField("Folder", text: $editing.edit.configDir, prompt: Text("Automatic"))
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                } footer: {
                    Text("Where this account keeps its sign-in, settings, skills and sessions on the server's machine (CLAUDE_CONFIG_DIR).")
                }
            } else {
                Picker("Sign-in method", selection: $editing.edit.authMethod) {
                    ForEach(editing.methods, id: \.value) { Text($0.label).tag($0.value) }
                }
            }
            if usesKey {
                SecureField("API key", text: $editing.edit.apiKey, prompt: Text(editing.hasKey ? "Saved (type to replace)" : (method == "agent-platform" ? "Optional" : "Required")))
            }
            if usesProject {
                TextField("GCP project", text: $editing.edit.gcpProject, prompt: Text("my-project-id"))
                TextField("GCP location", text: $editing.edit.gcpLocation, prompt: Text("us-central1"))
            }
            if !editing.isClaude {
                TextField("Binary path", text: $editing.edit.binaryPath, prompt: Text("Automatic"))
            }
            Toggle("Enabled", isOn: $editing.edit.enabled)
            if !isNew && !editing.builtIn {
                Button("Remove This Instance", role: .destructive) {
                    update(.removeProviderInstance(instanceId: editing.edit.instanceId))
                    done()
                }
            }
        }
        .formStyle(.grouped)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: done) }
            ToolbarItem(placement: .confirmationAction) {
                Button(isNew ? "Add" : "Save") {
                    update(.saveProviderInstance(edit: editing.edit))
                    done()
                }
                .disabled(
                    (isNew && method == "gemini-api-key" && editing.edit.apiKey.isEmpty)
                        || (method == "oauth-business" && (editing.edit.gcpProject.trimmingCharacters(in: .whitespaces).isEmpty || editing.edit.gcpLocation.trimmingCharacters(in: .whitespaces).isEmpty))
                        || (method == "agent-platform" && !editing.hasKey && editing.edit.apiKey.trimmingCharacters(in: .whitespaces).isEmpty && (editing.edit.gcpProject.trimmingCharacters(in: .whitespaces).isEmpty || editing.edit.gcpLocation.trimmingCharacters(in: .whitespaces).isEmpty))
                )
            }
        }
    }
}
