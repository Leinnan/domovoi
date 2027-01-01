import App
import AppKit
import SwiftUI

/// The transcript column's horizontal geometry, shared by the height measurement
/// and the cells' layout so the two can never disagree.
enum MacTranscriptColumn {
    /// Width a row lays its content out at inside a cell (or clip view) this wide.
    static func contentWidth(cellWidth: CGFloat, gutter: CGFloat = Space.gutter) -> CGFloat {
        max(1, min(cellWidth, Space.column) - gutter * 2)
    }

    /// Height-cache bucket for a clip view this wide. It follows the content width,
    /// not the clip width: a wide window's column is capped at `Space.column`, so a
    /// legacy scroller showing or hiding changes nothing a row measures.
    static func widthBucket(clipWidth: CGFloat, gutter: CGFloat = Space.gutter) -> Int {
        Int(contentWidth(cellWidth: max(200, clipWidth), gutter: gutter).rounded())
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
        let lm = InlineCodeLayoutManager()
        lm.addTextContainer(container)
        storage.addLayoutManager(lm)
        return lm
    }()
    private static let container: NSTextContainer = {
        let c = NSTextContainer(size: NSSize(width: Reading.column, height: .greatestFiniteMagnitude))
        c.lineFragmentPadding = 0
        return c
    }()

    /// The height of `attributed` with lines `width` wide.
    static func height(for attributed: NSAttributedString, width: CGFloat, padding: CGFloat = 0) -> CGFloat {
        guard attributed.length > 0 else { return 20 }
        return ceil(size(for: attributed, width: width, padding: padding).height)
    }

    /// The room `attributed` takes with lines no wider than `width`.
    static func size(for attributed: NSAttributedString, width: CGFloat, padding: CGFloat = 0) -> CGSize {
        storage.setAttributedString(attributed)
        container.lineFragmentPadding = padding
        container.containerSize = NSSize(width: max(1, width) + padding * 2, height: .greatestFiniteMagnitude)
        layoutManager.ensureLayout(for: container)
        return layoutManager.usedRect(for: container).size
    }
}

extension NSAttributedString.Key {
    /// Inline code, drawn on a tile.
    static let inlineCode = NSAttributedString.Key("DomovoiInlineCode")
    /// A quote, with how far from the edge the bar beside it is.
    static let quoteBar = NSAttributedString.Key("DomovoiQuoteBar")
}

/// Draws the rounded tile behind inline code and the bar beside a quote, under the selection.
private extension NSTextView {
    /// Marks behind every place `query` appears, ignoring case. The marks are
    /// the layout's own: the text, and a selection in it, stay as they are.
    func markFinds(_ query: String) {
        guard let layoutManager, let text = textStorage?.string as NSString? else { return }
        let all = NSRange(location: 0, length: text.length)
        layoutManager.removeTemporaryAttribute(.backgroundColor, forCharacterRange: all)
        guard !query.isEmpty else { return }
        var rest = all
        while true {
            let found = text.range(of: query, options: .caseInsensitive, range: rest)
            guard found.location != NSNotFound else { return }
            layoutManager.addTemporaryAttribute(
                .backgroundColor, value: NSColor.systemYellow.withAlphaComponent(0.4), forCharacterRange: found)
            rest = NSRange(location: NSMaxRange(found), length: text.length - NSMaxRange(found))
        }
    }
}

final class InlineCodeLayoutManager: NSLayoutManager {
    override func drawBackground(forGlyphRange glyphsToShow: NSRange, at origin: NSPoint) {
        drawQuoteBars(forGlyphRange: glyphsToShow, at: origin)
        drawTiles(forGlyphRange: glyphsToShow, at: origin)
        super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
    }

