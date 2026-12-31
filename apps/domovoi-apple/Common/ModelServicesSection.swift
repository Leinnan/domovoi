import App
import SwiftUI

/// The model services on this server: other APIs Codex and Claude Code can
/// run on (DeepSeek, Z.ai, a server you host). The list, each agent's
/// default and the presets that open the editor; the core owns the editor,
/// its checks and what stops a draft being saved.
struct ModelServicesSection: View {
    @ObservedObject var core: Core

    private var services: ModelServicesView { core.view.settings.services }
    private var connected: Bool { core.view.connection.state == "connected" }

    var body: some View {
        Section {
            if !services.loaded && connected {
                HStack(spacing: Space.s) {
                    ProgressView().controlSize(.small)
                    Text("Loading services…").foregroundStyle(.secondary)
                }
            }
            ForEach(services.services, id: \.id) { row in
                ServiceRow(row: row, connected: connected, update: { core.update($0) })
            }
            if !services.services.isEmpty {
                ForEach(services.defaults, id: \.driver) { slot in
                    DefaultServicePicker(slot: slot, update: { core.update($0) })
                        .disabled(!connected)
                }
            }
            HStack(spacing: Space.s) {
                Button(services.detecting ? "Detecting oMLX…" : "Detect oMLX") {
                    core.update(.detectLocalModelServices)
                }
                .disabled(!connected || services.detecting)
                if services.detecting {
                    ProgressView().controlSize(.small)
                }
            }
            if !services.detectMessage.isEmpty {
                Text(services.detectMessage)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            }
            ForEach(services.detected, id: \.id) { detected in
                DetectedServiceRow(row: detected, connected: connected, update: { core.update($0) })
            }
            Menu("Add Service") {
                ForEach(services.presets.filter { !$0.selfHosted }, id: \.id) { preset in
                    Button(preset.label) {
                        core.update(.startServiceDraft(presetId: preset.id, serviceId: ""))
                    }
                }
                Section("On your own server") {
                    ForEach(services.presets.filter(\.selfHosted), id: \.id) { preset in
                        Button(preset.label) {
                            core.update(.startServiceDraft(presetId: preset.id, serviceId: ""))
                        }
                    }
                }
            }
            .disabled(!connected || services.presets.isEmpty)
        } header: {
            Text("Model Services")
        } footer: {
            Text("Run Codex and Claude Code on another API. A service's models join the model picker; new work uses an agent's default, and any conversation can choose another. Detect oMLX probes port 8000 and non-secret ~/.omlx/settings.json only when tapped. Keys are kept on the server, and prompts and project content go to the service you choose.")
        }
        .onAppear { core.update(.loadModelServices) }
    }
}

private struct DetectedServiceRow: View {
    let row: DetectedServiceView
    let connected: Bool
    let update: (Event) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(alignment: .firstTextBaseline) {
                Text("\(row.label) (\(row.baseUrl))").font(TypeRole.sectionHeader)
                if !row.source.isEmpty {
                    Text("from \(row.source)").font(TypeRole.meta).foregroundStyle(.secondary)
                }
            }
            Text(detailLine).font(TypeRole.meta).foregroundStyle(.secondary)
            if row.configuredServiceId.isEmpty {
                Button("Add \(row.label)") {
                    update(.startDetectedServiceDraft(detectedId: row.id))
                }
                .buttonStyle(.borderless)
                .font(TypeRole.meta)
                .disabled(!connected)
            } else if row.newModelsCount > 0 {
                Button(row.newModelsCount == 1 ? "Sync 1 New Model" : "Sync \(row.newModelsCount) New Models") {
                    update(.startDetectedServiceDraft(detectedId: row.id))
                }
                .buttonStyle(.borderless)
                .font(TypeRole.meta)
                .disabled(!connected)
            } else {
                Text("Already added.").font(TypeRole.meta).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, Space.xs)
    }

    private var detailLine: String {
        if !row.note.isEmpty { return row.note }
        if row.modelCount == 0 { return "No chat or vision models listed yet." }
        let models = row.modelCount == 1 ? "1 model" : "\(row.modelCount) models"
        return row.loadedModelCount > 0 ? "\(models), \(row.loadedModelCount) loaded." : "\(models) available."
    }
}

