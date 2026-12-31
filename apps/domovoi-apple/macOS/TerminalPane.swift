import App
import AppKit
import SwiftUI

/// Terminals: the core emulates the screen (vt100); this view draws its
/// styled runs, measures how many cells fit, and forwards keystrokes.
struct TerminalPane: View {
    @ObservedObject var core: Core
    let terminal: TerminalPanelView
    /// The name being typed for the active terminal, while renaming it.
    @State private var renaming: String?

    /// `single`, `sideBySide` or `stacked`: how the thread's terminals are laid out.
    private var layout: String {
        guard let split = terminal.split else { return "single" }
        return split.stacked ? "stacked" : "sideBySide"
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.xs) {
                MevTerminalTabBar(
                    tabs: terminal.tabs.map { MevTerminalTab(id: $0.id, label: $0.label, running: $0.running, active: $0.active) },
                    onSelect: { core.update(.selectTerminal(terminalId: $0)) },
                    onClose: { core.update(.closeTerminal(terminalId: $0)) }
                )
                if let screen = terminal.active, !screen.exited {
                    Button(screen.watching ? "Interact" : "Watch") {
                        core.update(.setTerminalWatch(watching: !screen.watching))
                    }
                    .buttonStyle(.borderless)
                }
                if terminal.active?.exited == true {
                    Button("Open fresh shell") { core.update(.reopenTerminal) }
                        .buttonStyle(.borderless)
                }
                if terminal.canRename, let active = terminal.tabs.first(where: { $0.active }) {
                    Button { renaming = active.label } label: { Image(systemName: "pencil").font(IconRole.pencil) }
                        .buttonStyle(.icon)
                        .help("Rename terminal")
                        .accessibilityLabel("Rename \(active.label)")
                        .popover(isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
                            RenameTerminalForm(name: Binding(get: { renaming ?? "" }, set: { renaming = $0 })) { name in
                                core.update(.renameTerminal(label: name))
                                renaming = nil
                            } cancel: { renaming = nil }
                        }
                }
                Menu {
                    Picker("Layout", selection: Binding(get: { layout }, set: { core.update(.setTerminalSplit(mode: $0)) })) {
                        Label("Single Pane", systemImage: "rectangle").tag("single")
                        Label("Side by Side", systemImage: "rectangle.split.2x1").tag("sideBySide")
                        Label("Stacked", systemImage: "rectangle.split.1x2").tag("stacked")
                    }
                    .pickerStyle(.inline)
                } label: {
                    Image(systemName: layout == "stacked" ? "rectangle.split.1x2" : layout == "sideBySide" ? "rectangle.split.2x1" : "rectangle")
                        .iconGlyph()
                }
                .iconMenu()
                .help("Split the terminal")
                .accessibilityLabel("Terminal layout")
                .disabled(core.view.page == nil)
                Button { core.update(.clearTerminal) } label: { Image(systemName: "eraser") }
                    .buttonStyle(.icon)
                    .help("Clear the terminal and its scrollback")
                    .accessibilityLabel("Clear terminal")
                    .disabled(terminal.active?.watching != false || terminal.active?.exited != false)
                Button {
                    TerminalFocus.requested = true
                    core.update(.newTerminal)
                } label: { Image(systemName: "plus") }
                    .buttonStyle(.icon)
                    .help("New terminal")
                    .accessibilityLabel("New terminal")
            }
            .padding(.leading, Space.s)
            .padding(.trailing, Space.xs)
            .padding(.vertical, Space.xs)
            Divider()
            if let split = terminal.split {
                TerminalSplitPanes(core: core, split: split, activeId: terminal.active?.id)
            } else if let screen = terminal.active {
                TerminalScreen(screen: screen, input: .thread(core))
            } else {
                ContentUnavailableView("No terminal", systemImage: "terminal", description: Text(core.view.page == nil ? "Open a thread to use terminals." : "Press + to open one in the thread's folder."))
            }
        }
    }
}

/// A name for the active terminal, typed in a popover.
struct RenameTerminalForm: View {
    @Binding var name: String
    let save: (String) -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: Space.s) {
            TextField("Terminal name", text: $name)
                .frame(width: 220)
                .onSubmit(submit)
            HStack {
                Button("Cancel", action: cancel).keyboardShortcut(.cancelAction)
                Button("Rename", action: submit)
                    .keyboardShortcut(.defaultAction)
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(Space.m)
    }

    private func submit() {
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        if !trimmed.isEmpty { save(trimmed) }
    }
}