    private func drawQuoteBars(forGlyphRange shown: NSRange, at origin: NSPoint) {
        guard let textStorage else { return }
        let characters = characterRange(forGlyphRange: shown, actualGlyphRange: nil)
        let all = NSRange(location: 0, length: textStorage.length)
        textStorage.enumerateAttribute(.quoteBar, in: characters) { value, part, _ in
            guard let inset = value as? CGFloat,
                  let font = textStorage.attribute(.font, at: part.location, effectiveRange: nil) as? NSFont else { return }
            // One paragraph at a time: the gap to the next quote stays open.
            var at = part.location
            while at < NSMaxRange(part) {
                let paragraph = (textStorage.string as NSString).paragraphRange(for: NSRange(location: at, length: 0))
                at = NSMaxRange(paragraph)
                let glyphs = self.glyphRange(forCharacterRange: NSIntersectionRange(paragraph, all), actualCharacterRange: nil)
                guard glyphs.length > 0 else { continue }
                var top = CGFloat.greatestFiniteMagnitude, bottom = -CGFloat.greatestFiniteMagnitude, left: CGFloat = 0
                self.enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, lineGlyphs, _ in
                    let baseline = line.minY + self.location(forGlyphAt: lineGlyphs.location).y
                    top = min(top, baseline - font.ascender)
                    bottom = max(bottom, baseline - font.descender)
                    left = line.minX + container.lineFragmentPadding
                }
                let bar = NSRect(x: origin.x + left + inset, y: origin.y + top, width: Space.xxs, height: bottom - top)
                NSColor.tertiaryLabelColor.setFill()
                NSBezierPath(roundedRect: bar, xRadius: Space.xxs / 2, yRadius: Space.xxs / 2).fill()
            }
        }
    }

    private func drawTiles(forGlyphRange shown: NSRange, at origin: NSPoint) {
        guard let textStorage else { return }
        let characters = characterRange(forGlyphRange: shown, actualGlyphRange: nil)
        textStorage.enumerateAttribute(.inlineCode, in: characters) { value, part, _ in
            guard value != nil, let font = textStorage.attribute(.font, at: part.location, effectiveRange: nil) as? NSFont else { return }
            // The whole code, though only a part of it needs drawing.
            var code = NSRange()
            _ = textStorage.attribute(.inlineCode, at: part.location, longestEffectiveRange: &code, in: NSRange(location: 0, length: textStorage.length))
            let glyphs = glyphRange(forCharacterRange: code, actualCharacterRange: nil)
            enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, lineGlyphs, _ in
                let run = NSIntersectionRange(lineGlyphs, glyphs)
                guard run.length > 0 else { return }
                let baseline = line.minY + self.location(forGlyphAt: run.location).y
                var rect = self.boundingRect(forGlyphRange: run, in: container)
                // The room after the code is not a part of it.
                if NSMaxRange(run) == NSMaxRange(glyphs) { rect.size.width -= Prose.codeRoom }
                rect.origin.y = baseline - font.ascender
                rect.size.height = font.ascender - font.descender
                let tile = rect.insetBy(dx: -Prose.codeInset, dy: -1).offsetBy(dx: origin.x, dy: origin.y)
                NSColor.labelColor.withAlphaComponent(Prose.codeFill).setFill()
                NSBezierPath(roundedRect: tile, xRadius: ChatMetrics.codeRadius, yRadius: ChatMetrics.codeRadius).fill()
            }
        }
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
        if headIndent > firstIndent {
            // A list item's text starts at the same place on every line. A longer
            // marker goes on to the next stop.
            p.tabStops = [NSTextTab(textAlignment: .left, location: headIndent)]
            p.defaultTabInterval = Space.m
        }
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
        scale.factor
    }

    static func bodyFont(scale: CGFloat) -> NSFont {
        let size = round(ChatMetrics.body * scale)
        let key = FontKey(kind: 0, sizeMilli: Int((size * 1000).rounded()), bold: false, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.systemFont(ofSize: size)
        fontCache[key] = f
        return f
    }

    static func headingFont(level: UInt32, scale: CGFloat) -> NSFont {
        let size = round(Prose.headingSize(level: level) * scale)
        let key = FontKey(kind: 2, sizeMilli: Int((size * 1000).rounded()), bold: true, italic: false)
        if let hit = fontCache[key] { return hit }
        let f = NSFont.systemFont(ofSize: size, weight: .semibold)
        fontCache[key] = f
        return f
    }

    /// Inline code in text of `textSize`.
    static func monoFont(textSize: CGFloat) -> NSFont {
        let size = round(textSize * Prose.codeRatio)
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

    /// A text part as one `NSAttributedString`, for TextKit layout and native
    /// selection across its blocks. Kept by what it says, so a part of a reply
    /// being written that has not changed is not built again.
    static func attributedString(for part: ReplyPart, scale: CGFloat) -> NSAttributedString {
        let key = "\(part.id)|\(part.token)|\(Int((scale * 1000).rounded()))" as NSString
        if let hit = partCache.object(forKey: key) { return hit }
        let built = buildAttributedString(for: part, scale: scale)
        partCache.setObject(built, forKey: key)
        return built
    }

    private static let partCache: NSCache<NSString, NSAttributedString> = {
        let cache = NSCache<NSString, NSAttributedString>()
        cache.countLimit = 1_000
        return cache
    }()

    private static func buildAttributedString(for part: ReplyPart, scale: CGFloat) -> NSAttributedString {
        let result = NSMutableAttributedString()
        let body = bodyFont(scale: scale)
        let blocks = Array(part.blocks)

        for (index, block) in blocks.enumerated() {
            let isLast = index == blocks.count - 1
            let gap = isLast ? 0 : Prose.gap(after: block.kind, before: blocks[index + 1].kind)
            let baseFont: NSFont
            let baseKind: UInt8
            let paragraph: NSParagraphStyle
            var color = NSColor.labelColor
            var quoteBar: CGFloat?
            let blockStart = result.length
            switch block.kind {
            case "heading":
                baseFont = headingFont(level: block.level, scale: scale)
                baseKind = 2
                paragraph = cachedParagraph(lineSpacing: Prose.lineSpacing, spacingAfter: gap)
            case "list_item":
                baseFont = body
                baseKind = 0
                let indent = CGFloat(min(Int(block.level + block.quoteDepth), 6)) * Space.l
                paragraph = cachedParagraph(
                    lineSpacing: Prose.lineSpacing,
                    spacingAfter: gap,
                    firstIndent: indent,
                    headIndent: indent + round(Prose.listIndent * scale)
                )
                let bullet = block.taskChecked.map { $0 ? "☑\t" : "☐\t" } ?? (block.continuation ? "\t" : block.ordered ? "\(block.number).\t" : "•\t")
                result.append(NSAttributedString(string: bullet, attributes: [
                    .font: baseFont,
                    .foregroundColor: NSColor.secondaryLabelColor,
                    .paragraphStyle: paragraph,
                ]))
            case "quote":
                baseFont = body
                baseKind = 0
                // Nested quotes step in as far as nested list items.
                let indent = CGFloat(min(block.quoteDepth > 0 ? block.quoteDepth - 1 : 0, 5)) * Space.l
                quoteBar = indent
                color = .secondaryLabelColor
                paragraph = cachedParagraph(
                    lineSpacing: Prose.lineSpacing,
                    spacingAfter: gap,
                    firstIndent: indent + Space.xxs + Space.s,
                    headIndent: indent + Space.xxs + Space.s
                )
            default:
                baseFont = body
                baseKind = 0
                paragraph = cachedParagraph(lineSpacing: Prose.lineSpacing, spacingAfter: gap)
            }

            if block.runs.isEmpty {
                result.append(NSAttributedString(string: block.text, attributes: [
                    .font: baseFont,
                    .foregroundColor: color,
                    .paragraphStyle: paragraph,
                ]))
            } else {
                let start = result.length
                for run in block.runs {
                    let font = run.code
                        ? monoFont(textSize: baseFont.pointSize)
                        : cachedVariant(of: baseFont, kind: baseKind, bold: run.bold, italic: run.italic)
                    var attrs: [NSAttributedString.Key: Any] = [
                        .font: font,
                        .foregroundColor: color,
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
                    guard run.code, !run.text.isEmpty else {
                        result.append(NSAttributedString(string: run.text, attributes: attrs))
                        continue
                    }
                    attrs[.inlineCode] = true
                    // Room for the tile on both sides; copied text is as it was.
                    if result.length > start || block.kind == "list_item" {
                        addRoomAfterLastCharacter(of: result)
                    }
                    result.append(NSAttributedString(string: run.text, attributes: attrs))
                    addRoomAfterLastCharacter(of: result)
                }
            }

            if let quoteBar, result.length > blockStart {
                result.addAttribute(.quoteBar, value: quoteBar, range: NSRange(location: blockStart, length: result.length - blockStart))
            }
            if !isLast {
                result.append(NSAttributedString(string: "\n", attributes: [
                    .font: baseFont,
                    .paragraphStyle: paragraph,
                ]))
            }
        }
        if part.caret {
            result.append(NSAttributedString(string: " ▍", attributes: [
                .font: body,
                .foregroundColor: NSColor.controlAccentColor,
            ]))
        }
        return result
    }

    private static func addRoomAfterLastCharacter(of text: NSMutableAttributedString) {
        guard text.length > 0 else { return }
        let last = (text.string as NSString).rangeOfComposedCharacterSequence(at: text.length - 1)
        text.addAttribute(.kern, value: Prose.codeRoom, range: last)
    }

    static func userAttributedString(for text: String, scale: CGFloat) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [
            .font: bodyFont(scale: scale),
            .foregroundColor: NSColor.labelColor,
            .paragraphStyle: cachedParagraph(lineSpacing: Prose.lineSpacing, spacingAfter: 0),
        ])
    }
}

