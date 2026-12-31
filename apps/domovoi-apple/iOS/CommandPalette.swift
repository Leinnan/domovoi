import App
import SwiftUI

/// The command palette (⌘K on iPad, the command button on iPhone): the
/// core's list of threads, projects and actions, run by `run` (iOS moves
/// between screens itself).
struct PaletteScreen: View {
    @ObservedObject var core: Core
    let run: (PaletteItemView) -> Void
    @State private var query = ""

    /// The Mac's side panel toggle has nothing to do here.
    static let hidden: Set<String> = ["action:toggle-panel"]

    private var palette: PaletteView? { core.view.palette }
    private var items: [PaletteItemView] { (palette?.items ?? []).filter { !Self.hidden.contains($0.id) } }

    var body: some View {
        let shown = items
        let filesMode = palette?.searchesFiles == true
        // A bot's row wears its picture instead of a symbol.
        let looks = Dictionary(shown.compactMap { item in item.itemLook.map { (item.id, $0) } }, uniquingKeysWith: { first, _ in first })
        NavigationStack {
            MevCommandPalette(
                prompt: palette?.prompt ?? "",
                items: shown.map(row),
                modeTitle: filesMode ? palette?.modeTitle : nil,
                searching: palette?.searching == true,
                emptyMessage: filesMode ? palette?.prompt : nil,
                query: Binding(get: { query }, set: { q in
                    query = q
                    if q != palette?.query { core.update(.setPaletteQuery(query: q)) }
                }),
                highlighted: highlight(shown),
                onSelect: { picked in
                    if let item = shown.first(where: { $0.id == picked.id }) { run(item) }
                },
                onBackOrCancel: back
            ) { row in
                if let look = looks[row.id] {
                    BotPicture(look: look, size: Size.listIcon)
                } else {
                    MevPaletteSymbol(row.symbol)
                }
            }
            // A new mode starts at the top with the field focused.
            .id(palette?.mode)
            .navigationTitle("Command Palette")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    // Escape on a hardware keyboard: back to the commands
                    // from a file search, closed from the commands.
                    Button(filesMode ? "Back" : "Cancel", action: back)
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
        .onAppear { query = palette?.query ?? "" }
        // A new mode starts with an empty field (the core cleared its query).
        .onChange(of: palette?.mode) { _, _ in query = palette?.query ?? "" }
    }

    /// The core's highlight as an index into the rows shown. The core counts
    /// the hidden items too: on one of those, the next shown one is it.
    private func highlight(_ shown: [PaletteItemView]) -> Binding<Int> {
        let all = palette?.items ?? []
        let at = Int(palette?.highlighted ?? 0)
        let index: Int = {
            guard !all.isEmpty else { return 0 }
            let next = (0..<all.count).lazy.map { all[(at + $0) % all.count] }.first { !Self.hidden.contains($0.id) }
            return shown.firstIndex { $0.id == next?.id } ?? 0
        }()
        return Binding(get: { index }, set: { to in
            guard shown.indices.contains(to), let full = all.firstIndex(where: { $0.id == shown[to].id }) else { return }
            core.update(.movePalette(delta: Int32(full - at)))
        })
    }

    private func back() {
        if palette?.searchesFiles == true {
            core.update(.setPaletteMode(mode: "commands"))
        } else {
            core.update(.closePalette)
        }
    }

    private func row(_ item: PaletteItemView) -> MevPaletteItem {
        MevPaletteItem(
            id: item.id,
            title: item.title,
            subtitle: item.subtitle,
            symbol: item.symbol,
            // Shortcuts mean something with a hardware keyboard: on iPad.
            shortcut: Platform.isPhone ? "" : item.shortcut,
            monospaced: item.kind == "match"
        )
    }
}