/// Two of the thread's terminals at once, side by side or one above the
/// other; the divider between them drags (from 15 % to 85 %), and clicking a
/// pane makes it the one that takes the keyboard.
struct TerminalSplitPanes: View {
    @ObservedObject var core: Core
    let split: TerminalSplitView
    let activeId: String?
    var body: some View {
        MevSplitPane(
            stacked: split.stacked,
            // The pane holds the position while it drags; the core gets the end.
            percent: Binding(get: { Double(split.percent) }, set: { _ in }),
            onCommit: { core.update(.resizeTerminalSplit(percent: UInt32($0.rounded()))) }
        ) {
            pane(split.left)
        } second: {
            pane(split.right)
        }
    }

    private func pane(_ screen: TerminalScreenView) -> some View {
        TerminalScreen(screen: screen, input: .pane(core, terminalId: screen.id), selected: screen.id == activeId)
            .overlay {
                Rectangle().strokeBorder(Color.accentColor.opacity(screen.id == activeId ? 0.5 : 0), lineWidth: 1)
            }
    }
}

/// Where a drawn terminal's input goes: the open thread's terminals, or the
/// server's Terminals workspace.
@MainActor
struct TerminalInput {
    let key: (_ key: String, _ text: String, _ ctrl: Bool, _ alt: Bool) -> Void
    let paste: (String) -> Void
    let scroll: (Int32) -> Void
    let resize: (_ rows: UInt32, _ cols: UInt32) -> Void
    /// Clears the screen and its scrollback; the core then sends ⌃L for a
    /// fresh prompt (⌘K stays the Command Palette). The workspace has none.
    var clear: (() -> Void)?
    /// Takes the keyboard from the other pane.
    var select: (() -> Void)?

    /// The thread's active terminal.
    static func thread(_ core: Core) -> TerminalInput {
        TerminalInput(
            key: { core.update(.terminalKey(key: $0, text: $1, ctrl: $2, alt: $3)) },
            paste: { core.update(.terminalPaste(text: $0)) },
            scroll: { core.update(.terminalScroll(lines: $0)) },
            resize: { core.update(.terminalResize(rows: $0, cols: $1)) },
            clear: { core.update(.clearTerminal) }
        )
    }

    /// One of the thread's two panes: sized on its own, and selected by a click.
    static func pane(_ core: Core, terminalId: String) -> TerminalInput {
        let thread = thread(core)
        return TerminalInput(
            key: thread.key,
            paste: thread.paste,
            scroll: thread.scroll,
            resize: { core.update(.terminalPaneResize(terminalId: terminalId, rows: $0, cols: $1)) },
            clear: thread.clear,
            select: { core.update(.selectTerminal(terminalId: terminalId)) }
        )
    }

    /// The workspace's selected terminal.
    static func workspace(_ core: Core, terminalId: String) -> TerminalInput {
        TerminalInput(
            key: { core.update(.workspaceKey(key: $0, text: $1, ctrl: $2, alt: $3)) },
            paste: { core.update(.workspacePaste(text: $0)) },
            scroll: { core.update(.workspaceScroll(lines: $0)) },
            resize: { core.update(.workspaceResize(terminalId: terminalId, rows: $0, cols: $1)) }
        )
    }
}

struct TerminalScreen: View {
    let screen: TerminalScreenView
    let input: TerminalInput
    /// The terminal the keyboard goes to.
    var selected = true
    @State private var focused = false

