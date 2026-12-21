import App
import AppKit
import SwiftUI

/// The macOS model picker. A table, not a stack of views: only visible rows
/// exist, and the table owns the one hover tracker and the one context menu.
/// Putting either on every row made scrolling a large catalogue move dozens of
/// AppKit tracking areas and menus under the pointer on each frame.
struct MacModelList: View {
    let composer: ComposerView
    let update: (Event) -> Void
    let select: (ModelOption) -> Void
    var focusSearch: Bool

    @Environment(\.openSettings) private var openSettings
    @FocusState private var searchFocused: Bool
    /// Typed locally, like `ModelList`: a snapshot arriving after a keystroke
    /// must not put the older query back in the field.
    @State private var search = ""
    @State private var sent = ""

    private var showsSearch: Bool { composer.modelCount > 8 || !composer.modelQuery.isEmpty }
    private var entries: [PickerEntry] {
        PickerEntry.entries(for: composer, query: search)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            OptionHeader("Model", "cpu")
                .padding(.horizontal, Space.l)
                .padding(.top, Space.l)
            if showsSearch {
                TextField("Search models", text: $search)
                    .textFieldStyle(.roundedBorder)
                    .focused($searchFocused)
                    .padding(.horizontal, Space.l)
                    .onSubmit {
                        guard let chosen = entries.lazy.compactMap(\.model).first else { return }
                        Platform.selectionChanged()
                        select(chosen.option)
                    }
            }
            PickerTable(
                entries: entries,
                query: composer.modelQuery,
                update: update,
                select: { row in
                    Platform.selectionChanged()
                    select(row.option)
                },
                manageModels: manageModels
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onChange(of: search) { _, value in
            guard value != sent else { return }
            sent = value
            update(.setModelQuery(query: value))
        }
        .onChange(of: composer.modelQuery) { _, value in
            guard value != sent else { return }
            sent = value
            search = value
        }
        .onAppear {
            search = composer.modelQuery
            sent = search
            if focusSearch && composer.modelCount > 8 { searchFocused = true }
        }
    }

    private func manageModels() {
        SettingsTab.shared.selection = SettingsSectionKind.models.rawValue
        openSettings()
    }
}

/// One table row. Its key survives refreshes that change a model's label or
/// service revision; those are content changes, not another model.
struct PickerEntry: Equatable {
    struct Key: Hashable {
        let kind: String
        let section: String
        let detail: String
    }

    enum Content: Equatable {
        case header(title: String, icon: String?, status: String)
        case model(ModelRowView)
        case message(String)
        case hidden(instanceId: String, count: UInt32, shown: Bool)
        case empty(query: String)
    }

    let key: Key
    let content: Content

    var model: ModelRowView? {
        if case .model(let row) = content { return row }
        return nil
    }

    var height: CGFloat {
        switch content {
        case .header: return 32
        case .model: return 50
        case .message: return 46
        case .hidden: return 34
        case .empty: return 76
        }
    }

    static func entries(for composer: ComposerView, query: String) -> [PickerEntry] {
        var entries: [PickerEntry] = []
        if !composer.favoriteModels.isEmpty {
            entries.append(PickerEntry(
                key: Key(kind: "header", section: "favorites", detail: ""),
                content: .header(title: "Favorites", icon: "star.fill", status: "ready")
            ))
            for row in composer.favoriteModels {
                entries.append(rowEntry(row, section: "favorites"))
            }
        }
        for group in composer.modelGroups {
            // One agent has a section for each model service it can run on.
            let section = "group:\(group.key)"
            entries.append(PickerEntry(
                key: Key(kind: "header", section: section, detail: ""),
                content: .header(title: group.provider, icon: nil, status: group.status)
            ))
            if !group.message.isEmpty {
                entries.append(PickerEntry(
                    key: Key(kind: "message", section: section, detail: ""),
                    content: .message(group.message)
                ))
            }
            for row in group.models {
                entries.append(rowEntry(row, section: section))
            }
            if group.hiddenCount > 0 && query.isEmpty {
                entries.append(PickerEntry(
                    key: Key(kind: "hidden", section: section, detail: ""),
                    content: .hidden(
                        instanceId: group.instanceId,
                        count: group.hiddenCount,
                        shown: composer.showHiddenModels
                    )
                ))
            }
        }
        if !query.isEmpty && composer.favoriteModels.isEmpty && composer.modelGroups.isEmpty {
            entries.append(PickerEntry(
                key: Key(kind: "empty", section: "", detail: query),
                content: .empty(query: query)
            ))
        }
        return entries
    }

