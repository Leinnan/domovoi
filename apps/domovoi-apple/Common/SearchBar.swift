import App
import SwiftUI

/// The search field with its query chips, sort picker and autocomplete keys.
/// Used in the macOS sidebar and on iOS/iPadOS.
struct SearchBarView: View {
    @ObservedObject var core: Core
    /// The suggestion the arrow keys are on.
    @Binding var highlight: Int?
    @State private var text = ""
    @State private var naming = false
    @State private var name = ""
    @FocusState private var focused: Bool
    #if os(macOS)
    @State private var leaving: Task<Void, Never>?
    #endif

    private var sidebar: SidebarView { core.view.sidebar }

    private var clearable: Bool {
        !text.isEmpty || sidebar.defaultModified || sidebar.searchChips.contains { !$0.isDefault }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !sidebar.searchChips.isEmpty || sidebar.defaultModified {
                chips
            }
            HStack(spacing: 6) {
                field
                if clearable {
                    Button {
                        text = ""
                        core.update(.clearSearch)
                    } label: {
                        Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear search")
                }
                #if os(iOS)
                if focused || !sidebar.searchSuggestions.isEmpty {
                    Button("Cancel") {
                        text = ""
                        focused = false
                        core.update(.clearSearch)
                        core.update(.setSearchFocus(on: false))
                    }
                    .font(.footnote)
                }
                #endif
            }
            if sidebar.searchActive {
                tools
            }
        }
        .padding(.horizontal, Space.s)
        .padding(.vertical, Space.xs)
        .alert("Save search", isPresented: $naming) {
            TextField("Name (optional)", text: $name)
            Button("Save") { core.update(.saveSearch(name: name.trimmingCharacters(in: .whitespaces))) }
            Button("Cancel", role: .cancel) {}
        }
        .onChange(of: sidebar.searchSuggestions.map(\.label)) { _, _ in highlight = nil }
    }

    private var field: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
                .font(.footnote)
            TextField("Search threads", text: $text)
                .textFieldStyle(.plain)
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
                .focused($focused)
                .onSubmit { submit() }
                // The core's text is taken only when the core rewrote it: an
                // echo of an older keystroke would undo what was typed since.
                .onChange(of: text) { _, value in
                    if value != sidebar.searchText {
                        core.update(.setSearch(query: value))
                    }
                }
                .onChange(of: sidebar.searchTextRevision) { _, _ in text = sidebar.searchText }
                .onAppear { text = sidebar.searchText }
                .onKeyPress(.downArrow) { move(1) }
                .onKeyPress(.upArrow) { move(-1) }
                .onKeyPress(.tab) {
                    let items = sidebar.searchSuggestions
                    guard !items.isEmpty else { return .ignored }
                    acceptSuggestion(items[min(highlight ?? 0, items.count - 1)], core: core)
                    return .handled
                }
                .onKeyPress(.escape) {
                    if clearable {
                        text = ""
                        core.update(.clearSearch)
                    } else {
                        focused = false
                        core.update(.setSearchFocus(on: false))
                    }
                    return .handled
                }
                // The quick switcher also returns to a field that kept focus
                // while a thread was opened.
                .simultaneousGesture(TapGesture().onEnded { core.update(.setSearchFocus(on: true)) })
                .onChange(of: focused) { _, value in focusChanged(value) }
        }
    }

    private var chips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                ForEach(Array(sidebar.searchChips.enumerated()), id: \.offset) { index, chip in
                    Button {
                        core.update(.removeSearchChip(index: UInt32(index)))
                    } label: {
                        HStack(spacing: 3) {
                            if !chip.color.isEmpty {
                                Circle().fill(tagHexColor(chip.color)).frame(width: 7, height: 7)
                            }
                            Text(chip.label).font(.caption).lineLimit(1)
                            Image(systemName: "xmark").font(.system(size: 8, weight: .bold))
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(
                            Capsule().fill(
                                chip.isDefault
                                    ? Color.secondary.opacity(0.14)
                                    : Color.accentColor.opacity(0.2)
                            )
                        )
                    }
                    .buttonStyle(.plain)
                    .help("\(chip.token) · click to remove")
                    .contextMenu {
                        if !chip.isDefault, chip.kind != "content" {
                            Button(chip.negative ? "Include" : "Exclude") {
                                core.update(.toggleSearchChipNegated(index: UInt32(index)))
                            }
                        }
                        Button("Remove") {
                            core.update(.removeSearchChip(index: UInt32(index)))
                        }
                    }
                }
                if sidebar.defaultModified {
                    Button("Restore default") { core.update(.restoreSearchDefault) }
                        .buttonStyle(.plain)
                        .font(.caption)
                        .foregroundStyle(.tint)
                }
            }
        }
    }

    private var tools: some View {
        HStack(spacing: 6) {
            Text("Sort").font(.caption).foregroundStyle(.secondary)
            Picker(
                "Sort",
                selection: Binding(
                    get: { sidebar.searchSort },
                    set: { core.update(.setSearchSort(sort: $0)) }
                )
            ) {
                Text("Recent activity").tag("recent")
                Text("Created").tag("created")
                Text("Title").tag("title")
                Text("Status").tag("status")
            }
            .pickerStyle(.menu)
            .labelsHidden()
            Spacer()
            Button("Save…") {
                name = ""
                naming = true
            }
            .buttonStyle(.plain)
            .font(.caption)
            .foregroundStyle(.secondary)
            .help("Save this search")
            .accessibilityLabel("Save search")
        }
    }

    private func move(_ delta: Int) -> KeyPress.Result {
        let count = sidebar.searchSuggestions.count
        guard count > 0 else { return .ignored }
        if let at = highlight {
            highlight = (at + delta + count) % count
        } else {
            highlight = delta > 0 ? 0 : count - 1
        }
        return .handled
    }

    private func submit() {
        if let at = highlight, at < sidebar.searchSuggestions.count {
            acceptSuggestion(sidebar.searchSuggestions[at], core: core)
        } else {
            core.update(.commitSearch)
        }
    }

    private func focusChanged(_ value: Bool) {
        #if os(macOS)
        SidebarFocus.searchFieldFocused = value
        leaving?.cancel()
        if value {
            core.update(.setSearchFocus(on: true))
        } else {
            // A click on a suggestion lands before the list goes away.
            leaving = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled else { return }
                core.update(.setSearchFocus(on: false))
            }
        }
        #else
        // Scrolling puts the keyboard away; Cancel is what closes the search.
        if value { core.update(.setSearchFocus(on: true)) }
        #endif
    }
}