extension View {
    /// Shows the model service editor while the core has one open. Put it
    /// on the form that holds `ModelServicesSection`.
    func modelServiceEditor(core: Core) -> some View {
        modifier(ModelServiceEditorSheet(core: core))
    }
}

private struct ModelServiceEditorSheet: ViewModifier {
    @ObservedObject var core: Core

    func body(content: Content) -> some View {
        let editor = core.view.settings.services.editor
        content.sheet(isPresented: Binding(
            get: { editor != nil },
            set: { if !$0 { core.update(.cancelServiceDraft) } }
        )) {
            if let editor = core.view.settings.services.editor {
                NavigationStack {
                    ServiceEditor(editor: editor, connected: core.view.connection.state == "connected", update: { core.update($0) })
                        .id(editor.serviceId + "\u{1F}" + editor.title)
                }
                #if os(macOS)
                .frame(minWidth: 520, minHeight: 560)
                #endif
            }
        }
    }
}

/// One saved service: its agents' state, key, models and balance.
private struct ServiceRow: View {
    let row: ServiceRowView
    let connected: Bool
    let update: (Event) -> Void
    @State private var confirmRemove = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(alignment: .firstTextBaseline) {
                Text(row.label).font(TypeRole.sectionHeader)
                if !row.presetLabel.isEmpty && row.presetLabel != row.label {
                    Text(row.presetLabel).font(TypeRole.meta).foregroundStyle(.secondary)
                }
            }
            ForEach(row.agents, id: \.driver) { agent in
                HStack(spacing: Space.xs) {
                    Image(systemName: symbol(agent.status))
                        .foregroundStyle(tint(agent.status))
                    Text(agent.agent)
                    Text(state(agent)).foregroundStyle(.secondary)
                    if agent.isDefault {
                        Text("Default").font(TypeRole.badge).foregroundStyle(.secondary)
                    }
                }
                .font(TypeRole.meta)
                .accessibilityElement(children: .combine)
            }
            Text(keyLine).font(TypeRole.meta).foregroundStyle(.secondary)
            if let balance = row.balance {
                if balance.observed || balance.refreshing || balance.issue.isEmpty {
                    Text(balanceLine(balance)).font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if !balance.issue.isEmpty {
                    Text(balance.issue).font(TypeRole.meta).foregroundStyle(Tint.caution)
                }
            }
            if let usage = row.usage {
                if usage.observed || usage.refreshing || usage.issue.isEmpty {
                    Text(usageLine(usage)).font(TypeRole.meta).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !usage.issue.isEmpty {
                    Text(usage.issue).font(TypeRole.meta).foregroundStyle(Tint.caution)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if row.presetUpdated {
                Text("Its preset has changed since it was added: edit it to compare.")
                    .font(TypeRole.meta).foregroundStyle(.secondary)
            }
            HStack(spacing: Space.m) {
                Button(row.testing ? "Testing…" : "Test") { update(.testModelService(id: row.id)) }
                    .disabled(!connected || row.testing)
                Button("Edit…") { update(.startServiceDraft(presetId: "", serviceId: row.id)) }
                    .disabled(!connected)
                if let balance = row.balance {
                    Button("Refresh Balance") { update(.refreshServiceBalance(id: row.id)) }
                        .disabled(!connected || balance.refreshing)
                }
                if let usage = row.usage {
                    Button("Refresh Usage") { update(.refreshServiceUsage(id: row.id)) }
                        .disabled(!connected || usage.refreshing)
                }
                Spacer()
                Button("Remove", role: .destructive) { confirmRemove = true }
                    .disabled(!connected)
            }
            .buttonStyle(.borderless)
            .font(TypeRole.meta)
        }
        .padding(.vertical, Space.xs)
        .confirmationDialog("Remove \(row.label)?", isPresented: $confirmRemove) {
            Button("Remove", role: .destructive) { update(.removeModelService(id: row.id)) }
        } message: {
            Text("Its key is deleted from the server. Conversations that ran on it can't continue.")
        }
    }

    private var keyLine: String {
        let key = row.keySaved ? "API key saved on the server." : (row.keyRequired ? "No API key saved." : "No API key needed.")
        let models = row.models.map { $0.label.isEmpty ? $0.id : $0.label }.joined(separator: ", ")
        return models.isEmpty ? key : "\(key) Models: \(models)."
    }

    private func state(_ agent: ServiceAgentView) -> String {
        switch agent.status {
        case "ready": return agent.checked.isEmpty ? "ready" : "ready · checked \(agent.checked)"
        case "failed": return agent.message.isEmpty ? "last test failed" : agent.message
        case "unavailable": return agent.message
        default: return "not tested"
        }
    }

    private func symbol(_ status: String) -> String {
        switch status {
        case "ready": return "checkmark.circle.fill"
        case "failed", "unavailable": return "exclamationmark.triangle.fill"
        default: return "circle.dashed"
        }
    }

    private func tint(_ status: String) -> Color {
        switch status {
        case "ready": return Tint.success
        case "failed", "unavailable": return Tint.caution
        default: return .secondary
        }
    }

    private func balanceLine(_ b: ProviderBalanceView) -> String {
        if b.refreshing { return "Reading the balance…" }
        guard b.observed else { return "Balance not read yet." }
        let amounts = b.amounts.map { "\($0.currency) \($0.total)" }.joined(separator: ", ")
        let when = b.checked.isEmpty ? "" : (b.checked == "now" ? " · checked now" : " · checked \(b.checked) ago")
        return "Balance: \(amounts.isEmpty ? "none reported" : amounts)\(when)"
    }

    private func usageLine(_ usage: ProviderPlanUsageView) -> String {
        if usage.refreshing && !usage.observed { return "Reading plan usage…" }
        guard usage.observed else { return "Plan usage not read yet." }
        if usage.windows.isEmpty {
            return "No GLM Coding Plan usage was reported for this key."
        }
        var parts: [String] = []
        if !usage.plan.isEmpty { parts.append("Plan: \(usage.plan)") }
        for window in usage.windows {
            var line = "\(window.label) \(window.percent) used"
            if !window.resets.isEmpty {
                line += window.resets == "now" ? " · resets now" : " · resets \(window.resets)"
            }
            parts.append(line)
        }
        if let allowance = usage.mcpTools {
            parts.append("\(allowance.label) \(allowance.percent) used")
        }
        if !usage.checked.isEmpty {
            parts.append(usage.checked == "now" ? "checked now" : "checked \(usage.checked) ago")
        }
        return parts.joined(separator: " · ")
    }
}

/// Which service an agent's new work runs on. A choice that can't be made
/// yet (its service has not passed a test) is listed with the reason.
private struct DefaultServicePicker: View {
    let slot: ServiceDefaultView
    let update: (Event) -> Void

    var body: some View {
        Picker("New \(slot.agent) work runs on", selection: Binding(
            get: { slot.serviceId },
            set: { id in
                guard id != slot.serviceId,
                      slot.choices.contains(where: { $0.serviceId == id && $0.enabled }) else { return }
                update(.setDefaultModelService(driver: slot.driver, serviceId: id))
            }
        )) {
            ForEach(slot.choices, id: \.serviceId) { choice in
                Text(choice.enabled || choice.serviceId == slot.serviceId ? choice.label : "\(choice.label) (\(choice.reason))")
                    .tag(choice.serviceId)
                    .selectionDisabled(!choice.enabled && choice.serviceId != slot.serviceId)
            }
        }
    }
}

/// A new service from a preset, or a saved one being changed. The fields
/// are kept here while typing and handed to the core with the action that
/// needs them; the key never goes further than that action.
private struct ServiceEditor: View {
    let editor: ServiceEditorView
    let connected: Bool
    let update: (Event) -> Void

    @State private var label: String
    @State private var useClaude: Bool
    @State private var claudeUrl: String
    @State private var claudeAuth: String
    @State private var claudeModel: String
    @State private var claudeSmallModel: String
    @State private var useCodex: Bool
    @State private var codexUrl: String
    @State private var models: String
    @State private var key = ""
    @Environment(\.openURL) private var openURL

    init(editor: ServiceEditorView, connected: Bool, update: @escaping (Event) -> Void) {
        self.editor = editor
        self.connected = connected
        self.update = update
        _label = State(initialValue: editor.label)
        _useClaude = State(initialValue: editor.useClaude)
        _claudeUrl = State(initialValue: editor.claudeUrl)
        _claudeAuth = State(initialValue: editor.claudeAuth.isEmpty ? "bearer" : editor.claudeAuth)
        _claudeModel = State(initialValue: editor.claudeModel)
        _claudeSmallModel = State(initialValue: editor.claudeSmallModel)
        _useCodex = State(initialValue: editor.useCodex)
        _codexUrl = State(initialValue: editor.codexUrl)
        _models = State(initialValue: Self.text(editor.models))
    }

    var body: some View {
        Form {
            Section {
                TextField("Name", text: $label)
                if !editor.description.isEmpty {
                    Text(editor.description).font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if !editor.docsUrl.isEmpty, let url = URL(string: editor.docsUrl) {
                    Link("Documentation", destination: url).font(TypeRole.meta)
                }
            }
            Section {
                Toggle("Claude Code", isOn: $useClaude)
                if useClaude {
                    urlField("Address", text: $claudeUrl, prompt: "https://api.example.com/anthropic")
                    Picker("Key sent as", selection: $claudeAuth) {
                        Text("Authorization: Bearer").tag("bearer")
                        Text("x-api-key").tag("apiKey")
                    }
                    plainField("Main model", text: $claudeModel, prompt: "Model id")
                    plainField("Background model", text: $claudeSmallModel, prompt: "Blank: the main model")
                }
            } header: {
                Text("Anthropic-compatible API")
            } footer: {
                if useClaude {
                    Text("The background model runs Claude Code's quick tasks and its subagents.")
                }
            }
            Section("Responses API") {
                Toggle("Codex", isOn: $useCodex)
                if useCodex {
                    urlField("Address", text: $codexUrl, prompt: "https://api.example.com/v1")
                }
            }
            Section {
                TextEditor(text: $models)
                    .font(TypeRole.monoSmall)
                    .frame(minHeight: 88)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
                    .accessibilityLabel("Models")
                HStack(spacing: Space.m) {
                    if useClaude {
                        Button("List Claude Code Models") { send(.discoverServiceModels(driver: "claudeAgent", key: typedKey)) }
                    }
                    if useCodex {
                        Button("List Codex Models") { send(.discoverServiceModels(driver: "codex", key: typedKey)) }
                    }
                }
                .buttonStyle(.borderless)
                .disabled(!connected || editor.discovering)
                if editor.discovering {
                    ProgressView().controlSize(.small)
                }
                if !editor.discoverMessage.isEmpty {
                    Text(editor.discoverMessage).font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if !editor.discovered.isEmpty {
                    Text("Listed: " + editor.discovered.map(\.id).joined(separator: ", "))
                        .font(TypeRole.meta).foregroundStyle(.secondary)
                    let missing = editor.discovered.filter { !$0.inDraft }.map(\.id)
                    if !missing.isEmpty {
                        Button(missing.count == 1 ? "Add 1 Listed Model" : "Add \(missing.count) Listed Models") {
                            send(.addDiscoveredServiceModels(ids: missing))
                        }
                        .buttonStyle(.borderless)
                    }
                }
            } header: {
                Text("Models")
            } footer: {
                Text("One a line: the model id, or id = Name.")
            }
            Section {
                SecureField("API key", text: $key, prompt: Text(keyPrompt))
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
                if !editor.keyUrl.isEmpty, let url = URL(string: editor.keyUrl) {
                    Link("Get a key", destination: url).font(TypeRole.meta)
                }
                Button(editor.testing ? "Testing…" : "Test Connection") { send(.testServiceDraft(key: typedKey)) }
                    .disabled(!connected || editor.testing)
                if editor.keySaved {
                    Button("Remove Saved Key", role: .destructive) { send(.saveServiceDraft(key: "")) }
                        .disabled(!connected || editor.saving)
                }
            } header: {
                Text("API Key")
            } footer: {
                Text(editor.note + " A test sends each agent's smallest request, which may cost a token or two.")
            }
            if showsStatus {
                Section("Status") {
                    ForEach(editor.problems, id: \.self) { problem in
                        Label(problem, systemImage: "info.circle").foregroundStyle(.secondary)
                    }
                    if editor.movesConversations {
                        Label("Saving changes the address or Claude Code's models: conversations started on this service before can't continue.", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(Tint.caution)
                    }
                    if !editor.error.isEmpty {
                        Label(editor.error, systemImage: "xmark.octagon").foregroundStyle(Tint.danger)
                    }
                    ForEach(editor.checks, id: \.driver) { check in
                        Label("\(check.agent): \(check.message)", systemImage: check.ok ? "checkmark.circle.fill" : "xmark.circle.fill")
                            .foregroundStyle(check.ok ? Tint.success : Tint.danger)
                    }
                }
                .font(TypeRole.meta)
            }
        }
        .formStyle(.grouped)
        .navigationTitle(editor.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .onChange(of: editor.models) { _, now in models = Self.text(now) }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { update(.cancelServiceDraft) }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(editor.saving ? "Saving…" : "Save") { send(.saveServiceDraft(key: typedKey)) }
                    .disabled(!connected || editor.saving)
            }
        }
    }

    private var showsStatus: Bool {
        !editor.problems.isEmpty || editor.movesConversations || !editor.error.isEmpty || !editor.checks.isEmpty
    }

    private var keyPrompt: String {
        if editor.keySaved { return "Saved on the server (type to replace)" }
        return editor.credentialPolicy == "optional" ? "Optional" : "Required"
    }

    private var typedKey: String? {
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// The fields as typed, then `action`.
    private func send(_ action: Event) {
        let fields: [(String, String)] = [
            ("label", label),
            ("useClaude", useClaude ? "true" : "false"),
            ("claudeUrl", claudeUrl),
            ("claudeAuth", claudeAuth),
            ("claudeModel", claudeModel),
            ("claudeSmallModel", claudeSmallModel),
            ("useCodex", useCodex ? "true" : "false"),
            ("codexUrl", codexUrl),
        ]
        for (field, value) in fields {
            update(.editServiceDraft(field: field, value: value))
        }
        update(.setServiceDraftModels(models: Self.drafts(models, known: editor.models)))
        update(action)
    }

    private func urlField(_ title: String, text: Binding<String>, prompt: String) -> some View {
        TextField(title, text: text, prompt: Text(prompt))
            .autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.never)
            .keyboardType(.URL)
            #endif
    }

    private func plainField(_ title: String, text: Binding<String>, prompt: String) -> some View {
        TextField(title, text: text, prompt: Text(prompt))
            .autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.never)
            #endif
    }

    /// One model a line: `id`, or `id = Name` when it has a name of its own.
    static func text(_ models: [ServiceModelRowView]) -> String {
        models.map { $0.label.isEmpty || $0.label == $0.id ? $0.id : "\($0.id) = \($0.label)" }
            .joined(separator: "\n")
    }

    /// The typed lines back as models, keeping what the text does not show
    /// (agents, window, reasoning levels) for ids the draft already had.
    static func drafts(_ text: String, known: [ServiceModelRowView]) -> [ServiceModelDraft] {
        text.split(whereSeparator: \.isNewline).compactMap { raw in
            let line = raw.trimmingCharacters(in: .whitespaces)
            guard !line.isEmpty else { return nil }
            let parts = line.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            let id = parts[0]
            let name = parts.count > 1 ? parts[1] : ""
            let kept = known.first { $0.id == id }
            return ServiceModelDraft(
                id: id,
                label: name,
                agents: kept?.agents ?? [],
                contextWindow: kept?.contextWindow ?? 0,
                reasoningEfforts: kept?.reasoningEfforts ?? [])
        }
    }
}