    private static func rowEntry(_ row: ModelRowView, section: String) -> PickerEntry {
        let option = row.option
        let detail = [
            option.instanceId,
            option.modelServiceId ?? "",
            option.model,
        ].joined(separator: "\u{1f}")
        return PickerEntry(
            key: Key(kind: "model", section: section, detail: detail),
            content: .model(row)
        )
    }
}

private struct PickerTable: NSViewRepresentable {
    let entries: [PickerEntry]
    let query: String
    let update: (Event) -> Void
    let select: (ModelRowView) -> Void
    let manageModels: () -> Void

    func makeCoordinator() -> PickerController {
        PickerController(entries: entries)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let controller = context.coordinator
        return controller.makeView()
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.update(
            entries: entries,
            query: query,
            update: update,
            select: select,
            manageModels: manageModels
        )
    }
}

@MainActor
private final class PickerController: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
    private let scrollView = NSScrollView()
    private let table = PickerTableView()
    private var entries: [PickerEntry]
    private var query: String
    private var update: (Event) -> Void = { _ in }
    private var select: (ModelRowView) -> Void = { _ in }
    private var manageModels: () -> Void = {}
    private var hoveredKey: PickerEntry.Key?
    private var keyboardKey: PickerEntry.Key?
    private var boundsObserver: NSObjectProtocol?
    private var menuRowKey: PickerEntry.Key?

    private static let cellIdentifier = NSUserInterfaceItemIdentifier("ModelPickerCell")

    init(entries: [PickerEntry]) {
        self.entries = entries
        self.query = ""
        super.init()
        configure()
    }

    deinit {
        if let boundsObserver {
            NotificationCenter.default.removeObserver(boundsObserver)
        }
    }

    func makeView() -> NSScrollView {
        scrollView
    }

    private func configure() {
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("models"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.headerView = nil
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.rowSizeStyle = .custom
        table.allowsMultipleSelection = false
        table.allowsEmptySelection = true
        table.autoresizingMask = [.width]
        table.dataSource = self
        table.delegate = self
        table.picker = self
        // One menu for the whole table. It is filled only when opened, using
        // the row clicked, instead of every row carrying its own menu.
        let menu = NSMenu()
        menu.delegate = self
        table.menu = menu

        scrollView.documentView = table
        scrollView.hasVerticalScroller = true
        scrollView.drawsBackground = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.contentView.postsBoundsChangedNotifications = true
        boundsObserver = NotificationCenter.default.addObserver(
            forName: NSView.boundsDidChangeNotification,
            object: scrollView.contentView,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.pointerMoved(toWindowPoint: nil) }
        }
    }

    func update(
        entries newEntries: [PickerEntry],
        query newQuery: String,
        update: @escaping (Event) -> Void,
        select: @escaping (ModelRowView) -> Void,
        manageModels: @escaping () -> Void
    ) {
        self.update = update
        self.select = select
        self.manageModels = manageModels
        let resetTop = query != newQuery
        query = newQuery
        let oldEntries = entries
        guard newEntries != oldEntries || resetTop else { return }
        entries = newEntries
        let oldIDs = oldEntries.map(\.key)
        let newIDs = newEntries.map(\.key)

        if oldIDs == newIDs && !resetTop {
            let changed = IndexSet(newEntries.indices.filter { oldEntries[$0].content != newEntries[$0].content })
            if !changed.isEmpty {
                table.reloadData(forRowIndexes: changed, columnIndexes: IndexSet(integer: 0))
            }
            return
        }

        // Tables are scrolled by offset, so remember the first visible row by
        // identity and put that same row back at the same place afterwards.
        let visible = table.rows(in: scrollView.contentView.bounds)
        let anchor = visible.length > 0 ? visible.location : 0
        let anchorKey = oldEntries.indices.contains(anchor) ? oldEntries[anchor].key : nil
        let anchorOffset = oldEntries.indices.contains(anchor)
            ? scrollView.contentView.bounds.minY - table.rect(ofRow: anchor).minY
            : 0
        table.reloadData()
        if resetTop {
            scrollView.contentView.scroll(to: .zero)
        } else if let anchorKey, let index = newEntries.firstIndex(where: { $0.key == anchorKey }) {
            let y = max(0, table.rect(ofRow: index).minY + anchorOffset)
            scrollView.contentView.scroll(to: NSPoint(x: 0, y: y))
        }
        scrollView.reflectScrolledClipView(scrollView.contentView)
        pointerMoved(toWindowPoint: nil)
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        entries.count
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        entries[row].height
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        entries.indices.contains(row) && entries[row].model != nil
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        selectionChanged()
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = (tableView.makeView(withIdentifier: Self.cellIdentifier, owner: self) as? PickerCellView)
            ?? PickerCellView(identifier: Self.cellIdentifier)
        configure(cell, at: row)
        return cell
    }