@MainActor
private func acceptSuggestion(_ item: QuerySuggestionView, core: Core) {
    switch item.kind {
    case "recent": core.update(.runRecentSearch(query: item.value))
    case "saved": core.update(.runSavedSearch(id: item.value))
    default: core.update(.acceptSearchSuggestion(token: item.token))
    }
}

/// One suggestion section (the core sends the rows already ordered).
private struct SuggestionGroup: Identifiable {
    let title: String
    var items: [(index: Int, item: QuerySuggestionView)]
    var id: String { title }
}

private func suggestionGroups(_ suggestions: [QuerySuggestionView]) -> [SuggestionGroup] {
    var out: [SuggestionGroup] = []
    for (index, item) in suggestions.enumerated() {
        if let at = out.firstIndex(where: { $0.title == item.section }) {
            out[at].items.append((index, item))
        } else {
            out.append(SuggestionGroup(title: item.section, items: [(index, item)]))
        }
    }
    return out
}

/// One suggestion: a filter, a saved search or a recent one.
private struct SuggestionRow: View {
    @ObservedObject var core: Core
    let item: QuerySuggestionView
    let highlighted: Bool

    var body: some View {
        Button {
            acceptSuggestion(item, core: core)
        } label: {
            HStack(spacing: 6) {
                if item.kind == "saved" {
                    Image(systemName: "bookmark").foregroundStyle(.secondary)
                } else if item.kind == "recent" {
                    Image(systemName: "clock").foregroundStyle(.secondary)
                }
                if !item.color.isEmpty {
                    Circle().fill(tagHexColor(item.color)).frame(width: 8, height: 8)
                }
                Text(item.label).lineLimit(1)
                Spacer()
                if !item.detail.isEmpty {
                    Text(item.detail)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 4)
            .background(
                RoundedRectangle(cornerRadius: 4)
                    .fill(highlighted ? Color.accentColor.opacity(0.25) : .clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            if item.kind == "saved" {
                Button("Delete saved search", role: .destructive) {
                    core.update(.deleteSavedSearch(id: item.value))
                }
            } else if item.kind == "recent" {
                Button("Remove from recents") { core.update(.deleteRecentSearch(query: item.value)) }
                Button("Clear recent searches", role: .destructive) { core.update(.clearRecentSearches) }
            }
        }
        #if os(iOS)
        .swipeActions {
            if item.kind == "saved" {
                Button("Delete", role: .destructive) { core.update(.deleteSavedSearch(id: item.value)) }
            } else if item.kind == "recent" {
                Button("Remove", role: .destructive) { core.update(.deleteRecentSearch(query: item.value)) }
            }
        }
        #endif
    }
}

#if os(macOS)
/// The suggestions, dropped between the field and the thread list.
struct SearchSuggestionsPanel: View {
    @ObservedObject var core: Core
    let highlight: Int?

    var body: some View {
        let suggestions = core.view.sidebar.searchSuggestions
        if !suggestions.isEmpty {
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(suggestionGroups(suggestions)) { group in
                            Text(group.title)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.secondary)
                                .padding(.top, 4)
                            ForEach(group.items, id: \.index) { index, item in
                                SuggestionRow(core: core, item: item, highlighted: highlight == index)
                                    .id(index)
                            }
                        }
                        if suggestions.contains(where: { $0.kind == "recent" }) {
                            Button("Clear recent searches") { core.update(.clearRecentSearches) }
                                .buttonStyle(.plain)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .padding(.top, 4)
                        }
                    }
                    .padding(.horizontal, Space.s)
                    .padding(.bottom, Space.xs)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: highlight) { _, at in
                    if let at { proxy.scrollTo(at) }
                }
            }
            .frame(height: min(CGFloat(suggestions.count) * 22 + 60, 260))
            Divider()
        }
    }
}
#else
/// Suggestions, results and message hits, as sections of the thread list.
struct SearchResultSections<Row: View>: View {
    @ObservedObject var core: Core
    let highlight: Int?
    /// The thread list's own row, with its menu, swipes and selection.
    @ViewBuilder let row: (ThreadRowView) -> Row
    let openHit: (String) -> Void