/// Read-only non-scrolling `NSTextView` that forwards scroll wheel events cleanly
/// to the enclosing transcript `NSScrollView` and handles workspace artifact links.
final class TranscriptNSTextView: NSTextView {
    var onOpenWorkspacePath: ((String) -> Void)?
    /// Asks about the selected text in a side chat; `nil` where that can't be done.
    var onAsk: ((String) -> Void)?
    /// Copies the whole reply, as Markdown.
    var onCopyMessage: (() -> Void)?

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
        if onCopyMessage != nil {
            let copy = NSMenuItem(title: MacMessageAction.copyMarkdown.title, action: #selector(copyMessage), keyEquivalent: "")
            copy.target = self
            menu.insertItem(copy, at: 0)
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

    @objc private func copyMessage() { onCopyMessage?() }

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
    private var boundItemId: String = ""
    private var boundVersion: UInt64 = 0
    private var boundScale: CGFloat = 0
    private var markedQuery = ""
    private var lastLayoutItemId: String = ""
    private var lastLayoutVersion: UInt64 = 0
    private var lastLayoutScale: CGFloat = 0
    private var lastLayoutWidth: CGFloat = -1
    private var lastLayoutHeight: CGFloat = 0
    private var copyText: String = ""
    private var canFork = false
    private var onFork: ((String) -> Void)?
    /// Asks about this reply (an empty quote) or text selected in it.
    private var onAsk: ((String, String) -> Void)?
    var gutter: CGFloat = Space.gutter
    /// The reply the part shown is of.
    private var replyId = ""
    private var lead: CGFloat = 0

    override init(frame frameRect: NSRect) {
        let storage = NSTextStorage()
        let layout = InlineCodeLayoutManager()
        let container = NSTextContainer(size: NSSize(width: Reading.column, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = Prose.codeInset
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

        textView.onCopyMessage = { [weak self] in self?.contextCopy() }
        textView.setAccessibilityCustomActions([
            NSAccessibilityCustomAction(name: MacMessageAction.copyMarkdown.title) { [weak self] in
                self?.contextCopy()
                return self != nil
            },
        ])
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(
        part: ReplyPart,
        scale: CGFloat,
        findQuery: String,
        onOpenWorkspacePath: ((String) -> Void)?,
        onFork: ((String) -> Void)?,
        onAsk: ((String, String) -> Void)?
    ) {
        self.onFork = onFork
        self.onAsk = onAsk
        textView.onOpenWorkspacePath = onOpenWorkspacePath
        let itemId = part.prepared.id
        textView.onAsk = onAsk.map { ask in { quote in ask(itemId, quote) } }
        copyText = part.prepared.item.text
        canFork = part.prepared.item.canForkHere
        replyId = itemId
        lead = part.lead
        if boundItemId != part.id || boundVersion != part.token || boundScale != scale {
            boundItemId = part.id
            boundVersion = part.token
            boundScale = scale
            show(MacTranscriptTypography.attributedString(for: part, scale: scale))
            needsLayout = true
            markedQuery = findQuery
            textView.markFinds(findQuery)
        } else if markedQuery != findQuery {
            markedQuery = findQuery
            textView.markFinds(findQuery)
        }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        textView.setSelectedRange(NSRange(location: 0, length: 0))
    }

    /// Takes the new text by what changed at its end, so a selection in a reply
    /// being written stays.
    private func show(_ text: NSAttributedString) {
        guard let storage = textView.textStorage else { return }
        let common = storage.commonPrefixLength(with: text)
        if common == 0 {
            storage.setAttributedString(text)
            textView.setSelectedRange(NSRange(location: 0, length: 0))
        } else if common < storage.length || common < text.length {
            storage.replaceCharacters(
                in: NSRange(location: common, length: storage.length - common),
                with: text.attributedSubstring(from: NSRange(location: common, length: text.length - common))
            )
        }
    }

    override func layout() {
        super.layout()
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width, gutter: gutter)
        let proseWidth = min(contentWidth, Reading.column)

        let textHeight: CGFloat
        if lastLayoutItemId == boundItemId
            && lastLayoutVersion == boundVersion
            && lastLayoutScale == boundScale
            && abs(lastLayoutWidth - proseWidth) < 0.5
        {
            textHeight = lastLayoutHeight
        } else {
            textView.textContainer?.containerSize = NSSize(width: proseWidth + Prose.codeInset * 2, height: .greatestFiniteMagnitude)
            if let layoutManager = textView.layoutManager, let container = textView.textContainer {
                layoutManager.ensureLayout(for: container)
                textHeight = ceil(layoutManager.usedRect(for: container).height)
            } else {
                textHeight = 20
            }
            lastLayoutItemId = boundItemId
            lastLayoutVersion = boundVersion
            lastLayoutScale = boundScale
            lastLayoutWidth = proseWidth
            lastLayoutHeight = textHeight
        }

        // The container's padding is room for a tile at the start of a line.
        textView.frame = NSRect(x: contentX - Prose.codeInset, y: 0, width: proseWidth + Prose.codeInset * 2, height: textHeight)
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
        if canFork, onFork != nil {
            let forkItem = NSMenuItem(title: "Fork from Here", action: #selector(contextFork), keyEquivalent: "")
            forkItem.target = self
            menu.addItem(forkItem)
        }
        return menu
    }

    @objc private func contextCopy() { Platform.copy(copyText) }
    @objc private func contextFork() { onFork?(replyId) }
    /// About the text selected in the reply, or the whole reply.
    @objc private func contextAsk() { onAsk?(replyId, textView.selectedText ?? "") }

    /// The height `heightOfRow` gives a text part, and `layout()` fills.
    static func measureHeight(part: ReplyPart, contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let text = MacTranscriptTypography.attributedString(for: part, scale: scale)
        let height = MacTranscriptMeasure.height(for: text, width: min(contentWidth, Reading.column), padding: Prose.codeInset)
        return height + part.lead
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
    private var lastLayoutItemId: String = ""
    private var lastLayoutVersion: UInt64 = 0
    private var lastLayoutScale: CGFloat = 0
    private var lastLayoutMaxWidth: CGFloat = -1
    private var lastLayoutTextWidth: CGFloat = 0
    private var lastLayoutTextHeight: CGFloat = 0
    private var copyText: String = ""
    private var inSideChat = false
    private var onEdit: ((String) -> Void)?
    var gutter: CGFloat = Space.gutter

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
        bubbleView.layer?.cornerRadius = ChatMetrics.bubbleRadius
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

    func configure(prepared: PreparedItem, scale: CGFloat, findQuery: String, inSideChat: Bool = false, onEdit: @escaping (String) -> Void) {
        self.inSideChat = inSideChat
        self.onEdit = onEdit
        copyText = prepared.item.text
        messageActions.setActions(inSideChat ? [.copy] : [.copy, .edit])
        bubbleView.layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(ChatMetrics.bubbleFill).cgColor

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
        textView.markFinds(findQuery)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        messageActions.resetInteraction()
        textView.setSelectedRange(NSRange(location: 0, length: 0))
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        bubbleView.layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(ChatMetrics.bubbleFill).cgColor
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
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width, gutter: gutter)
        let maxBubbleWidth = max(120, contentWidth * ChatMetrics.bubbleShare)
        let maxTextWidth = max(40, maxBubbleWidth - ChatMetrics.bubblePadX * 2)

        let textWidth: CGFloat
        let textHeight: CGFloat
        if lastLayoutItemId == boundItemId
            && lastLayoutVersion == boundVersion
            && lastLayoutScale == boundScale
            && abs(lastLayoutMaxWidth - maxTextWidth) < 0.5
        {
            textWidth = lastLayoutTextWidth
            textHeight = lastLayoutTextHeight
        } else {
            // Measured apart from the text view, whose own layout follows the
            // width it had for the message before.
            let used = MacTranscriptMeasure.size(for: textView.attributedString(), width: maxTextWidth)
            textWidth = min(maxTextWidth, ceil(used.width) + 2)
            textHeight = ceil(used.height)
            lastLayoutItemId = boundItemId
            lastLayoutVersion = boundVersion
            lastLayoutScale = boundScale
            lastLayoutMaxWidth = maxTextWidth
            lastLayoutTextWidth = textWidth
            lastLayoutTextHeight = textHeight
        }

        let bubbleWidth = min(maxBubbleWidth, textWidth + ChatMetrics.bubblePadX * 2)
        let bubbleHeight = textHeight + ChatMetrics.bubblePadY * 2
        let bubbleX = contentX + contentWidth - bubbleWidth
        bubbleView.frame = NSRect(x: bubbleX, y: 0, width: bubbleWidth, height: bubbleHeight)
        textView.frame = NSRect(x: ChatMetrics.bubblePadX, y: ChatMetrics.bubblePadY, width: textWidth, height: textHeight)
        // Beside the bubble: hiding them leaves no hole under it.
        messageActions.place(trailingX: bubbleX)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        let copyItem = NSMenuItem(title: "Copy", action: #selector(contextCopy), keyEquivalent: "")
        copyItem.target = self
        menu.addItem(copyItem)
        if !inSideChat {
            let editItem = NSMenuItem(title: "Edit and Send Again", action: #selector(contextEdit), keyEquivalent: "")
            editItem.target = self
            menu.addItem(editItem)
        }
        return menu
    }

    @objc private func contextCopy() { Platform.copy(copyText) }
    @objc private func contextEdit() { onEdit?(copyText) }

    static func measureHeight(prepared: PreparedItem, contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let maxBubbleWidth = max(120, contentWidth * ChatMetrics.bubbleShare)
        let maxTextWidth = max(40, maxBubbleWidth - ChatMetrics.bubblePadX * 2)
        let bucket = Int(maxTextWidth.rounded())
        if let hit = prepared.macTextCache.height(widthBucket: bucket, scale: scale) {
            return hit
        }
        let attr = prepared.macTextCache.attributed(scale: scale) {
            MacTranscriptTypography.userAttributedString(for: prepared.item.text, scale: scale)
        }
        let textHeight = MacTranscriptMeasure.height(for: attr, width: maxTextWidth)
        let total = max(ChatMetrics.stepHeight, textHeight + ChatMetrics.bubblePadY * 2) + prepared.turnLead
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
    var gutter: CGFloat = Space.gutter

    override init(frame frameRect: NSRect) {
        hosting = NSHostingController(rootView: AnyView(EmptyView()))
        hosting.sizingOptions = []
        super.init(frame: frameRect)
        // A row not yet remeasured is cut off rather than drawn over the next.
        clipsToBounds = true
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
        let contentX = MacTranscriptColumn.columnX(cellWidth: bounds.width, scrollWidth: enclosingScrollView?.frame.width) + gutter
        let contentWidth = MacTranscriptColumn.contentWidth(cellWidth: bounds.width, gutter: gutter)
        hostingView.frame = NSRect(x: contentX, y: 0, width: contentWidth, height: bounds.height)
    }
}

extension TranscriptRow {
    /// Drawn by an AppKit cell, and measured by its text.
    var isNative: Bool { textPart != nil || plainMessage != nil }
}

extension NSAttributedString {
    /// How many characters from the start are the same, attributes included:
    /// never ending inside a character.
    func commonPrefixLength(with other: NSAttributedString) -> Int {
        let mine = string as NSString
        let theirs = other.string as NSString
        let limit = min(mine.length, theirs.length)
        var at = 0
        while at < limit {
            var myRun = NSRange()
            var theirRun = NSRange()
            let a = attributes(at: at, effectiveRange: &myRun)
            let b = other.attributes(at: at, effectiveRange: &theirRun)
            guard NSDictionary(dictionary: a).isEqual(to: b) else { break }
            let end = min(NSMaxRange(myRun), NSMaxRange(theirRun), limit)
            while at < end, mine.character(at: at) == theirs.character(at: at) { at += 1 }
            if at < end { break }
        }
        if at > 0, at < mine.length {
            at = mine.rangeOfComposedCharacterSequence(at: at).location
        }
        return at
    }
}
