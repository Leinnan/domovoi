import App
import AppKit
import SwiftUI

/// Flattened row entries displayed inside the macOS virtualized `NSTableView`.
enum MacTranscriptEntry: Identifiable {
    case parent(ThreadLinkView, canMergeBack: Bool)
    case loadingEarlier(loading: Bool)
    case emptyHint(ThreadChrome)
    case line(PreparedTranscriptLine)
    case pendingSend(PendingSendView)
    case queued([QueuedMessageView], held: Bool)
    case working(status: String, since: Int64, activity: WorkingActivityView?, backgroundTasks: [BackgroundTaskView], threadId: String)
    case stopped(retryBlocked: Bool)
    case limitBanner(resets: String, plan: String)

    var id: String {
        switch self {
        case .parent: return "parent"
        case .loadingEarlier: return "earlier"
        case .emptyHint: return "empty"
        case .line(let line): return line.id
        case .pendingSend(let pending): return "pending-\(pending.id)"
        case .queued: return "queued"
        case .working: return "working"
        case .stopped: return "stopped"
        case .limitBanner: return "limit"
        }
    }

    /// Version token used to invalidate cached heights and determine whether a visible cell needs reconfiguration.
    var cacheToken: UInt64 {
        switch self {
        case .line(let line): return line.renderVersion
        case .parent(let link, let canMerge):
            var h = Hasher()
            h.combine(link.threadId); h.combine(link.title); h.combine(link.relation); h.combine(canMerge)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .loadingEarlier(let loading): return loading ? 1 : 0
        case .emptyHint(let chrome):
            var h = Hasher()
            h.combine(chrome.id); h.combine(chrome.projectTitle); h.combine(chrome.branch); h.combine(chrome.modelLabel); h.combine(chrome.interactionMode)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .pendingSend(let p):
            var h = Hasher()
            h.combine(p.id); h.combine(p.text); h.combine(p.state)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .queued(let items, let held):
            var h = Hasher()
            h.combine(held); h.combine(items.count)
            for item in items { h.combine(item.runId); h.combine(item.text); h.combine(item.canSteer) }
            return UInt64(bitPattern: Int64(h.finalize()))
        case .working(let status, let since, let activity, let tasks, let threadId):
            var h = Hasher()
            h.combine(status); h.combine(since); h.combine(activity?.kind); h.combine(activity?.stepItemId); h.combine(tasks.count); h.combine(threadId)
            for t in tasks { h.combine(t.id); h.combine(t.status); h.combine(t.progress); h.combine(t.label) }
            return UInt64(bitPattern: Int64(h.finalize()))
        case .stopped(let blocked): return blocked ? 1 : 0
        case .limitBanner(let resets, let plan):
            var h = Hasher()
            h.combine(resets); h.combine(plan)
            return UInt64(bitPattern: Int64(h.finalize()))
        }
    }

    func containsItem(_ itemId: String) -> Bool {
        if id == itemId { return true }
        if case .line(let line) = self { return line.contains(itemId) }
        return false
    }

    /// Whether this entry qualifies for the fast native AppKit `NSTextView` prose cell.
    /// Pure-prose streaming assistant replies also use this path (with an inline caret),
    /// avoiding `NSHostingController` diffing during streaming and cell-swap reloads on completion.
    var isNativeProseEligible: Bool {
        guard case .line(.item(let prepared)) = self else { return false }
        let item = prepared.item
        guard item.kind == "assistant", item.findMatches == 0, prepared.isPureProseAssistant else {
            return false
        }
        return item.blocks.allSatisfy { block in
            switch block.kind {
            case "paragraph", "heading":
                return true
            case "list_item":
                return block.taskChecked == nil && block.quoteDepth == 0
            default:
                return false
            }
        }
    }

    /// Whether this entry qualifies for the fast native AppKit user-bubble cell.
    var isNativeUserEligible: Bool {
        guard case .line(.item(let prepared)) = self else { return false }
        let item = prepared.item
        return item.kind == "user"
            && item.findMatches == 0
            && item.images.isEmpty
            && item.attachments.isEmpty
            && item.issueCard == nil
            && !item.text.isEmpty
    }
}

/// The transcript column's horizontal geometry, shared by the height measurement
/// and the cells' layout so the two can never disagree.
enum MacTranscriptColumn {
    /// Width a row lays its content out at inside a cell (or clip view) this wide.
    static func contentWidth(cellWidth: CGFloat) -> CGFloat {
        max(1, min(cellWidth, Space.column) - Space.gutter * 2)
    }

