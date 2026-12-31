import App
import GameController
import SwiftUI
import UIKit

/// Terminals on iPhone: the core emulates the screen; this view draws it,
/// fits rows and columns to the space above the keyboard, and sends keys from
/// the software keyboard plus a row of terminal keys.
struct TerminalScreenIOS: View {
    @ObservedObject var core: Core
    @State private var typing = false
    /// The screen's text in a sheet, to select part of it.
    @State private var selecting: String?
    /// 11 points at the default text size, following the user's setting.
    @ScaledMetric(relativeTo: .caption) private var baseSize: CGFloat = 11
    /// The terminal's own text size, on top of the system's (Larger / Smaller Text).
    @AppStorage("terminalTextScale") private var textScale: Double = 1
    private var fontSize: CGFloat { baseSize * textScale }

    private var terminal: TerminalPanelView { core.view.panelTerminal }
    /// The name being typed for the active terminal, while renaming it.
    @State private var renaming: String?

    /// `single`, `sideBySide` or `stacked`: how the thread's terminals are laid out.
    private var layout: String {
        guard let split = terminal.split else { return "single" }
        return split.stacked ? "stacked" : "sideBySide"
    }

    /// The screen's margin inside its frame: the text, the cursor and the
    /// rows and columns that fit all count from it.
    private let inset = Space.tight

    private var cell: CGSize { MevTerminalFont.cellSize(for: MevTerminalFont.font(size: fontSize)) }