    private static let fontSize: CGFloat = 12
    fileprivate static let cell = MevTerminalFont.cellSize(for: MevTerminalFont.font(size: fontSize))

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                MevTerminalGridView(model: MevTerminalGridModel(screen), fontSize: Self.fontSize, focused: focused, inset: Space.tight) { rows, cols in
                    resize(rows, cols)
                }
                // The grid measures when it appears: again for another
                // terminal, or one taken over from watching.
                .id("\(screen.id) \(screen.watching)")
                KeyCatcher(focused: $focused, onKey: handle, menu: menu) { rows in
                    input.scroll(Int32(rows))
                }
                .frame(width: geo.size.width, height: geo.size.height)
                if screen.scrollbackOffset > 0 {
                    Button { input.scroll(-Int32(screen.scrollbackOffset)) } label: {
                        Label("\(screen.scrollbackOffset) of \(max(screen.scrollbackMax, screen.scrollbackOffset)) lines back", systemImage: "arrow.down.to.line").font(.caption)
                    }
                    .buttonStyle(.borderless)
                    .padding(Space.tight)
                    .background(.regularMaterial, in: Capsule())
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                    .help("Back to the live screen")
                }
                if screen.exited {
                    Text(screen.hasSavedScreen ? "Last saved screen" : screen.restored ? "Ended after server restart" : "Process exited").font(.caption).padding(Space.tight).background(.regularMaterial, in: Capsule()).padding(Space.s)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                }
            }
            .clipped()
            .onChange(of: focused) { _, now in
                if now, !selected { input.select?() }
            }
        }
    }

    private func resize(_ rows: Int, _ cols: Int) {
        input.resize(UInt32(rows), UInt32(cols))
    }

    private var screenText: String { screen.plainText }

    private func paste() {
        if let text = NSPasteboard.general.string(forType: .string) { input.paste(text) }
    }

    private func menu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(ClosureMenuItem("Copy Screen") { Platform.copy(screenText) })
        let pasteItem = ClosureMenuItem("Paste", action: paste)
        pasteItem.isEnabled = NSPasteboard.general.string(forType: .string) != nil
        menu.addItem(pasteItem)
        if let clear = input.clear {
            menu.addItem(.separator())
            menu.addItem(ClosureMenuItem("Clear", action: clear))
        }
        return menu
    }

    private func handle(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags
        if flags.contains(.command) {
            switch event.charactersIgnoringModifiers {
            case "v": paste(); return true
            // No selection to copy from: ⌘C copies what's on screen.
            case "c": Platform.copy(screenText); return true
            default: return false
            }
        }
        let ctrl = flags.contains(.control)
        let alt = flags.contains(.option)
        let named: String? = switch event.keyCode {
        case 36, 76: "enter"
        case 48: flags.contains(.shift) ? "backtab" : "tab"
        case 51: "backspace"
        case 53: "escape"
        case 117: "delete"
        case 123: "left"
        case 124: "right"
        case 125: "down"
        case 126: "up"
        case 115: "home"
        case 119: "end"
        case 116: "pageup"
        case 121: "pagedown"
        default: nil
        }
        if let named {
            input.key(named, "", ctrl, alt)
            return true
        }
        let text = ctrl ? (event.charactersIgnoringModifiers ?? "") : (event.characters ?? "")
        guard !text.isEmpty else { return false }
        input.key("char", text, ctrl, alt && !ctrl)
        return true
    }
}

/// Whether the next terminal to appear takes the keyboard: only when asked
/// for (+, Show Terminal), so a terminal appearing never takes it from the
/// message field mid-sentence.
@MainActor
enum TerminalFocus {
    static var requested = false
}

/// A menu item that runs a closure.
final class ClosureMenuItem: NSMenuItem {
    private let run: () -> Void

    init(_ title: String, action run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(runAction), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("init(coder:) is not used") }

    @objc private func runAction() { run() }
}

/// A focusable AppKit view that receives key events for the terminal.
struct KeyCatcher: NSViewRepresentable {
    @Binding var focused: Bool
    let onKey: (NSEvent) -> Bool
    let menu: () -> NSMenu
    /// Rows to look back (negative: towards the live screen).
    var scroll: (Int) -> Void = { _ in }

    func makeNSView(context: Context) -> KeyView {
        let view = KeyView()
        updateNSView(view, context: context)
        view.onFocus = { focused = $0 }
        return view
    }

    func updateNSView(_ view: KeyView, context: Context) {
        view.onKey = onKey
        view.makeMenu = menu
        view.onScroll = scroll
        if TerminalFocus.requested {
            TerminalFocus.requested = false
            DispatchQueue.main.async { view.window?.makeFirstResponder(view) }
        }
    }

    final class KeyView: NSView {
        var onKey: ((NSEvent) -> Bool)?
        var onFocus: ((Bool) -> Void)?
        var makeMenu: (() -> NSMenu)?
        var onScroll: ((Int) -> Void)?
        /// Wheel and trackpad deltas not yet a whole row.
        private var pending: CGFloat = 0

        /// The wheel or a trackpad looks back through the history.
        override func scrollWheel(with event: NSEvent) {
            let rowHeight = TerminalScreen.cell.height
            pending += event.hasPreciseScrollingDeltas ? event.scrollingDeltaY / rowHeight : event.scrollingDeltaY * 3
            let rows = Int(pending.rounded(.towardZero))
            guard rows != 0 else { return }
            pending -= CGFloat(rows)
            onScroll?(rows)
        }

        override func menu(for event: NSEvent) -> NSMenu? { makeMenu?() }

        override var acceptsFirstResponder: Bool { true }

        override func becomeFirstResponder() -> Bool {
            onFocus?(true)
            return true
        }

        override func resignFirstResponder() -> Bool {
            onFocus?(false)
            return true
        }

        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(self)
        }

        override func keyDown(with event: NSEvent) {
            if onKey?(event) != true { super.keyDown(with: event) }
        }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard window?.firstResponder === self else { return false }
            return onKey?(event) ?? false
        }
    }
}
