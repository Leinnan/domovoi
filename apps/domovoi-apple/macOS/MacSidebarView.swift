import App
import AppKit
import SwiftUI

/// Callbacks bridging `MacSidebarController` back to `SidebarPane` and `Core`.
struct MacSidebarCallbacks {
    var selectThread: (String, String, Bool) -> Void // (tag, threadId, clicked)
    var toggleSection: (String) -> Void
    var toggleProject: (String) -> Void
    var toggleEarlier: (String) -> Void
    var showAllInSection: (String) -> Void
    var showAllThreads: (String) -> Void
    var showAllSearchResults: () -> Void
    var newBot: () -> Void
    var newThreadInProject: (String) -> Void
    var openTerminal: (TerminalDetailView) -> Void
    var openConversation: (String) -> Void
    var threadMenu: (ThreadRowView) -> NSMenu
    var projectMenu: (SidebarProjectView) -> NSMenu
}

private final class MacSidebarTableView: NSTableView {
    /// The rows' layers keep the colors of the look they were drawn in.
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        effectiveAppearance.performAsCurrentDrawingAppearance {
            reloadData()
            layoutSubtreeIfNeeded()
        }
    }

    var onReturnPressed: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        // Return (keyCode 36) / Enter (76) hands focus straight to the composer.
        if event.keyCode == 36 || event.keyCode == 76 {
            onReturnPressed?()
            return
        }
        super.keyDown(with: event)
    }
}

struct MacSidebarRepresentable: NSViewRepresentable {
    let entries: [MacSidebarEntry]
    let selectedTag: String?
    let controlActive: Bool
    let sidebarRevision: Int
    let callbacks: MacSidebarCallbacks

    func makeCoordinator() -> MacSidebarController {
        MacSidebarController()
    }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.makeScrollView()
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.apply(
            entries: entries,
            selectedTag: selectedTag,
            controlActive: controlActive,
            callbacks: callbacks
        )
    }
}

