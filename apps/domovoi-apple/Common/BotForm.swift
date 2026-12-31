import App
import SwiftUI

/// The form that makes or changes a bot, and the editor of its persona and
/// memory, over whatever is open: the core says when.
struct BotSheets: ViewModifier {
    @ObservedObject var core: Core

    private func shown(_ isShown: Bool, close: BotAction) -> Binding<Bool> {
        Binding(get: { isShown }, set: { if !$0 { core.update(.bots(action: close)) } })
    }

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: shown(core.view.bots.form != nil, close: .closeForm)) {
                if let form = core.view.bots.form { BotFormSheet(core: core, form: form) }
            }
            .sheet(isPresented: shown(core.view.bots.editor != nil, close: .closeEditor)) {
                if let editor = core.view.bots.editor { BotEditorSheet(core: core, editor: editor) }
            }
    }
}

private struct BotFormSheet: View {
    @ObservedObject var core: Core
    let form: BotFormView
    @State private var name: String
    @State private var about = ""
    @State private var templateId = ""
    @State private var project: String
    @State private var permission: String
    @State private var mayUsePlan: Bool
    @State private var ownProjectOnly: Bool
    @State private var paused: Bool

    init(core: Core, form: BotFormView) {
        self.core = core
        self.form = form
        _name = State(initialValue: form.formName)
        _project = State(initialValue: form.formProject)
        _permission = State(initialValue: form.formPermission)
        _mayUsePlan = State(initialValue: form.formMayUsePlan)
        _ownProjectOnly = State(initialValue: form.formOwnProjectOnly)
        _paused = State(initialValue: form.formPaused)
    }

    private var isNew: Bool { form.formBotId.isEmpty }
    private var template: BotTemplateView? { core.view.bots.templates.first { $0.templateId == templateId } }

    private func send(_ action: BotAction) { core.update(.bots(action: action)) }