    /// Height-cache bucket for a clip view this wide. It follows the content width,
    /// not the clip width: a wide window's column is capped at `Space.column`, so a
    /// legacy scroller showing or hiding changes nothing a row measures.
    static func widthBucket(clipWidth: CGFloat) -> Int {
        Int(contentWidth(cellWidth: max(320, clipWidth)).rounded())
    }

    /// Leading edge of the column inside a cell. It is centred on the scroll view's
    /// whole frame rather than the cell, so the column stays put when a legacy
    /// scroller takes width from the cell, and clamped to stay clear of the scroller.
    static func columnX(cellWidth: CGFloat, scrollWidth: CGFloat?) -> CGFloat {
        let columnWidth = min(cellWidth, Space.column)
        let room = cellWidth - columnWidth
        let centred = floor(((scrollWidth ?? cellWidth) - columnWidth) / 2)
        return min(max(0, centred), room)
    }
}

/// Shared offscreen TextKit 1 layout engine for exact subpixel height measurement
/// matching `NativeProseCellView` and `NativeUserBubbleCellView`.
@MainActor
enum MacTranscriptMeasure {
    private static let storage = NSTextStorage()
    private static let layoutManager: NSLayoutManager = {
        let lm = NSLayoutManager()
        lm.addTextContainer(container)
        storage.addLayoutManager(lm)
        return lm
    }()
    private static let container: NSTextContainer = {
        let c = NSTextContainer(size: NSSize(width: Space.readable, height: .greatestFiniteMagnitude))
        c.lineFragmentPadding = 0
        return c
    }()

    static func height(for attributed: NSAttributedString, width: CGFloat) -> CGFloat {
        guard attributed.length > 0 else { return 20 }
        storage.setAttributedString(attributed)
        container.containerSize = NSSize(width: max(1, width), height: .greatestFiniteMagnitude)
        layoutManager.ensureLayout(for: container)
        return ceil(layoutManager.usedRect(for: container).height)
    }
}

/// Scales AppKit typography to match the user's `TranscriptTextScale` preference,
/// caching fonts and paragraph styles so prose layout avoids per-block/per-run allocations.
@MainActor
enum MacTranscriptTypography {
    private static var fontCache: [FontKey: NSFont] = [:]
    private static var paragraphCache: [ParagraphKey: NSParagraphStyle] = [:]

    private struct FontKey: Hashable {
        let kind: UInt8 // 0=body, 1=mono, 2=heading, 3=meta
        let sizeMilli: Int
        let bold: Bool
        let italic: Bool
    }

    private struct ParagraphKey: Hashable {
        let lineSpacingMilli: Int
        let spacingAfterMilli: Int
        let spacingBeforeMilli: Int
        let firstIndentMilli: Int
        let headIndentMilli: Int
    }

    private static func cachedParagraph(
        lineSpacing: CGFloat,
        spacingAfter: CGFloat,
        spacingBefore: CGFloat = 0,
        firstIndent: CGFloat = 0,
        headIndent: CGFloat = 0
    ) -> NSParagraphStyle {
        let key = ParagraphKey(
            lineSpacingMilli: Int((lineSpacing * 1000).rounded()),
            spacingAfterMilli: Int((spacingAfter * 1000).rounded()),
            spacingBeforeMilli: Int((spacingBefore * 1000).rounded()),
            firstIndentMilli: Int((firstIndent * 1000).rounded()),
            headIndentMilli: Int((headIndent * 1000).rounded())
        )
        if let hit = paragraphCache[key] { return hit }
        let p = NSMutableParagraphStyle()
        p.lineBreakMode = .byWordWrapping
        p.lineSpacing = lineSpacing
        p.paragraphSpacing = spacingAfter
        p.paragraphSpacingBefore = spacingBefore
        p.firstLineHeadIndent = firstIndent
        p.headIndent = headIndent
        paragraphCache[key] = p
        return p
    }

    private static func cachedVariant(of base: NSFont, kind: UInt8, bold: Bool, italic: Bool) -> NSFont {
        if !bold && !italic { return base }
        let key = FontKey(kind: kind, sizeMilli: Int((base.pointSize * 1000).rounded()), bold: bold, italic: italic)
        if let hit = fontCache[key] { return hit }
        var traits: NSFontTraitMask = []
        if bold { traits.insert(.boldFontMask) }
        if italic { traits.insert(.italicFontMask) }
        let converted = NSFontManager.shared.convert(base, toHaveTrait: traits)
        fontCache[key] = converted
        return converted
    }

