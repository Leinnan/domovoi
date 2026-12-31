import App
import SwiftUI

/// The Tags settings page: tag definitions, the default search query and the
/// tag colour suggestions. Stored on the server, shared by every paired client.
struct TagsSettingsView: View {
    @ObservedObject var core: Core
    @State private var newName = ""
    @State private var editingTag: TagSettingView?
    @State private var deletingTag: TagSettingView?
    @State private var defaultQuery = ""
    @State private var paletteText = ""

    private var settings: SettingsView { core.view.settings }

    var body: some View {
        Form {
            Section {
                if settings.tags.isEmpty {
                    Text("No tags yet. Create one to tag threads and projects.").foregroundStyle(.secondary)
                }
                ForEach(settings.tags, id: \.id) { tag in
                    HStack(spacing: 8) {
                        Circle().fill(tagHexColor(tag.color)).frame(width: 10, height: 10)
                        VStack(alignment: .leading) {
                            Text(tag.name).lineLimit(1)
                            Text("\(tag.threadCount) threads · \(tag.projectCount) projects")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Menu {
                            Button("Edit…") { editingTag = tag }
                            let others = settings.tags.filter { $0.id != tag.id }
                            if !others.isEmpty {
                                Menu("Merge Into") {
                                    ForEach(others, id: \.id) { other in
                                        Button(other.name) { core.update(.mergeTags(from: tag.id, to: other.id)) }
                                    }
                                }
                            }
                            Button("Delete…", role: .destructive) { deletingTag = tag }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                        }
                        .fixedSize()
                        .accessibilityLabel("Actions for \(tag.name)")
                    }
                }
                HStack(spacing: 8) {
                    TextField("New tag name", text: $newName)
                        .onSubmit { createTag() }
                    Button("Add", action: createTag)
                        .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            } header: {
                Text("Tags")
            } footer: {
                Text("Tags are stored on the server and shared across your devices. Threads inherit their project's tags in search. Merging moves everything onto the other tag.")
            }

            Section {
                TextField("Query (empty clears it)", text: $defaultQuery)
                    .autocorrectionDisabled()
                    .onSubmit { core.update(.setDefaultThreadQuery(query: defaultQuery)) }
                Button("Save default query") {
                    core.update(.setDefaultThreadQuery(query: defaultQuery))
                }
                .disabled(defaultQuery == settings.defaultThreadQuery)
            } header: {
                Text("Default search query")
            } footer: {
                Text("Applies to the thread list and to every search. Threads waiting on you and bots always show. Empty shows every thread; the initial query hides archived threads.")
            }

            Section("Query syntax") {
                ForEach(Array(core.view.sidebar.searchHelp.enumerated()), id: \.offset) { _, row in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(row.example).font(.system(.caption, design: .monospaced))
                        Text(row.meaning).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }

            Section {
                HStack(spacing: 6) {
                    ForEach(Array(settings.tagPalette.enumerated()), id: \.offset) { _, color in
                        Circle().fill(tagHexColor(color)).frame(width: 14, height: 14).help(color)
                    }
                }
                TextField("Comma-separated #rrggbb colours", text: $paletteText)
                    .autocorrectionDisabled()
                Button("Save colours") {
                    let colors = paletteText
                        .split(separator: ",")
                        .map { $0.trimmingCharacters(in: .whitespaces) }
                        .filter { !$0.isEmpty }
                    core.update(.setTagPalette(colors: colors))
                }
            } header: {
                Text("Tag colour suggestions")
            }
        }
        #if os(macOS)
        .formStyle(.grouped)
        #endif
        .onAppear {
            defaultQuery = settings.defaultThreadQuery
            paletteText = settings.tagPalette.joined(separator: ", ")
        }
        // Either can change from another device, or arrive after the page.
        .onChange(of: settings.defaultThreadQuery) { _, value in defaultQuery = value }
        .onChange(of: settings.tagPalette) { _, value in paletteText = value.joined(separator: ", ") }
        .sheet(isPresented: Binding(get: { editingTag != nil }, set: { if !$0 { editingTag = nil } })) {
            if let tag = editingTag {
                TagEditor(tag: tag, palette: settings.tagPalette) { name, color in
                    core.update(.updateTag(id: tag.id, name: name, color: color))
                    editingTag = nil
                } cancel: {
                    editingTag = nil
                }
            }
        }
        .confirmationDialog(
            deletingTag.map { "Delete the tag “\($0.name)”?" } ?? "",
            isPresented: Binding(get: { deletingTag != nil }, set: { if !$0 { deletingTag = nil } }),
            titleVisibility: .visible,
            presenting: deletingTag
        ) { tag in
            Button("Delete Tag", role: .destructive) { core.update(.deleteTag(id: tag.id)) }
        } message: { tag in
            Text("It comes off \(tag.threadCount) threads and \(tag.projectCount) projects.")
        }
    }

    private func createTag() {
        let name = newName.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        newName = ""
        core.update(.createTag(name: name, color: "", threadId: nil, projectId: nil))
    }
}

/// A tag's name and colour.
private struct TagEditor: View {
    let palette: [String]
    let save: (String, String) -> Void
    let cancel: () -> Void
    @State private var name: String
    @State private var color: String

    init(tag: TagSettingView, palette: [String], save: @escaping (String, String) -> Void, cancel: @escaping () -> Void) {
        // Keeping the colour it has must be a choice.
        self.palette = palette.contains(tag.color) || tag.color.isEmpty ? palette : [tag.color] + palette
        self.save = save
        self.cancel = cancel
        _name = State(initialValue: tag.name)
        _color = State(initialValue: tag.color)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Edit tag").font(.headline)
            TextField("Name", text: $name)
                .textFieldStyle(.roundedBorder)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 30))], spacing: 8) {
                ForEach(palette, id: \.self) { option in
                    Button {
                        color = option
                    } label: {
                        Circle()
                            .fill(tagHexColor(option))
                            .frame(width: 22, height: 22)
                            .overlay {
                                if option == color {
                                    Image(systemName: "checkmark").font(.caption.bold()).foregroundStyle(.white)
                                }
                            }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Colour \(option)")
                    .accessibilityAddTraits(option == color ? .isSelected : [])
                }
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel, action: cancel)
                Button("Save") { save(name.trimmingCharacters(in: .whitespaces), color) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(20)
        .frame(minWidth: 260)
        #if os(iOS)
        .presentationDetents([.medium])
        #endif
    }
}