    private func configure(_ cell: PickerCellView, at row: Int) {
        guard entries.indices.contains(row) else { return }
        let entry = entries[row]
        cell.show(
            entry,
            highlighted: entry.key == hoveredKey || entry.key == keyboardKey,
            update: update,
            select: { [weak self] row in self?.choose(row) },
            toggleHidden: { [weak self] instanceId, shown in
                self?.update(.setShowHiddenModels(show: !shown))
            }
        )
    }

    private func configureCells(for keys: Set<PickerEntry.Key>) {
        guard !keys.isEmpty else { return }
        let visible = table.rows(in: scrollView.contentView.bounds)
        for row in visible.location..<(visible.location + visible.length) {
            guard entries.indices.contains(row), keys.contains(entries[row].key),
                  let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? PickerCellView
            else { continue }
            configure(cell, at: row)
        }
    }

    func pointerMoved(toWindowPoint point: NSPoint?) {
        let location: NSPoint
        if let point {
            location = table.convert(point, from: nil)
        } else if let window = table.window {
            location = table.convert(window.mouseLocationOutsideOfEventStream, from: nil)
        } else {
            return
        }
        let row = table.row(at: location)
        let key = entries.indices.contains(row) && entries[row].model != nil ? entries[row].key : nil
        setHovered(key)
    }

    func pointerExited() {
        setHovered(nil)
    }

    private func setHovered(_ key: PickerEntry.Key?) {
        guard key != hoveredKey else { return }
        var changed: Set<PickerEntry.Key> = []
        if let old = hoveredKey { changed.insert(old) }
        if let key { changed.insert(key) }
        hoveredKey = key
        configureCells(for: changed)
    }

    private func choose(_ model: ModelRowView) {
        if let row = entries.firstIndex(where: { $0.model?.stableKey == model.stableKey }) {
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        }
        select(model)
    }

    func chooseSelectedRow() {
        let row = table.selectedRow
        guard entries.indices.contains(row), let model = entries[row].model else { return }
        select(model)
    }

    func selectionChanged() {
        let selected = entries.indices.contains(table.selectedRow) ? entries[table.selectedRow].key : nil
        var changed: Set<PickerEntry.Key> = []
        if let keyboardKey { changed.insert(keyboardKey) }
        if let selected { changed.insert(selected) }
        keyboardKey = selected
        configureCells(for: changed)
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        menuRowKey = nil
        let row = table.clickedRow
        if entries.indices.contains(row), let model = entries[row].model {
            menuRowKey = entries[row].key
            let favorite = NSMenuItem(
                title: model.favorite ? "Remove from Favorites" : "Add to Favorites",
                action: #selector(toggleFavorite),
                keyEquivalent: ""
            )
            favorite.target = self
            menu.addItem(favorite)
            let hide = NSMenuItem(
                title: model.hidden ? "Show Model" : "Hide Model",
                action: #selector(toggleHidden),
                keyEquivalent: ""
            )
            hide.target = self
            menu.addItem(hide)
            menu.addItem(.separator())
        }
        let manage = NSMenuItem(
            title: "Manage Models…",
            action: #selector(showModelsSettings),
            keyEquivalent: ""
        )
        manage.target = self
        menu.addItem(manage)
    }

    @objc private func showModelsSettings() {
        manageModels()
    }

    private func menuModel() -> ModelRowView? {
        guard let key = menuRowKey else { return nil }
        return entries.first(where: { $0.key == key })?.model
    }

    @objc private func toggleFavorite() {
        guard let model = menuModel() else { return }
        update(.setModelFavorite(
            instanceId: model.option.instanceId,
            serviceId: model.option.sectionServiceId,
            model: model.option.model,
            favorite: !model.favorite
        ))
    }

    @objc private func toggleHidden() {
        guard let model = menuModel() else { return }
        update(.setModelHidden(
            instanceId: model.option.instanceId,
            serviceId: model.option.sectionServiceId,
            model: model.option.model,
            hidden: !model.hidden
        ))
    }
}