/// Persistent AppKit controller driving the macOS sidebar `NSTableView` with
/// recycled cells, incremental row diffing, zero-flicker selection, and
/// synchronous `ProjectIconStore` updates.
@MainActor
final class MacSidebarController: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    private let scrollView = NSScrollView()
    private let tableView = MacSidebarTableView()
    private let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("sidebar"))

    private var entries: [MacSidebarEntry] = []
    private var entryIndexById: [String: Int] = [:]
    private var tokens: [Int] = []
    private var selectedTag: String?
    private var controlActive = true
    private var callbacks: MacSidebarCallbacks?
    private var suppressSelectionCallback = false
    private var firstRenderMarked = false

    override init() {
        super.init()
        ProjectIconStore.shared.onIconLoaded = { [weak self] url in
            self?.reloadVisibleRows(matchingIconURL: url)
        }
    }

    func makeScrollView() -> NSScrollView {
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)
        tableView.identifier = NSUserInterfaceItemIdentifier("domovoi.sidebar.table")
        tableView.headerView = nil
        tableView.backgroundColor = .clear
        tableView.selectionHighlightStyle = .none
        tableView.allowsEmptySelection = true
        tableView.allowsMultipleSelection = false
        tableView.intercellSpacing = .zero
        tableView.style = .plain
        tableView.usesAutomaticRowHeights = false
        tableView.rowSizeStyle = .custom
        tableView.dataSource = self
        tableView.delegate = self
        tableView.onReturnPressed = {
            ComposerCommands.shared.focus()
        }

        scrollView.documentView = tableView
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.contentInsets = NSEdgeInsets(top: 2, left: 0, bottom: 6, right: 0)
        return scrollView
    }

    func apply(
        entries nextEntries: [MacSidebarEntry],
        selectedTag nextSelected: String?,
        controlActive nextActive: Bool,
        callbacks nextCallbacks: MacSidebarCallbacks
    ) {
        self.callbacks = nextCallbacks
        let oldEntries = entries
        let oldTokens = tokens
        let oldSelected = selectedTag
        let oldActive = controlActive

        let nextTokens = nextEntries.map { entry in
            entry.cacheToken(isSelected: entry.selectionTag != nil && entry.selectionTag == nextSelected, controlActive: nextActive)
        }

        entries = nextEntries
        tokens = nextTokens
        selectedTag = nextSelected
        controlActive = nextActive

        var nextMap: [String: Int] = [:]
        nextMap.reserveCapacity(nextEntries.count)
        for (idx, e) in nextEntries.enumerated() { nextMap[e.id] = idx }
        entryIndexById = nextMap

        // Fast path 1: identical IDs in identical order -> reconfigure only changed visible rows.
        if oldEntries.count == nextEntries.count,
           zip(oldEntries, nextEntries).allSatisfy({ $0.id == $1.id }) {
            let visible = tableView.rows(in: scrollView.contentView.bounds)
            var heightChanged = IndexSet()
            if visible.location != NSNotFound {
                let end = min(entries.count, visible.location + visible.length)
                for row in visible.location..<end where oldTokens[row] != nextTokens[row] {
                    if let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) {
                        configureCell(cell, entry: entries[row])
                    }
                }
            }
            for row in entries.indices where oldEntries[row].rowHeight != entries[row].rowHeight {
                heightChanged.insert(row)
            }
            if !heightChanged.isEmpty {
                tableView.noteHeightOfRows(withIndexesChanged: heightChanged)
            }
        } else if oldEntries.isEmpty || nextEntries.isEmpty {
            tableView.reloadData()
        } else {
            // Fast path 2: minimal row diff using Swift CollectionDifference (no animation).
            let oldIds = oldEntries.map(\.id)
            let newIds = nextEntries.map(\.id)
            let diff = newIds.difference(from: oldIds)
            var removals = IndexSet()
            var insertions = IndexSet()
            for change in diff {
                switch change {
                case .remove(let offset, _, _): removals.insert(offset)
                case .insert(let offset, _, _): insertions.insert(offset)
                }
            }
            if removals.count + insertions.count <= max(80, nextEntries.count / 2) {
                NSAnimationContext.runAnimationGroup { ctx in
                    ctx.duration = 0
                    tableView.beginUpdates()
                    if !removals.isEmpty { tableView.removeRows(at: removals, withAnimation: []) }
                    if !insertions.isEmpty { tableView.insertRows(at: insertions, withAnimation: []) }
                    tableView.endUpdates()
                }
                // Reconfigure any surviving visible rows whose content/selection changed.
                let visible = tableView.rows(in: scrollView.contentView.bounds)
                if visible.location != NSNotFound {
                    let oldTokenById = Dictionary(zip(oldIds, oldTokens), uniquingKeysWith: { first, _ in first })
                    let end = min(entries.count, visible.location + visible.length)
                    for row in visible.location..<end {
                        let id = entries[row].id
                        if let oldTok = oldTokenById[id], oldTok != nextTokens[row],
                           let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) {
                            configureCell(cell, entry: entries[row])
                        }
                    }
                }
            } else {
                tableView.reloadData()
            }
        }

        if oldSelected != nextSelected || oldActive != nextActive {
            syncSelection(to: nextSelected)
        }

        if !firstRenderMarked, !entries.isEmpty {
            firstRenderMarked = true
            SidebarTrace.shared.mark("sidebar first render", "rows \(entries.count)")
        }
    }

    private func syncSelection(to tag: String?) {
        suppressSelectionCallback = true
        defer { suppressSelectionCallback = false }
        if let tag, let row = entries.firstIndex(where: { $0.selectionTag == tag }) {
            if tableView.selectedRow != row {
                tableView.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            }
        } else if tableView.selectedRow != -1 {
            tableView.deselectAll(nil)
        }
    }

    private func reloadVisibleRows(matchingIconURL url: String) {
        let visible = tableView.rows(in: scrollView.contentView.bounds)
        guard visible.location != NSNotFound, visible.length > 0 else { return }
        let end = min(entries.count, visible.location + visible.length)
        for row in visible.location..<end where entries[row].iconURL == url {
            if let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) {
                configureCell(cell, entry: entries[row])
            }
        }
    }

    // MARK: - NSTableViewDataSource & NSTableViewDelegate

    func numberOfRows(in tableView: NSTableView) -> Int {
        entries.count
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard row >= 0, row < entries.count else { return 36 }
        return entries[row].rowHeight
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        guard row >= 0, row < entries.count else { return false }
        return entries[row].isSelectable
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !suppressSelectionCallback else { return }
        let row = tableView.selectedRow
        guard row >= 0, row < entries.count, let tag = entries[row].selectionTag else { return }
        let clicked = SidebarFocus.isMouseDrivenSelection
        let id = tag.hasPrefix(SidebarPane.hitTag) ? String(tag.dropFirst(SidebarPane.hitTag.count)) : tag
        callbacks?.selectThread(tag, id, clicked)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard row >= 0, row < entries.count else { return nil }
        let entry = entries[row]
        let cell: NSView
        switch entry {
        case .searchHit:
            cell = (tableView.makeView(withIdentifier: MacSidebarSearchHitCell.reuseId, owner: self) as? MacSidebarSearchHitCell)
                ?? { let v = MacSidebarSearchHitCell(); v.identifier = MacSidebarSearchHitCell.reuseId; return v }()
        case .terminalAttention:
            cell = (tableView.makeView(withIdentifier: MacSidebarTerminalAttentionCell.reuseId, owner: self) as? MacSidebarTerminalAttentionCell)
                ?? { let v = MacSidebarTerminalAttentionCell(); v.identifier = MacSidebarTerminalAttentionCell.reuseId; return v }()
        case .sectionHeader:
            cell = (tableView.makeView(withIdentifier: MacSidebarSectionHeaderCell.reuseId, owner: self) as? MacSidebarSectionHeaderCell)
                ?? { let v = MacSidebarSectionHeaderCell(); v.identifier = MacSidebarSectionHeaderCell.reuseId; return v }()
        case .projectHeader:
            cell = (tableView.makeView(withIdentifier: MacSidebarProjectHeaderCell.reuseId, owner: self) as? MacSidebarProjectHeaderCell)
                ?? { let v = MacSidebarProjectHeaderCell(); v.identifier = MacSidebarProjectHeaderCell.reuseId; return v }()
        case .thread:
            cell = (tableView.makeView(withIdentifier: MacSidebarThreadRowCell.reuseId, owner: self) as? MacSidebarThreadRowCell)
                ?? { let v = MacSidebarThreadRowCell(); v.identifier = MacSidebarThreadRowCell.reuseId; return v }()
        case .utilityRow:
            cell = (tableView.makeView(withIdentifier: MacSidebarUtilityRowCell.reuseId, owner: self) as? MacSidebarUtilityRowCell)
                ?? { let v = MacSidebarUtilityRowCell(); v.identifier = MacSidebarUtilityRowCell.reuseId; return v }()
        }
        configureCell(cell, entry: entry)
        return cell
    }

    private func configureCell(_ cell: NSView, entry: MacSidebarEntry) {
        guard let callbacks else { return }
        switch (cell, entry) {
        case (let c as MacSidebarSearchHitCell, .searchHit(_, let hit, let row)):
            c.configure(hit: hit, row: row, isSelected: entry.selectionTag == selectedTag, controlActive: controlActive)
        case (let c as MacSidebarTerminalAttentionCell, .terminalAttention(let terminal)):
            c.configure(
                terminal: terminal,
                onOpen: { callbacks.openTerminal(terminal) },
                onOpenConversation: { callbacks.openConversation($0) }
            )
        case (let c as MacSidebarSectionHeaderCell, .sectionHeader(let title, let kind, let count, let expanded, let isStatic, let topGap)):
            c.configure(title: title, kind: kind, count: count, expanded: expanded, topGap: topGap, onAdd: kind == "bots" ? callbacks.newBot : nil) {
                if !isStatic {
                    callbacks.toggleSection(kind)
                }
            }
        case (let c as MacSidebarProjectHeaderCell, .projectHeader(let project)):
            c.configure(
                project: project,
                onToggle: { callbacks.toggleProject(project.id) },
                onNewThread: { callbacks.newThreadInProject(project.id) },
                menuProvider: callbacks.projectMenu
            )
        case (let c as MacSidebarThreadRowCell, .thread(let row, let showsProject, let sectionKind, let dimmed, let tag)):
            c.configure(
                thread: row,
                showsProject: showsProject,
                sectionKind: sectionKind,
                isSelected: tag == selectedTag,
                controlActive: controlActive,
                dimmed: dimmed,
                menuProvider: callbacks.threadMenu
            )
        case (let c as MacSidebarUtilityRowCell, .utilityRow(_, let title, let slotWidth, let count, let expanded, let action)):
            c.configure(title: title, slotWidth: slotWidth, count: count, expanded: expanded) {
                switch action {
                case .showAllInSection(let kind): callbacks.showAllInSection(kind)
                case .showAllThreads(let pid): callbacks.showAllThreads(pid)
                case .toggleEarlier(let pid): callbacks.toggleEarlier(pid)
                case .showAllSearchResults: callbacks.showAllSearchResults()
                case .nothing: break
                }
            }
        default:
            break
        }
    }
}
