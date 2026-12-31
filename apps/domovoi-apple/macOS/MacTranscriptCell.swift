import App
import AppKit
import SwiftUI

/// Flattened row entries displayed inside the macOS virtualized `NSTableView`.
enum MacTranscriptEntry: Identifiable {
    case parent(ThreadLinkView, canMergeBack: Bool)
    case loadingEarlier(loading: Bool)
    case emptyHint(ThreadChrome)
    case sideChatEmpty
    case line(PreparedTranscriptLine)
    case pendingSend(PendingSendView)
    case queued([QueuedMessageView], held: Bool)
    case working(status: String, since: Int64, activity: WorkingActivityView?, backgroundTasks: [BackgroundTaskView], threadId: String)
    case stopped(retryBlocked: Bool)
    case limitBanner(resets: String, plan: String)
    case subscriptionChoice(SubscriptionChoiceView)
    case untrustedFolder(UntrustedFolderView)

    var id: String {
        switch self {
        case .parent: return "parent"
        case .loadingEarlier: return "earlier"
        case .emptyHint: return "empty"
        case .sideChatEmpty: return "side-chat-empty"
        case .line(let line): return line.id
        case .pendingSend(let pending): return "pending-\(pending.id)"
        case .queued: return "queued"
        case .working: return "working"
        case .stopped: return "stopped"
        case .limitBanner: return "limit"
        case .subscriptionChoice: return "subscription"
        case .untrustedFolder: return "untrusted-folder"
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
            h.combine(chrome.bot)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .sideChatEmpty: return 0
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
        case .subscriptionChoice(let choice):
            var h = Hasher()
            h.combine(choice.title); h.combine(choice.detail); h.combine(choice.choices.count)
            return UInt64(bitPattern: Int64(h.finalize()))
        case .untrustedFolder(let folder):
            var h = Hasher()
            h.combine(folder.folderPath); h.combine(folder.title)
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
            case "paragraph", "heading", "list_item", "quote":
                return true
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
        storage.setAttributedString(attributed)
        container.lineFragmentPadding = padding
        container.containerSize = NSSize(width: max(1, width) + padding * 2, height: .greatestFiniteMagnitude)
        layoutManager.ensureLayout(for: container)
        return ceil(layoutManager.usedRect(for: container).height)
    }
}

extension NSAttributedString.Key {
    /// Inline code, drawn on a tile.
    static let inlineCode = NSAttributedString.Key("DomovoiInlineCode")
    /// A quote, with how far from the edge the bar beside it is.
    static let quoteBar = NSAttributedString.Key("DomovoiQuoteBar")
}

/// Draws the rounded tile behind inline code and the bar beside a quote, under the selection.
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
        let blocks = prepared.item.blocks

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
        if prepared.item.streaming {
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
        prepared: PreparedItem,
        scale: CGFloat,
        onOpenWorkspacePath: ((String) -> Void)?,
        onFork: ((String) -> Void)?,
        onAsk: ((String, String) -> Void)?
    ) {
        self.onFork = onFork
        self.onAsk = onAsk
        textView.onOpenWorkspacePath = onOpenWorkspacePath
        let itemId = prepared.id
        textView.onAsk = onAsk.map { ask in { quote in ask(itemId, quote) } }
        copyText = prepared.item.text
        canFork = prepared.item.canForkHere
        let needsTextUpdate = boundItemId != prepared.id || boundVersion != prepared.renderVersion || boundScale != scale
        if needsTextUpdate {
            boundItemId = prepared.id
            boundVersion = prepared.renderVersion
            boundScale = scale
            let attr = MacTranscriptTypography.attributedString(for: prepared, scale: scale)
            textView.textStorage?.setAttributedString(attr)
            needsLayout = true
        }
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        textView.setSelectedRange(NSRange(location: 0, length: 0))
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
    @objc private func contextFork() { onFork?(boundItemId) }
    /// About the text selected in the reply, or the whole reply.
    @objc private func contextAsk() { onAsk?(boundItemId, textView.selectedText ?? "") }

    /// Exact synchronous height measurement for `NSTableViewDelegate.heightOfRow`,
    /// cached on `prepared.macTextCache` so layout & re-queries skip TextKit re-layout.
    static func measureHeight(prepared: PreparedItem, contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let proseWidth = min(contentWidth, Reading.column)
        let bucket = Int(proseWidth.rounded())
        if let hit = prepared.macTextCache.height(widthBucket: bucket, scale: scale) {
            return hit
        }
        let attr = MacTranscriptTypography.attributedString(for: prepared, scale: scale)
        let height = MacTranscriptMeasure.height(for: attr, width: proseWidth, padding: Prose.codeInset)
        let total = max(20, height) + prepared.turnLead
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

    func configure(prepared: PreparedItem, scale: CGFloat, inSideChat: Bool = false, onEdit: @escaping (String) -> Void) {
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
            if let layoutManager = textView.layoutManager, let container = textView.textContainer {
                container.containerSize = NSSize(width: maxTextWidth, height: .greatestFiniteMagnitude)
                layoutManager.ensureLayout(for: container)
                let used = layoutManager.usedRect(for: container)
                textWidth = min(maxTextWidth, ceil(used.width) + 2)
                textHeight = ceil(used.height)
            } else {
                let tightRect = textView.attributedString().boundingRect(
                    with: NSSize(width: maxTextWidth, height: .greatestFiniteMagnitude),
                    options: [.usesLineFragmentOrigin, .usesFontLeading]
                )
                textWidth = min(maxTextWidth, ceil(tightRect.width) + 2)
                textHeight = ceil(tightRect.height)
            }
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