    var body: some View {
        VStack(spacing: 0) {
            if terminal.tabs.count > 1 {
                MevTerminalTabBar(
                    tabs: terminal.tabs.map { MevTerminalTab(id: $0.id, label: $0.label, running: $0.running, active: $0.active) },
                    onSelect: { core.update(.selectTerminal(terminalId: $0)) }
                )
                .padding(Space.s)
                Divider()
            }
            if let split = terminal.split {
                splitPanes(split)
            } else if let screen = terminal.active {
                screenView(screen)
            } else {
                ContentUnavailableView("No terminal", systemImage: "terminal", description: Text("Opening one in the thread's folder…"))
            }
        }
        .navigationTitle("Terminal")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button { core.update(.newTerminal) } label: { Image(systemName: "plus") }
                .accessibilityLabel("New terminal")
            if let id = terminal.active?.id {
                Menu {
                    if let screen = terminal.active {
                        if !screen.exited {
                            Button(screen.watching ? "Interact" : "Watch") {
                                typing = false
                                core.update(.setTerminalWatch(watching: !screen.watching))
                            }
                        }
                        Button("Copy Screen", systemImage: "doc.on.doc") { Platform.copy(screen.plainText) }
                        Button("Select Text…", systemImage: "selection.pin.in.out") { selecting = screen.plainText }
                    }
                    if terminal.active?.exited == true {
                        Button("Open fresh shell", systemImage: "terminal") { core.update(.reopenTerminal) }
                    }
                    if terminal.canRename, let active = terminal.tabs.first(where: { $0.active }) {
                        Button("Rename…", systemImage: "pencil") { renaming = active.label }
                    }
                    Picker(selection: Binding(get: { layout }, set: { core.update(.setTerminalSplit(mode: $0)) })) {
                        Label("Single Pane", systemImage: "rectangle").tag("single")
                        Label("Side by Side", systemImage: "rectangle.split.2x1").tag("sideBySide")
                        Label("Stacked", systemImage: "rectangle.split.1x2").tag("stacked")
                    } label: { Label("Layout", systemImage: "rectangle.split.2x1") }
                    .pickerStyle(.menu)
                    Button("Clear", systemImage: "eraser") { core.update(.clearTerminal) }
                        .disabled(terminal.active?.watching != false || terminal.active?.exited != false)
                    Section("Text Size") {
                        Button("Larger", systemImage: "textformat.size.larger") { textScale = min(2, textScale + 0.15) }
                            .disabled(textScale >= 2)
                        Button("Smaller", systemImage: "textformat.size.smaller") { textScale = max(0.6, textScale - 0.15) }
                            .disabled(textScale <= 0.6)
                        if textScale != 1 { Button("Default", systemImage: "arrow.counterclockwise") { textScale = 1 } }
                    }
                    Button("Close Terminal", systemImage: "xmark", role: .destructive) { core.update(.closeTerminal(terminalId: id)) }
                } label: { Image(systemName: "ellipsis.circle") }
                .accessibilityLabel("Terminal actions")
            }
        }
        .onAppear { core.update(.showPanel(tab: "terminal")) }
        .alert("Rename Terminal", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Terminal name", text: Binding(get: { renaming ?? "" }, set: { renaming = $0 }))
            Button("Cancel", role: .cancel) { renaming = nil }
            Button("Rename") {
                let name = (renaming ?? "").trimmingCharacters(in: .whitespaces)
                if !name.isEmpty { core.update(.renameTerminal(label: name)) }
                renaming = nil
            }
        }
        .sheet(item: Binding(get: { selecting.map(SelectableText.init) }, set: { selecting = $0?.text })) { item in
            SelectTextSheet(text: item.text)
        }
    }

    /// One terminal's screen; `pane` when it is one of two, sized on its own,
    /// with `selected` the one the keyboard goes to.
    @ViewBuilder
    private func screenView(_ screen: TerminalScreenView, pane: Bool = false, selected: Bool = true) -> some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                MevTerminalGridView(model: MevTerminalGridModel(screen), fontSize: MevTerminalFont.clamp(fontSize), focused: typing && selected, inset: inset) { rows, cols in
                    resize(rows, cols, screen, pane: pane)
                }
                // The grid measures when it appears: again for another
                // terminal, or one taken over from watching.
                .id("\(screen.id) \(screen.watching)")
                TerminalKeyInput(active: typingBinding(screen, pane: pane, selected: selected), cellHeight: cell.height, readOnly: screen.watching || screen.exited) { key, text, ctrl, alt in
                    core.update(.terminalKey(key: key, text: text, ctrl: ctrl, alt: alt))
                } paste: { text in
                    core.update(.terminalPaste(text: text))
                } scroll: { lines in
                    core.update(.terminalScroll(lines: Int32(lines)))
                }
                .frame(width: geo.size.width, height: geo.size.height)
                // Looking back through the history: the way down.
                if screen.scrollbackOffset > 0 {
                    Button {
                        core.update(.terminalScroll(lines: -Int32(screen.scrollbackOffset)))
                    } label: {
                        Label("\(screen.scrollbackOffset) of \(max(screen.scrollbackMax, screen.scrollbackOffset)) lines back", systemImage: "arrow.down.to.line")
                            .font(TypeRole.meta.weight(.medium))
                            .padding(.horizontal, Space.m)
                            .frame(minHeight: Size.chip)
                            .glassChip()
                    }
                    .buttonStyle(.plain)
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                    .accessibilityLabel("Back to the live screen")
                }
                if screen.exited {
                    // A chip like the tabs and the way back down.
                    HStack(spacing: Space.s) {
                        Text(screen.hasSavedScreen ? "Last saved screen" : screen.restored ? "Ended after server restart" : "Process exited").font(TypeRole.meta)
                        Button("New Terminal") { core.update(.newTerminal) }
                            .font(TypeRole.meta.weight(.semibold))
                            .buttonStyle(.borderless)
                    }
                    .padding(.horizontal, Space.m)
                    .frame(minHeight: Size.chip)
                    .glassChip()
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                }
            }
            .clipped()
        }
    }

    /// The keyboard for a screen: a tap on the pane that isn't selected
    /// selects it first, so keys go where the user tapped.
    private func typingBinding(_ screen: TerminalScreenView, pane: Bool, selected: Bool) -> Binding<Bool> {        Binding(get: { typing && selected }, set: { now in
            typing = now
            if now, pane, !selected { core.update(.selectTerminal(terminalId: screen.id)) }
        })
    }

    /// Two terminals at once, side by side or stacked, with a divider that drags.
    private func splitPanes(_ split: TerminalSplitView) -> some View {
        MevSplitPane(
            stacked: split.stacked,
            // The pane holds the position while it drags; the core gets the end.
            percent: Binding(get: { Double(split.percent) }, set: { _ in }),
            onCommit: { core.update(.resizeTerminalSplit(percent: UInt32($0.rounded()))) }
        ) {
            screenView(split.left, pane: true, selected: split.left.id == terminal.active?.id)
        } second: {
            screenView(split.right, pane: true, selected: split.right.id == terminal.active?.id)
        }
    }

    private func resize(_ rows: Int, _ cols: Int, _ screen: TerminalScreenView, pane: Bool) {
        // A phone's smallest: what the shell can still be read in.
        let cols = UInt32(max(20, cols)), rows = UInt32(max(4, rows))
        guard cols != screen.cols || rows != screen.rows else { return }
        if pane {
            core.update(.terminalPaneResize(terminalId: screen.id, rows: rows, cols: cols))
        } else {
            core.update(.terminalResize(rows: rows, cols: cols))
        }
    }
}