@MainActor
private final class PickerTableView: NSTableView {
    weak var picker: PickerController?
    private var pointerArea: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let pointerArea { removeTrackingArea(pointerArea) }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        pointerArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        picker?.pointerMoved(toWindowPoint: event.locationInWindow)
    }

    override func mouseExited(with event: NSEvent) {
        picker?.pointerExited()
    }

    override func keyDown(with event: NSEvent) {
        // Return chooses the keyboard-selected row; arrows are the table's own.
        if event.keyCode == 36 || event.keyCode == 76 {
            picker?.chooseSelectedRow()
            return
        }
        super.keyDown(with: event)
    }
}

@MainActor
private final class PickerCellView: NSTableCellView {
    private let hosting: NSHostingView<PickerCellContent>

    init(identifier: NSUserInterfaceItemIdentifier) {
        hosting = NSHostingView(rootView: PickerCellContent(entry: nil, highlighted: false))
        super.init(frame: .zero)
        self.identifier = identifier
        hosting.translatesAutoresizingMaskIntoConstraints = false
        addSubview(hosting)
        NSLayoutConstraint.activate([
            hosting.leadingAnchor.constraint(equalTo: leadingAnchor),
            hosting.trailingAnchor.constraint(equalTo: trailingAnchor),
            hosting.topAnchor.constraint(equalTo: topAnchor),
            hosting.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func show(
        _ entry: PickerEntry,
        highlighted: Bool,
        update: @escaping (Event) -> Void,
        select: @escaping (ModelRowView) -> Void,
        toggleHidden: @escaping (String, Bool) -> Void
    ) {
        hosting.rootView = PickerCellContent(
            entry: entry,
            highlighted: highlighted,
            update: update,
            select: select,
            toggleHidden: toggleHidden
        )
    }
}

private struct PickerCellContent: View {
    let entry: PickerEntry?
    let highlighted: Bool
    var update: (Event) -> Void = { _ in }
    var select: (ModelRowView) -> Void = { _ in }
    var toggleHidden: (String, Bool) -> Void = { _, _ in }

    var body: some View {
        Group {
            if let entry {
                switch entry.content {
                case .header(let title, let icon, let status):
                    HStack(spacing: Space.xs) {
                        if let icon {
                            Label(title, systemImage: icon).font(TypeRole.sectionHeader)
                        } else {
                            Text(title).font(TypeRole.sectionHeader)
                        }
                        if status != "ready" {
                            Text(status.capitalized)
                                .foregroundStyle(Tint.caution)
                                .badgeCapsule(tint: Tint.caution)
                        }
                        Spacer()
                    }
                    .padding(.horizontal, Space.m)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                case .model(let row):
                    modelRow(row)
                case .message(let message):
                    Text(message)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, Space.m)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                case .hidden(let instanceId, let count, let shown):
                    Button(shown ? "Hide Hidden Models" : "Show \(count) Hidden") {
                        toggleHidden(instanceId, shown)
                    }
                    .buttonStyle(.borderless)
                    .font(.footnote)
                    .padding(.horizontal, Space.m)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                case .empty(let query):
                    ContentUnavailableView.search(text: query)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .background {
            if highlighted {
                RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                    .fill(Color.primary.opacity(0.06))
                    .padding(.horizontal, Space.xs)
            }
        }
    }

    private func modelRow(_ row: ModelRowView) -> some View {
        HStack(spacing: Space.s) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(row.name).fontWeight(row.chosen ? .semibold : .regular).lineLimit(1)
                if !row.detail.isEmpty {
                    Text(row.detail).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: Space.s)
            if row.chosen {
                Image(systemName: "checkmark.circle.fill").foregroundStyle(.tint)
            }
            Button {
                Platform.selectionChanged()
                update(.setModelFavorite(
                    instanceId: row.option.instanceId,
                    serviceId: row.option.sectionServiceId,
                    model: row.option.model,
                    favorite: !row.favorite
                ))
            } label: {
                Image(systemName: row.favorite ? "star.fill" : "star")
                    .foregroundStyle(row.favorite ? AnyShapeStyle(Tint.favorite) : AnyShapeStyle(.secondary))
                    .frame(width: 24, height: 30)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .opacity(row.favorite || highlighted ? 1 : 0)
            .accessibilityLabel(row.favorite ? "Remove \(row.name) from Favorites" : "Add \(row.name) to Favorites")
        }
        .padding(.horizontal, Space.m)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .onTapGesture { select(row) }
        .opacity(row.hidden ? 0.5 : 1)
    }
}
