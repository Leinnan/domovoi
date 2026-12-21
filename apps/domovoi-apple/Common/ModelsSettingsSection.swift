import App
import SwiftUI

/// Every model of every provider: star, hide, and put the favorites, the
/// sections and each section's models in order, by dragging or with Move Up
/// and Move Down. A place is one in the whole list, so nothing can be moved
/// while a search narrows the page.
struct ModelsSettingsSection: View {
    @ObservedObject var core: Core

    private var models: ModelsSettingsView { core.view.settings.models }
    private var connected: Bool { core.view.connection.state == "connected" }
    private var searching: Bool {
        !models.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
    private var canReorder: Bool { connected && !searching }

    /// The search as typed. Kept here, not bound to the core's copy: a view
    /// that arrives after a keystroke must not put an older query back.
    @State private var search = ""

    var body: some View {
        List {
            if !connected {
                Section {
                    Text("Connect to the server to manage its models.")
                        .foregroundStyle(.secondary)
                }
            } else if models.groups.isEmpty && models.favorites.isEmpty {
                Section {
                    Text(searching ? "No models match." : "No models reported by this server.")
                        .foregroundStyle(.secondary)
                }
            } else {
                Section {
                    Text("Favorites come first in the model picker. Hidden models stay out of it unless you search for them.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
            }

            if !models.favorites.isEmpty {
                Section("Favorites") {
                    ForEach(Array(models.favorites.enumerated()), id: \.element.stableKey) { index, row in
                        ModelPreferenceRow(
                            row: row,
                            connected: connected,
                            serviceId: row.option.sectionServiceId,
                            place: place(index, of: models.favorites.count) { moveFavorite(row, to: $0) },
                            update: { core.update($0) }
                        )
                        .moveDisabled(!canReorder)
                    }
                    .onMove { from, to in
                        guard canReorder, let target = moveTarget(from, to),
                              let source = from.first,
                              models.favorites.indices.contains(source)
                        else { return }
                        moveFavorite(models.favorites[source], to: target)
                    }
                }
            }

            // Whole sections cannot be dragged in a list: their order has rows of its own.
            if !searching && models.groups.count > 1 {
                Section("Section Order") {
                    ForEach(Array(models.groups.enumerated()), id: \.element.key) { index, group in
                        Text(group.title)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                            .movable(place(index, of: models.groups.count) { moveGroup(group, to: $0) })
                            .moveDisabled(!canReorder)
                    }
                    .onMove { from, to in
                        guard canReorder, let target = moveTarget(from, to),
                              let source = from.first,
                              models.groups.indices.contains(source)
                        else { return }
                        moveGroup(models.groups[source], to: target)
                    }
                    if models.customGroupOrder {
                        Button("Reset Section Order") { core.update(.resetModelGroupOrder) }
                            .disabled(!connected)
                    }
                }
            }

            ForEach(Array(models.groups.enumerated()), id: \.element.key) { index, group in
                Section {
                    ForEach(Array(group.models.enumerated()), id: \.element.stableKey) { index, row in
                        ModelPreferenceRow(
                            row: row,
                            connected: connected,
                            serviceId: group.serviceId,
                            place: place(index, of: group.models.count) { moveModel(row, in: group, to: $0) },
                            update: { core.update($0) }
                        )
                        .moveDisabled(!canReorder)
                    }
                    .onMove { from, to in
                        guard canReorder, let target = moveTarget(from, to),
                              let source = from.first,
                              group.models.indices.contains(source)
                        else { return }
                        moveModel(group.models[source], in: group, to: target)
                    }
                } header: {
                    GroupHeader(
                        group: group,
                        connected: connected,
                        searching: searching,
                        place: place(index, of: models.groups.count) { moveGroup(group, to: $0) },
                        update: { core.update($0) }
                    )
                } footer: {
                    if !group.message.isEmpty {
                        Text(group.message)
                            .foregroundStyle(
                                group.status == "error"
                                    ? AnyShapeStyle(Tint.danger)
                                    : AnyShapeStyle(.secondary)
                            )
                    }
                }
            }
        }
        .searchable(text: $search, prompt: "Search models")
        .onChange(of: search) { _, query in core.update(.setModelsSettingsQuery(query: query)) }
        .onAppear {
            if !models.query.isEmpty { core.update(.setModelsSettingsQuery(query: "")) }
            core.update(.loadSettings(section: "models"))
        }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "models")) }
        }
        #if os(iOS)
        .refreshable { await core.refresh(.loadSettings(section: "models")) }
        #endif
    }

    private func moveFavorite(_ row: ModelRowView, to target: UInt32) {
        core.update(.moveFavoriteModel(
            instanceId: row.option.instanceId,
            serviceId: row.option.sectionServiceId,
            model: row.option.model,
            to: target
        ))
    }

    private func moveModel(_ row: ModelRowView, in group: ModelPrefGroupView, to target: UInt32) {
        core.update(.moveModel(
            instanceId: group.instanceId,
            serviceId: group.serviceId,
            model: row.option.model,
            to: target
        ))
    }

    private func moveGroup(_ group: ModelPrefGroupView, to target: UInt32) {
        core.update(.moveModelGroup(instanceId: group.instanceId, serviceId: group.serviceId, to: target))
    }

    /// Where a row is and how it moves; none while nothing can be moved.
    private func place(_ index: Int, of count: Int, move: @escaping (UInt32) -> Void) -> ListPlace? {
        canReorder && count > 1 ? ListPlace(index: index, count: count, move: move) : nil
    }

    /// SwiftUI counts the moved row itself when it moves down; the core's
    /// destination is its place in the list after the move.
    private func moveTarget(_ from: IndexSet, _ to: Int) -> UInt32? {
        guard from.count == 1, let source = from.first else { return nil }
        let index = to > source ? to - 1 : to
        return UInt32(index)
    }
}