    static func scaleFactor(for scale: TranscriptTextScale) -> CGFloat {
        switch scale {
        case .small: return 0.90
        case .default: return 1.00
        case .large: return 1.12
        case .extraLarge: return 1.26
        }
    }

    static func bodyFont(scale: CGFloat) -> NSFont {
        let size = round(NSFont.systemFontSize * scale)
        let key = FontKey(kind: 0, sizeMilli: Int((size * 1000).rounded()), bold: false, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.systemFont(ofSize: size)
        fontCache[key] = f
        return f
    }

    static func headingFont(level: UInt32, scale: CGFloat) -> NSFont {
        let base: CGFloat = level <= 1 ? 18 : level == 2 ? 15.5 : 14
        let size = round(base * scale)
        let key = FontKey(kind: 2, sizeMilli: Int((size * 1000).rounded()), bold: true, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.systemFont(ofSize: size, weight: .bold)
        fontCache[key] = f
        return f
    }

    static func monoFont(scale: CGFloat) -> NSFont {
        let size = round(NSFont.systemFontSize * 0.92 * scale)
        let key = FontKey(kind: 1, sizeMilli: Int((size * 1000).rounded()), bold: false, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
        fontCache[key] = f
        return f
    }

    static func metaSmallFont(scale: CGFloat) -> NSFont {
        let size = round(NSFont.smallSystemFontSize * 0.92 * scale)
        let key = FontKey(kind: 3, sizeMilli: Int((size * 1000).rounded()), bold: false, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.systemFont(ofSize: size)
        fontCache[key] = f
        return f
    }

    /// Converts a pure-prose `PreparedItem` into a single `NSAttributedString` for fast
    /// TextKit layout and native macOS selection (cached per `PreparedItem` & scale).
    static func attributedString(for prepared: PreparedItem, scale: CGFloat) -> NSAttributedString {
        prepared.macTextCache.attributed(scale: scale) {
            buildAttributedString(for: prepared, scale: scale)
        }
    }

    private static func buildAttributedString(for prepared: PreparedItem, scale: CGFloat) -> NSAttributedString {
        let result = NSMutableAttributedString()
        let body = bodyFont(scale: scale)
        let mono = monoFont(scale: scale)
        let blocks = prepared.item.blocks

        for (index, block) in blocks.enumerated() {
            let isLast = index == blocks.count - 1
            let baseFont: NSFont
            let baseKind: UInt8
            let paragraph: NSParagraphStyle
            switch block.kind {
            case "heading":
                baseFont = headingFont(level: block.level, scale: scale)
                baseKind = 2
                paragraph = cachedParagraph(
                    lineSpacing: 2.5,
                    spacingAfter: isLast ? 0 : Space.m,
                    spacingBefore: index == 0 ? 0 : Space.xs
                )
            case "list_item":
                baseFont = body
                baseKind = 0
                let indent = CGFloat(min(Int(block.level), 6)) * Space.l
                paragraph = cachedParagraph(
                    lineSpacing: 2.5,
                    spacingAfter: isLast ? 0 : Space.s,
                    firstIndent: indent,
                    headIndent: indent + 20
                )
                let bullet = block.continuation ? "    " : block.ordered ? "\(block.number). " : "•  "
                result.append(NSAttributedString(string: bullet, attributes: [
                    .font: baseFont,
                    .foregroundColor: NSColor.secondaryLabelColor,
                    .paragraphStyle: paragraph,
                ]))
            default:
                baseFont = body
                baseKind = 0
                paragraph = cachedParagraph(lineSpacing: 2.5, spacingAfter: isLast ? 0 : Space.m)
            }

            if block.runs.isEmpty {
                result.append(NSAttributedString(string: block.text, attributes: [
                    .font: baseFont,
                    .foregroundColor: NSColor.labelColor,
                    .paragraphStyle: paragraph,
                ]))
            } else {
                for run in block.runs {
                    let font = run.code
                        ? mono
                        : cachedVariant(of: baseFont, kind: baseKind, bold: run.bold, italic: run.italic)
                    var attrs: [NSAttributedString.Key: Any] = [
                        .font: font,
                        .foregroundColor: NSColor.labelColor,
                        .paragraphStyle: paragraph,
                    ]
                    if run.strike {
                        attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
                    }
                    if let link = run.link, let url = URL(string: link) {
                        attrs[.link] = url
                    } else if let wsPath = run.workspaceLink,
                              let encoded = wsPath.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed),
                              let url = URL(string: "domovoi-artifact://workspace?path=\(encoded)") {
                        attrs[.link] = url
                    }
                    result.append(NSAttributedString(string: run.text, attributes: attrs))
                }
            }

            if !isLast {
                result.append(NSAttributedString(string: "\n", attributes: [
                    .font: baseFont,
                    .paragraphStyle: paragraph,
                ]))
            }
        }
        if prepared.item.streaming {
            result.append(NSAttributedString(string: " ▍", attributes: [
                .font: body,
                .foregroundColor: NSColor.controlAccentColor,
            ]))
        }
        return result
    }

    static func userAttributedString(for text: String, scale: CGFloat) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [
            .font: bodyFont(scale: scale),
            .foregroundColor: NSColor.labelColor,
            .paragraphStyle: cachedParagraph(lineSpacing: 2, spacingAfter: 0),
        ])
    }
}

/// Read-only non-scrolling `NSTextView` that forwards scroll wheel events cleanly
/// to the enclosing transcript `NSScrollView` and handles workspace artifact links.
final class TranscriptNSTextView: NSTextView {
    var onOpenWorkspacePath: ((String) -> Void)?
    /// Asks about the selected text in a side chat; `nil` where that can't be done.
    var onAsk: ((String) -> Void)?