/// An invisible responder over the screen: a tap shows the keyboard, typed
/// characters, the accessory row's keys and a hardware keyboard's arrows,
/// Esc, Tab, Control and Option go to the terminal.
struct TerminalKeyInput: UIViewRepresentable {
    @Binding var active: Bool
    /// One row's height: a drag moves through the history a row at a time.
    var cellHeight: CGFloat = 14
    var readOnly = false
    /// (key, text, ctrl, alt)
    let key: (String, String, Bool, Bool) -> Void
    let paste: (String) -> Void
    /// Rows to look back (negative: towards the live screen).
    var scroll: (Int) -> Void = { _ in }

    func makeUIView(context: Context) -> KeyView {
        let view = KeyView()
        view.onKey = key
        view.onPaste = paste
        view.onScroll = scroll
        view.cellHeight = cellHeight
        view.readOnly = readOnly
        view.onActive = { active in DispatchQueue.main.async { self.active = active } }
        return view
    }

    func updateUIView(_ view: KeyView, context: Context) {
        view.onKey = key
        view.onPaste = paste
        view.onScroll = scroll
        view.cellHeight = cellHeight
        view.readOnly = readOnly
        if readOnly && view.isFirstResponder { _ = view.resignFirstResponder() }
    }

    final class KeyView: UIView, UIKeyInput {
        var onKey: (String, String, Bool, Bool) -> Void = { _, _, _, _ in }
        var onPaste: (String) -> Void = { _ in }
        var onActive: (Bool) -> Void = { _ in }
        var onScroll: (Int) -> Void = { _ in }
        var cellHeight: CGFloat = 14
        var readOnly = false
        /// The drag's rows already sent.
        private var scrolledRows = 0
        /// Auto-focus with a hardware keyboard, unless the user dismissed it.
        private let focus = MevTerminalFocusController()
        private var ctrl: Bool { keyBar.ctrlActive }
        private var alt: Bool { keyBar.altActive }
        private var keyboardObservers: [NSObjectProtocol] = []