/// A row's place in its list, and the way to another.
private struct ListPlace {
    let index: Int
    let count: Int
    let move: (UInt32) -> Void

    var up: (() -> Void)? { index > 0 ? { move(UInt32(index - 1)) } : nil }
    var down: (() -> Void)? { index + 1 < count ? { move(UInt32(index + 1)) } : nil }
}

/// Move Up and Move Down, for menus.
private struct MoveButtons: View {
    let place: ListPlace

    var body: some View {
        Button("Move Up", systemImage: "arrow.up") { place.up?() }
            .disabled(place.up == nil)
        Button("Move Down", systemImage: "arrow.down") { place.down?() }
            .disabled(place.down == nil)
    }
}

private extension View {
    /// Move Up and Move Down in the row's menu, and as its accessibility
    /// actions: dragging is out of reach for a keyboard or VoiceOver.
    @ViewBuilder
    func movable(_ place: ListPlace?) -> some View {
        if let place {
            contextMenu { MoveButtons(place: place) }
                .accessibilityActions { MoveButtons(place: place) }
        } else {
            self
        }
    }
}

private struct GroupHeader: View {
    let group: ModelPrefGroupView
    let connected: Bool
    let searching: Bool
    let place: ListPlace?
    let update: (Event) -> Void

    private var summary: String {
        // A provider that isn't ready may list none; the footer says why.
        if searching || group.models.isEmpty { return "" }
        if group.hiddenCount == 0 { return "\(group.models.count) models" }
        return "\(group.models.count) models, \(group.hiddenCount) hidden"
    }

    private var hasTools: Bool { !group.models.isEmpty || group.customOrder || place != nil }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(group.title)
                if !summary.isEmpty {
                    Text(summary)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: Space.s)
            if hasTools {
                Menu {
                    if group.models.contains(where: { !$0.hidden }) {
                        Button(searching ? "Hide Matches" : "Hide All", systemImage: "eye.slash") {
                            update(.setModelGroupHidden(
                                instanceId: group.instanceId,
                                serviceId: group.serviceId,
                                hidden: true
                            ))
                        }
                    }
                    if group.models.contains(where: \.hidden) {
                        Button(searching ? "Show Matches" : "Show All", systemImage: "eye") {
                            update(.setModelGroupHidden(
                                instanceId: group.instanceId,
                                serviceId: group.serviceId,
                                hidden: false
                            ))
                        }
                    }
                    if let place {
                        Divider()
                        MoveButtons(place: place)
                    }
                    if group.customOrder {
                        Divider()
                        Button("Reset Model Order", systemImage: "arrow.uturn.backward") {
                            update(.resetModelOrder(
                                instanceId: group.instanceId,
                                serviceId: group.serviceId
                            ))
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .buttonStyle(.borderless)
                .disabled(!connected)
                .accessibilityLabel("Actions for \(group.title)")
            }
        }
    }
}

private struct ModelPreferenceRow: View {
    let row: ModelRowView
    let connected: Bool
    let serviceId: String
    let place: ListPlace?
    let update: (Event) -> Void

    var body: some View {
        HStack(spacing: Space.s) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(row.name)
                if !row.detail.isEmpty {
                    Text(row.detail)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: Space.s)
            Button {
                update(.setModelFavorite(
                    instanceId: row.option.instanceId,
                    serviceId: serviceId,
                    model: row.option.model,
                    favorite: !row.favorite
                ))
            } label: {
                Image(systemName: row.favorite ? "star.fill" : "star")
                    .foregroundStyle(
                        row.favorite
                            ? AnyShapeStyle(Tint.favorite)
                            : AnyShapeStyle(.secondary)
                    )
            }
            .buttonStyle(.borderless)
            .disabled(!connected)
            .help(row.favorite ? "Remove from Favorites" : "Add to Favorites")
            .accessibilityLabel(row.favorite ? "Remove \(row.name) from Favorites" : "Add \(row.name) to Favorites")

            Button {
                update(.setModelHidden(
                    instanceId: row.option.instanceId,
                    serviceId: serviceId,
                    model: row.option.model,
                    hidden: !row.hidden
                ))
            } label: {
                Image(systemName: row.hidden ? "eye.slash" : "eye")
                    .foregroundStyle(.secondary)
            }
            .buttonStyle(.borderless)
            .disabled(!connected)
            .help(row.hidden ? "Show Model" : "Hide Model")
            .accessibilityLabel(row.hidden ? "Show \(row.name)" : "Hide \(row.name)")
        }
        .opacity(row.hidden ? 0.55 : 1)
        .contentShape(Rectangle())
        .movable(place)
    }
}