    var body: some View {
        NavigationStack {
            Form {
                identity
                agent
                work
                if !form.formProblem.isEmpty {
                    Label(form.formProblem, systemImage: "exclamationmark.triangle").foregroundStyle(Tint.danger)
                }
            }
            .formStyle(.grouped)
            .navigationTitle(isNew ? "New Bot" : "Bot Settings")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { send(.closeForm) }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if form.formSaving {
                        ProgressView().controlSize(.small)
                    } else {
                        Button(isNew ? "Create" : "Save", action: save)
                            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
        }
        #if os(macOS)
        .frame(width: 540, height: 600)
        #endif
        .interactiveDismissDisabled(form.formSaving || !about.isEmpty)
    }

    private var identity: some View {
        Section {
            HStack(spacing: Space.m) {
                Menu {
                    Button("Shuffle", systemImage: "dice") { send(.shuffleLook) }
                } label: {
                    BotPicture(look: form.formLook, size: 48)
                } primaryAction: {
                    send(.shuffleLook)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Another picture")
                TextField("Name", text: $name)
                    .font(.title3)
                    .onSubmit(save)
            }
            if isNew {
                TextField("What should it do?", text: $about, axis: .vertical)
                    .lineLimit(3 ... 8)
                NavigationLink {
                    BotTemplateGallery(templates: core.view.bots.templates, chosen: $templateId) { picked in
                        if name.isEmpty { name = picked.templateName }
                    }
                } label: {
                    LabeledContent("Template", value: template?.templateName ?? "None")
                }
            }
            NavigationLink("Picture") {
                Form {
                    Section {
                        BotPicture(look: form.formLook, size: 96).frame(maxWidth: .infinity)
                        Button("Shuffle", systemImage: "dice") { send(.shuffleLook) }
                    }
                    CompanionLookFields(look: Binding(get: { form.formLook }, set: { send(.setLook(look: $0)) }))
                }
                .formStyle(.grouped)
                .navigationTitle("Picture")
            }
        } footer: {
            if isNew {
                Text("It gets a folder of its own, says hello, and learns the rest by talking to you.")
            }
        }
    }

    private var agent: some View {
        Section("Agent") {
            NavigationLink {
                BotModelPicker(core: core)
            } label: {
                LabeledContent("Model", value: form.formModel?.label ?? "Choose…")
            }
            ForEach(form.formTraits, id: \.id) { trait in
                if trait.kind == "switch" {
                    Toggle(trait.label, isOn: Binding(
                        get: { trait.on },
                        set: { send(.pickOption(optionId: trait.id, value: $0 ? "true" : "false")) }
                    ))
                } else {
                    Picker(trait.label, selection: Binding(
                        get: { trait.value },
                        set: { send(.pickOption(optionId: trait.id, value: $0)) }
                    )) {
                        ForEach(trait.choices, id: \.value) { Text($0.label).tag($0.value) }
                    }
                }
            }
            if !form.formBlocked.isEmpty {
                Label(form.formBlocked, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(Tint.caution)
            }
            if form.formNewChat {
                Label("Another agent starts a new chat. Persona, memory and automations stay, and this chat is kept under Past.",
                      systemImage: "info.circle")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            if form.formAsksPlan {
                Toggle(isOn: $mayUsePlan) {
                    Text("Use my Claude plan for its scheduled work")
                    Text("Otherwise work nobody started by hand needs an API key.")
                }
            }
        }
    }

    private var work: some View {
        Section("Work") {
            Picker("Permissions", selection: $permission) {
                ForEach(form.formPermissions, id: \.value) { Text($0.label).tag($0.value) }
            }
            Picker("Linked project", selection: $project) {
                ForEach(form.formProjects, id: \.value) { Text($0.label).tag($0.value) }
            }
            if !project.isEmpty {
                Toggle("Start work only in this project", isOn: $ownProjectOnly)
            }
            if !isNew {
                Toggle(isOn: $paused) {
                    Text("Paused")
                    Text("Its automations and background work don't run.")
                }
            }
        }
    }

    private func save() {
        send(.saveForm(name: name, about: about, templateId: templateId, projectId: project, runtimeMode: permission,
                       mayUsePlan: mayUsePlan, ownProjectOnly: ownProjectOnly, paused: paused))
    }
}

/// The composer's own list of models, for a bot.
private struct BotModelPicker: View {
    @ObservedObject var core: Core
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            if let form = core.view.bots.form {
                ModelList(choices: ModelChoices(form, search: core.view.composer), update: { core.update($0) }) {
                    core.update(.bots(action: .pickModel(option: $0)))
                    dismiss()
                }
                .padding(Space.gutter)
            }
        }
        .navigationTitle("Model")
    }
}

/// What a bot can start from, by what it is for.
struct BotTemplateGallery: View {
    let templates: [BotTemplateView]
    @Binding var chosen: String
    let picked: (BotTemplateView) -> Void
    @Environment(\.dismiss) private var dismiss

    private var categories: [String] {
        templates.reduce(into: []) { if !$0.contains($1.templateCategory) { $0.append($1.templateCategory) } }
    }

    var body: some View {
        Form {
            Section {
                Button("None") {
                    chosen = ""
                    dismiss()
                }
            }
            ForEach(categories, id: \.self) { category in
                Section(category) {
                    ForEach(templates.filter { $0.templateCategory == category }, id: \.templateId) { template in
                        Button {
                            chosen = template.templateId
                            picked(template)
                            dismiss()
                        } label: {
                            row(template)
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(chosen == template.templateId ? .isSelected : [])
                    }
                }
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Templates")
    }

    private func row(_ template: BotTemplateView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack {
                Text(template.templateName).fontWeight(.medium)
                Spacer(minLength: 0)
                if chosen == template.templateId { Image(systemName: "checkmark").foregroundStyle(.tint) }
            }
            Text(template.templateSummary).font(.callout).foregroundStyle(.secondary)
            if !template.templateSample.isEmpty {
                Text(template.templateSample)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .cardSurface()
            }
            if !template.templateAutomation.isEmpty {
                Label("\(template.templateAutomation), off until you turn it on", systemImage: "calendar.badge.clock")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if !template.templateNeeds.isEmpty {
                Label("Needs \(template.templateNeeds)", systemImage: "wrench.and.screwdriver")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .contentShape(Rectangle())
    }
}

private struct BotEditorSheet: View {
    @ObservedObject var core: Core
    let editor: BotEditorView
    @State private var text: String

    init(core: Core, editor: BotEditorView) {
        self.core = core
        self.editor = editor
        _text = State(initialValue: editor.editorText)
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: Space.s) {
                if !editor.editorProblem.isEmpty {
                    Label(editor.editorProblem, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(Tint.danger)
                        .textSelection(.enabled)
                }
                TextEditor(text: $text).font(.body.monospaced())
            }
            .padding(Space.gutter)
            .navigationTitle(editor.editorMemory ? "Memory" : "Persona")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { core.update(.bots(action: .closeEditor)) }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { core.update(.bots(action: .saveEditor(text: text))) }
                        .disabled(editor.editorSaving || text == editor.editorText)
                }
            }
        }
        #if os(macOS)
        .frame(width: 600, height: 520)
        #endif
        .interactiveDismissDisabled(text != editor.editorText)
    }
}