        override init(frame: CGRect) {
            super.init(frame: frame)
            backgroundColor = .clear
            addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
            let pan = UIPanGestureRecognizer(target: self, action: #selector(panned(_:)))
            pan.allowedScrollTypesMask = .continuous
            addGestureRecognizer(pan)
            let center = NotificationCenter.default
            for name in [Notification.Name.GCKeyboardDidConnect, .GCKeyboardDidDisconnect] {
                keyboardObservers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.applyHardwareFocus() }
                })
            }
        }

        isolated deinit {
            for observer in keyboardObservers {
                NotificationCenter.default.removeObserver(observer)
            }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            applyHardwareFocus()
        }

        private func applyHardwareFocus() {
            guard window != nil, !readOnly else { return }
            let wantsFocus = focus.shouldFocus(isActive: true, readOnly: readOnly)
            if wantsFocus && !isFirstResponder {
                _ = becomeFirstResponder()
            } else if !wantsFocus && isFirstResponder && !focus.softKeyboardRequested {
                _ = resignFirstResponder()
            }
        }

        /// Dragging down looks back through the history, as scrolling does.
        @objc private func panned(_ pan: UIPanGestureRecognizer) {
            switch pan.state {
            case .began: scrolledRows = 0
            case .changed:
                let rows = Int((pan.translation(in: self).y / max(cellHeight, 1)).rounded(.towardZero))
                if rows != scrolledRows {
                    onScroll(rows - scrolledRows)
                    scrolledRows = rows
                }
            default: break
            }
        }

        required init?(coder: NSCoder) { fatalError() }

        @objc private func tapped() {
            if isFirstResponder {
                focus.dismissKeyboard()
                _ = resignFirstResponder()
            } else {
                focus.requestKeyboard()
                _ = becomeFirstResponder()
            }
        }

        override var canBecomeFirstResponder: Bool { !readOnly }

        // ⌘V on a hardware keyboard, and Paste from the edit menu.
        override func paste(_ sender: Any?) {
            if let text = UIPasteboard.general.string { onPaste(text) }
        }

        override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
            if action == #selector(paste(_:)) { return UIPasteboard.general.hasStrings }
            return super.canPerformAction(action, withSender: sender)
        }

        override func becomeFirstResponder() -> Bool {
            let ok = super.becomeFirstResponder()
            if ok { onActive(true) }
            return ok
        }

        override func resignFirstResponder() -> Bool {
            let ok = super.resignFirstResponder()
            if ok { onActive(false) }
            return ok
        }

        // Plain keyboard: no autocorrect, capitals or smart punctuation.
        var autocorrectionType: UITextAutocorrectionType = .no
        var autocapitalizationType: UITextAutocapitalizationType = .none
        var spellCheckingType: UITextSpellCheckingType = .no
        var smartQuotesType: UITextSmartQuotesType = .no
        var smartDashesType: UITextSmartDashesType = .no
        var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
        var keyboardType: UIKeyboardType = .asciiCapable

        var hasText: Bool { true }

        func insertText(_ text: String) {
            if text == "\n" {
                onKey("enter", "", ctrl, alt)
                resetModifiers()
            } else if ctrl || alt {
                onKey("char", ctrl ? text.lowercased() : text, ctrl, alt)
                resetModifiers()
            } else {
                onKey("char", text, false, false)
            }
        }

        func deleteBackward() {
            onKey("backspace", "", ctrl, alt)
            resetModifiers()
        }

        // A hardware keyboard: keys the software keyboard has no way to type.
        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            var handled = false
            for press in presses {
                guard let key = press.key else { continue }
                let control = key.modifierFlags.contains(.control) || ctrl
                let option = key.modifierFlags.contains(.alternate) || alt
                let named: String? = switch key.keyCode {
                case .keyboardUpArrow: "up"
                case .keyboardDownArrow: "down"
                case .keyboardLeftArrow: "left"
                case .keyboardRightArrow: "right"
                case .keyboardEscape: "escape"
                case .keyboardTab: "tab"
                case .keyboardHome: "home"
                case .keyboardEnd: "end"
                case .keyboardPageUp: "pageup"
                case .keyboardPageDown: "pagedown"
                case .keyboardDeleteForward: "delete"
                default: nil
                }
                if let named {
                    onKey(named, "", control, option)
                    resetModifiers()
                    handled = true
                } else if control || option, !key.charactersIgnoringModifiers.isEmpty {
                    onKey("char", key.charactersIgnoringModifiers.lowercased(), control, option)
                    resetModifiers()
                    handled = true
                }
            }
            // Everything else (plain typing) arrives through `insertText`.
            if !handled { super.pressesBegan(presses, with: event) }
        }

        /// Built once: a new bar on every read left the Control key's
        /// highlight on a bar no longer shown.
        override var inputAccessoryView: UIView? { keyBar }

        private lazy var keyBar: MevTerminalKeyBar = {
            let bar = MevTerminalKeyBar()
            bar.onKey = { [weak self] key, ctrl, alt in self?.press(key, ctrl: ctrl, alt: alt) }
            bar.onHideKeyboard = { [weak self] in
                guard let self else { return }
                self.focus.dismissKeyboard()
                _ = self.resignFirstResponder()
            }
            return bar
        }()

        /// A key of the bar. Control and Option carry over to arrows, Tab and
        /// navigation keys too; the bar lets go of them afterwards.
        private func press(_ key: MevTerminalKeyBar.Key, ctrl: Bool, alt: Bool) {
            let named: String
            switch key {
            case .esc: named = "escape"
            case .tab: named = "tab"
            case .up: named = "up"
            case .down: named = "down"
            case .left: named = "left"
            case .right: named = "right"
            case .home: named = "home"
            case .end: named = "end"
            case .pageUp: named = "pageup"
            case .pageDown: named = "pagedown"
            case .interrupt: return onKey("char", "c", true, false)
            case .text(let typed): return insertText(typed)
            case .paste:
                if let text = UIPasteboard.general.string { onPaste(text) }
                return
            // The bar's own toggles.
            case .ctrl, .alt: return
            }
            onKey(named, "", ctrl, alt)
        }

        private func resetModifiers() {
            keyBar.clearModifiers()
        }
    }
}

/// `sheet(item:)` needs Identifiable.
private struct SelectableText: Identifiable {
    let text: String
    var id: String { text }
}