    /// The selection, unless it is only whitespace.
    var selectedText: String? {
        let range = selectedRange()
        guard range.length > 0, let text = textStorage?.attributedSubstring(from: range).string,
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return text
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = super.menu(for: event) ?? NSMenu()
        if onAsk != nil, selectedText != nil {
            let ask = NSMenuItem(title: "Ask in Side Chat", action: #selector(askAboutSelection), keyEquivalent: "l")
            ask.keyEquivalentModifierMask = [.command, .shift]
            ask.target = self
            ask.image = NSImage(systemSymbolName: MacMessageAction.ask.symbol, accessibilityDescription: nil)
            menu.insertItem(ask, at: 0)
            menu.insertItem(.separator(), at: 1)
        }
        return menu
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.modifierFlags.intersection(.deviceIndependentFlagsMask) == [.command, .shift],
           event.charactersIgnoringModifiers?.lowercased() == "l", window?.firstResponder === self,
           onAsk != nil, selectedText != nil {
            askAboutSelection()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    @objc private func askAboutSelection() {
        guard let text = selectedText else { return }
        onAsk?(text)
    }

    override func scrollWheel(with event: NSEvent) {
        nextResponder?.scrollWheel(with: event)
    }

    override func clicked(onLink link: Any, at charIndex: Int) {
        if let url = link as? URL, url.scheme == "domovoi-artifact",
           let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
           let path = comps.queryItems?.first(where: { $0.name == "path" })?.value {
            onOpenWorkspacePath?(path)
            return
        }
        super.clicked(onLink: link, at: charIndex)
    }
}

enum MacMessageAction {
    case copy, copyMarkdown, edit, fork, ask

    static func reply(canFork: Bool, canAsk: Bool = false) -> [Self] {
        [.copyMarkdown] + (canAsk ? [.ask] : []) + (canFork ? [.fork] : [])
    }

    var title: String {
        switch self {
        case .copy: return "Copy"
        case .copyMarkdown: return "Copy Markdown"
        case .edit: return "Edit and Send Again"
        case .fork: return "Fork from Here"
        case .ask: return "Ask in Side Chat"
        }
    }

    var symbol: String {
        switch self {
        case .copy, .copyMarkdown: return "doc.on.doc"
        case .edit: return "pencil"
        case .fork: return "arrow.branch"
        case .ask: return "text.bubble"
        }
    }
}

/// Shared by the native cells and the hosted SwiftUI message rows.
final class MacMessageActionsView: NSView {
    static let buttonSize = Size.iconButton
    /// The buttons' own inset (the fill under the pointer is drawn inside
    /// it) is the gap to the message above.
    static let rowHeight = buttonSize

    var onAction: ((MacMessageAction) -> Void)?
    var hovering = false {
        didSet { updateVisibility() }
    }

    private var buttons: [MacMessageActionButton] = []
    private var revealed: Bool { hovering || buttons.contains(where: \.hasKeyboardFocus) }

    static func width(actionCount: Int) -> CGFloat {
        CGFloat(actionCount) * buttonSize
    }

    func setActions(_ actions: [MacMessageAction]) {
        guard actions != buttons.map(\.messageAction) else { return }
        let previous = buttons
        buttons = actions.map { action in
            if let existing = previous.first(where: { $0.messageAction == action }) { return existing }
            let button = MacMessageActionButton(action)
            button.target = self
            button.action = #selector(performAction(_:))
            button.onFocusChange = { [weak self] in self?.updateVisibility() }
            addSubview(button)
            return button
        }
        for button in previous where !actions.contains(button.messageAction) {
            button.removeFromSuperview()
        }
        updateVisibility()
        needsLayout = true
    }

    override func layout() {
        super.layout()
        for (index, button) in buttons.enumerated() {
            let x = CGFloat(index) * Self.buttonSize
            button.frame = NSRect(x: x, y: 0, width: Self.buttonSize, height: Self.buttonSize)
        }
    }

    func place(trailingX: CGFloat, bottomY: CGFloat = 0) {
        let width = Self.width(actionCount: buttons.count)
        frame = NSRect(x: trailingX - Space.xs - width, y: bottomY, width: width, height: Self.buttonSize)
    }

    func resetInteraction() {
        if buttons.contains(where: \.hasKeyboardFocus) { window?.makeFirstResponder(nil) }
        hovering = false
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard revealed, let hit = super.hitTest(point), hit !== self else { return nil }
        return hit
    }

    private func updateVisibility() {
        let visible = revealed
        for button in buttons { button.revealed = visible }
    }

    @objc private func performAction(_ sender: MacMessageActionButton) {
        onAction?(sender.messageAction)
    }
}

private final class MacMessageActionButton: NSButton {
    let messageAction: MacMessageAction
    var onFocusChange: (() -> Void)?
    private(set) var hasKeyboardFocus = false
    private var pointerInside = false
    var revealed = false {
        didSet { if oldValue != revealed { needsDisplay = true } }
    }

    init(_ action: MacMessageAction) {
        messageAction = action
        super.init(frame: .zero)
        isBordered = false
        image = NSImage(systemSymbolName: action.symbol, accessibilityDescription: action.title)?
            .withSymbolConfiguration(.init(pointSize: action == .edit ? IconRole.pencilPointSize : IconRole.actionPointSize, weight: .medium))
        imagePosition = .imageOnly
        contentTintColor = .secondaryLabelColor
        toolTip = action.title
        setAccessibilityLabel(action.title)
        setButtonType(.momentaryChange)
        focusRingType = .exterior
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        hasKeyboardFocus = true
        onFocusChange?()
        return true
    }

    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        hasKeyboardFocus = false
        onFocusChange?()
        return true
    }

    override func mouseEntered(with event: NSEvent) {
        pointerInside = true
        needsDisplay = true
    }

    override func mouseExited(with event: NSEvent) {
        pointerInside = false
        needsDisplay = true
    }

    // Keep the button in the keyboard and accessibility order when its icon is quiet.
    override func draw(_ dirtyRect: NSRect) {
        guard revealed else { return }
        if pointerInside || isHighlighted {
            NSColor.labelColor.withAlphaComponent(isHighlighted ? 0.14 : 0.08).setFill()
            outline.fill()
        }
        super.draw(dirtyRect)
    }

    override var focusRingMaskBounds: NSRect {
        bounds.insetBy(dx: Space.xxs, dy: Space.xxs)
    }

    override func drawFocusRingMask() { outline.fill() }

    private var outline: NSBezierPath {
        NSBezierPath(roundedRect: focusRingMaskBounds, xRadius: Space.tight, yRadius: Space.tight)
    }
}

/// Fast native AppKit cell for pure-prose assistant messages.
final class NativeProseCellView: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacTranscript.NativeProse")

    private let textView: TranscriptNSTextView
    private let footerLabel = NSTextField(labelWithString: "")
    private let messageActions = MacMessageActionsView()
    private var trackingAreaRef: NSTrackingArea?

    private var boundItemId: String = ""
    private var boundVersion: UInt64 = 0
    private var boundScale: CGFloat = 0
    private var copyText: String = ""
    private var canFork = false
    private var onFork: ((String) -> Void)?
    /// Asks about this reply (an empty quote) or text selected in it.
    private var onAsk: ((String, String) -> Void)?

    override init(frame frameRect: NSRect) {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        let container = NSTextContainer(size: NSSize(width: Space.readable, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        textView = TranscriptNSTextView(frame: .zero, textContainer: container)

        super.init(frame: frameRect)
        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = false
        textView.textContainerInset = .zero
        textView.isVerticallyResizable = false
        textView.isHorizontallyResizable = false
        textView.linkTextAttributes = [
            .foregroundColor: NSColor.linkColor,
            .cursor: NSCursor.pointingHand,
        ]
        addSubview(textView)

        footerLabel.textColor = .tertiaryLabelColor
        footerLabel.isHidden = true
        addSubview(footerLabel)
        addSubview(messageActions)

        messageActions.onAction = { [weak self] action in
            switch action {
            case .copyMarkdown: self?.contextCopy()
            case .fork: self?.contextFork()
            case .ask: self?.contextAsk()
            default: break
            }
        }
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(
        prepared: PreparedItem,
        scale: CGFloat,
        onOpenWorkspacePath: @escaping (String) -> Void,
        onFork: @escaping (String) -> Void,
        onAsk: ((String, String) -> Void)?
    ) {
        self.onFork = onFork
        self.onAsk = onAsk
        textView.onOpenWorkspacePath = onOpenWorkspacePath
        let itemId = prepared.id
        textView.onAsk = onAsk.map { ask in { quote in ask(itemId, quote) } }
        copyText = prepared.item.text
        canFork = prepared.item.canForkHere
        messageActions.setActions(MacMessageAction.reply(canFork: canFork, canAsk: onAsk != nil))

        let needsTextUpdate = boundItemId != prepared.id || boundVersion != prepared.renderVersion || boundScale != scale
        if needsTextUpdate {
            boundItemId = prepared.id
            boundVersion = prepared.renderVersion
            boundScale = scale
            let attr = MacTranscriptTypography.attributedString(for: prepared, scale: scale)
            textView.textStorage?.setAttributedString(attr)
            if let footer = prepared.turnFooter {
                footerLabel.font = MacTranscriptTypography.metaSmallFont(scale: scale)
                footerLabel.stringValue = footer
                footerLabel.isHidden = false
            } else {
                footerLabel.isHidden = true
            }
            needsLayout = true
        }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        messageActions.resetInteraction()
        textView.setSelectedRange(NSRange(location: 0, length: 0))
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingAreaRef { removeTrackingArea(existing) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area)
        trackingAreaRef = area
    }

    override func mouseEntered(with event: NSEvent) {
        messageActions.hovering = true
    }

    override func mouseExited(with event: NSEvent) {
        messageActions.hovering = false
    }

    override func layout() {
        super.layout()
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + Space.gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width)
        let proseWidth = min(contentWidth, Space.readable)

        textView.textContainer?.containerSize = NSSize(width: proseWidth, height: .greatestFiniteMagnitude)
        let textHeight: CGFloat
        if let layoutManager = textView.layoutManager, let container = textView.textContainer {
            layoutManager.ensureLayout(for: container)
            textHeight = ceil(layoutManager.usedRect(for: container).height)
        } else {
            textHeight = 20
        }

        var actionsY: CGFloat = 0
        if !footerLabel.isHidden {
            let footerHeight = ceil(footerLabel.intrinsicContentSize.height)
            footerLabel.frame = NSRect(x: contentX, y: 0, width: contentWidth, height: footerHeight)
            actionsY = footerHeight + Space.xs
        }
        messageActions.place(trailingX: contentX + contentWidth, bottomY: actionsY)
        textView.frame = NSRect(x: contentX, y: actionsY + MacMessageActionsView.rowHeight, width: proseWidth, height: textHeight)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        let copyItem = NSMenuItem(title: "Copy Markdown", action: #selector(contextCopy), keyEquivalent: "")
        copyItem.target = self
        menu.addItem(copyItem)
        if onAsk != nil {
            let askItem = NSMenuItem(title: "Ask about This Message", action: #selector(contextAsk), keyEquivalent: "")
            askItem.target = self
            menu.addItem(askItem)
        }
        if canFork {
            let forkItem = NSMenuItem(title: "Fork from Here", action: #selector(contextFork), keyEquivalent: "")
            forkItem.target = self
            menu.addItem(forkItem)
        }
        return menu
    }

    @objc private func contextCopy() { Platform.copy(copyText) }
    @objc private func contextFork() { onFork?(boundItemId) }
    /// About the text selected in the reply, or the whole reply.
    @objc private func contextAsk() { onAsk?(boundItemId, textView.selectedText ?? "") }

    /// Exact synchronous height measurement for `NSTableViewDelegate.heightOfRow`,
    /// cached on `prepared.macTextCache` so layout & re-queries skip TextKit re-layout.
    static func measureHeight(prepared: PreparedItem, contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let proseWidth = min(contentWidth, Space.readable)
        let bucket = Int(proseWidth.rounded())
        if let hit = prepared.macTextCache.height(widthBucket: bucket, scale: scale) {
            return hit
        }
        let attr = MacTranscriptTypography.attributedString(for: prepared, scale: scale)
        var height = MacTranscriptMeasure.height(for: attr, width: proseWidth)
        if prepared.turnFooter != nil {
            let footerFont = MacTranscriptTypography.metaSmallFont(scale: scale)
            height += Space.xs + ceil(footerFont.ascender - footerFont.descender + footerFont.leading + 2)
        }
        let total = max(20, height) + MacMessageActionsView.rowHeight
        prepared.macTextCache.storeHeight(total, widthBucket: bucket, scale: scale)
        return total
    }
}

/// Fast native AppKit cell for plain user message bubbles.
final class NativeUserBubbleCellView: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacTranscript.NativeUser")

    private let bubbleView = NSView()
    private let textView: TranscriptNSTextView
    private let messageActions = MacMessageActionsView()
    private var trackingAreaRef: NSTrackingArea?

    private var boundItemId: String = ""
    private var boundVersion: UInt64 = 0
    private var boundScale: CGFloat = 0
    private var copyText: String = ""
    private var onEdit: ((String) -> Void)?

    override init(frame frameRect: NSRect) {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        let container = NSTextContainer(size: NSSize(width: 500, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        textView = TranscriptNSTextView(frame: .zero, textContainer: container)

        super.init(frame: frameRect)
        bubbleView.wantsLayer = true
        bubbleView.layer?.cornerRadius = Radius.bubble
        bubbleView.layer?.cornerCurve = .continuous
        addSubview(bubbleView)

        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = false
        textView.textContainerInset = .zero
        textView.isVerticallyResizable = false
        textView.isHorizontallyResizable = false
        bubbleView.addSubview(textView)

        addSubview(messageActions)
        messageActions.setActions([.copy, .edit])
        messageActions.onAction = { [weak self] action in
            switch action {
            case .copy: self?.contextCopy()
            case .edit: self?.contextEdit()
            default: break
            }
        }
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(prepared: PreparedItem, scale: CGFloat, onEdit: @escaping (String) -> Void) {
        self.onEdit = onEdit
        copyText = prepared.item.text
        bubbleView.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.14).cgColor

        if boundItemId != prepared.id || boundVersion != prepared.renderVersion || boundScale != scale {
            boundItemId = prepared.id
            boundVersion = prepared.renderVersion
            boundScale = scale
            textView.textStorage?.setAttributedString(
                prepared.macTextCache.attributed(scale: scale) {
                    MacTranscriptTypography.userAttributedString(for: prepared.item.text, scale: scale)
                }
            )
            needsLayout = true
        }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        messageActions.resetInteraction()
        textView.setSelectedRange(NSRange(location: 0, length: 0))
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        bubbleView.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.14).cgColor
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingAreaRef { removeTrackingArea(existing) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area)
        trackingAreaRef = area
    }

    override func mouseEntered(with event: NSEvent) { messageActions.hovering = true }
    override func mouseExited(with event: NSEvent) { messageActions.hovering = false }

    override func layout() {
        super.layout()
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + Space.gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width)
        let maxBubbleWidth = max(120, contentWidth - Space.xxl * 1.5)
        let maxTextWidth = max(40, maxBubbleWidth - Space.l * 2)

        let tightRect = textView.attributedString().boundingRect(
            with: NSSize(width: maxTextWidth, height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading]
        )
        let textWidth = min(maxTextWidth, ceil(tightRect.width) + 2)
        textView.textContainer?.containerSize = NSSize(width: textWidth, height: .greatestFiniteMagnitude)
        let textHeight: CGFloat
        if let layoutManager = textView.layoutManager, let container = textView.textContainer {
            layoutManager.ensureLayout(for: container)
            textHeight = max(ceil(tightRect.height), ceil(layoutManager.usedRect(for: container).height))
        } else {
            textHeight = ceil(tightRect.height)
        }

        let bubbleWidth = min(maxBubbleWidth, textWidth + Space.l * 2)
        let bubbleHeight = textHeight + Space.m * 2
        let bubbleX = contentX + contentWidth - bubbleWidth
        bubbleView.frame = NSRect(x: bubbleX, y: MacMessageActionsView.rowHeight, width: bubbleWidth, height: bubbleHeight)
        textView.frame = NSRect(x: Space.l, y: Space.m, width: textWidth, height: textHeight)
        messageActions.place(trailingX: contentX + contentWidth)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        let copyItem = NSMenuItem(title: "Copy", action: #selector(contextCopy), keyEquivalent: "")
        copyItem.target = self
        menu.addItem(copyItem)
        let editItem = NSMenuItem(title: "Edit and Send Again", action: #selector(contextEdit), keyEquivalent: "")
        editItem.target = self
        menu.addItem(editItem)
        return menu
    }

    @objc private func contextCopy() { Platform.copy(copyText) }
    @objc private func contextEdit() { onEdit?(copyText) }

    static func measureHeight(prepared: PreparedItem, contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let maxBubbleWidth = max(120, contentWidth - Space.xxl * 1.5)
        let maxTextWidth = max(40, maxBubbleWidth - Space.l * 2)
        let bucket = Int(maxTextWidth.rounded())
        if let hit = prepared.macTextCache.height(widthBucket: bucket, scale: scale) {
            return hit
        }
        let attr = prepared.macTextCache.attributed(scale: scale) {
            MacTranscriptTypography.userAttributedString(for: prepared.item.text, scale: scale)
        }
        let textHeight = MacTranscriptMeasure.height(for: attr, width: maxTextWidth)
        // Includes top turn gap `Space.m` + bubble vertical padding `Space.m * 2`.
        let total = max(36, textHeight + Space.m * 3) + MacMessageActionsView.rowHeight
        prepared.macTextCache.storeHeight(total, widthBucket: bucket, scale: scale)
        return total
    }
}

/// Recycled `NSTableCellView` wrapping a single persistent `NSHostingView<AnyView>`
/// for interactive SwiftUI cards (`StepGroup`, `StepRow`, code blocks, tables, plans, diffs, live rows).
final class HostedTranscriptCellView: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacTranscript.Hosted")

    /// A controller rather than a bare `NSHostingView`: it can measure its live view
    /// tree (`sizeThatFits(in:)`), which the view can't on macOS.
    private let hosting: NSHostingController<AnyView>
    private var hostingView: NSView { hosting.view }
    private var boundEntryId: String = ""
    private var boundToken: UInt64 = 0
    private var boundEpoch: UInt64 = 0

    override init(frame frameRect: NSRect) {
        hosting = NSHostingController(rootView: AnyView(EmptyView()))
        hosting.sizingOptions = []
        super.init(frame: frameRect)
        addSubview(hosting.view)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    /// The entry this cell currently shows.
    var hostedEntryId: String { boundEntryId }

    /// The height the row's SwiftUI content needs at `width`, measured from this
    /// cell's live view, so state such as an open disclosure counts. Nil before the
    /// cell has content. The proposed height is 0: the row's root fills any height
    /// it is offered (it pins the content to the top), so only a proposal below the
    /// content's own height returns that height.
    ///
    /// A row must size itself within one layout pass for this to hold: state set from
    /// its own geometry (`onGeometryChange`) lands a run-loop turn later, after this
    /// measurement, and the row's later report then corrects it (see `PlanFoldLayout`).
    func fittingHeight(width: CGFloat) -> CGFloat? {
        guard !boundEntryId.isEmpty, width > 1 else { return nil }
        let size = hosting.sizeThatFits(in: CGSize(width: width, height: 0))
        guard size.height.isFinite, size.height > 0 else { return nil }
        return ceil(size.height)
    }

    func configure(entryId: String, token: UInt64, epoch: UInt64, force: Bool = false, content: () -> AnyView) {
        if force || boundEntryId != entryId || boundToken != token || boundEpoch != epoch {
            boundEntryId = entryId
            boundToken = token
            boundEpoch = epoch
            hosting.rootView = content()
            needsLayout = true
        }
    }

    override func layout() {
        super.layout()
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + Space.gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width)
        hostingView.frame = NSRect(x: contentX, y: 0, width: contentWidth, height: bounds.height)
    }
}