    var body: some View {
        let sidebar = core.view.sidebar
        ForEach(suggestionGroups(sidebar.searchSuggestions)) { group in
            Section(group.title) {
                ForEach(group.items, id: \.index) { index, item in
                    SuggestionRow(core: core, item: item, highlighted: highlight == index)
                }
            }
        }
        if sidebar.searchSuggestions.contains(where: { $0.kind == "recent" }) {
            Button("Clear recent searches") { core.update(.clearRecentSearches) }
                .font(.footnote)
        }
        if !sidebar.searchRows.isEmpty {
            Section("Results") {
                ForEach(sidebar.searchRows, id: \.id) { row($0) }
                if sidebar.searchHiddenCount > 0 {
                    Button("Show all (\(sidebar.searchHiddenCount) more)") {
                        core.update(.showAllSearchResults)
                    }
                }
            }
        }
        if !sidebar.searchResults.isEmpty {
            Section("Messages") {
                ForEach(Array(sidebar.searchResults.enumerated()), id: \.offset) { _, hit in
                    Button {
                        openHit(hit.threadId)
                    } label: {
                        HStack(spacing: Space.s) {
                            if let look = hit.hitLook {
                                BotPicture(look: look, size: 24)
                            }
                            VStack(alignment: .leading, spacing: 2) {
                                Text(hit.title.isEmpty ? "Untitled conversation" : hit.title).lineLimit(1)
                                Text(
                                    [hit.projectTitle, hit.snippet]
                                        .filter { !$0.isEmpty }
                                        .joined(separator: " · ")
                                )
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        if sidebar.searching {
            Text("Searching messages…").foregroundStyle(.secondary)
        }
        if !sidebar.searchNotice.isEmpty {
            Text(sidebar.searchNotice).font(.footnote).foregroundStyle(.secondary)
        }
        if sidebar.searchActive, !sidebar.searching, sidebar.searchRows.isEmpty, sidebar.searchResults.isEmpty {
            Text(noMatches(sidebar)).foregroundStyle(.secondary)
        }
    }
}
#endif

/// Why nothing matched, as far as the query can tell.
func noMatches(_ sidebar: SidebarView) -> String {
    sidebar.searchChips.contains(where: \.isDefault)
        ? "No matches. The default query may hide some."
        : "No matches"
}

/// A row's tags as small pills.
struct TagPills: View {
    let tags: [TagRefView]

    var body: some View {
        ForEach(tags, id: \.id) { tag in
            HStack(spacing: 2) {
                Circle().fill(tagHexColor(tag.color)).frame(width: 6, height: 6)
                Text(tag.name).font(.caption2).lineLimit(1)
            }
            .padding(.horizontal, 5)
            .padding(.vertical, 1)
            .background(Capsule().fill(Color.secondary.opacity(0.15)))
        }
    }
}

/// What a new tag goes on.
struct NewTagTarget: Equatable {
    var threadId: String?
    var projectId: String?
}

/// Asks for a new tag's name and puts it on the target.
struct NewTagPrompt: ViewModifier {
    let core: Core
    @Binding var target: NewTagTarget?
    @State private var name = ""

    func body(content: Content) -> some View {
        content.alert(
            "New tag",
            isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } })
        ) {
            TextField("Name", text: $name)
            Button("Create") {
                let value = name.trimmingCharacters(in: .whitespaces)
                if let target, !value.isEmpty {
                    core.update(.createTag(name: value, color: "", threadId: target.threadId, projectId: target.projectId))
                }
                name = ""
                target = nil
            }
            Button("Cancel", role: .cancel) {
                name = ""
                target = nil
            }
        }
    }
}

/// `#rrggbb` as a SwiftUI colour (grey for anything else).
func tagHexColor(_ hex: String) -> Color {
    let digits = hex.hasPrefix("#") ? String(hex.dropFirst()) : hex
    guard digits.count == 6, let value = UInt32(digits, radix: 16) else { return .gray }
    return Color(
        red: Double((value >> 16) & 0xff) / 255,
        green: Double((value >> 8) & 0xff) / 255,
        blue: Double(value & 0xff) / 255
    )
}
