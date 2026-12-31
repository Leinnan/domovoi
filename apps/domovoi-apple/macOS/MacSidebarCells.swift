import App
import AppKit
import SwiftUI

/// Flattened entries displayed inside the native AppKit macOS sidebar `NSTableView`.
enum MacSidebarEntry: Identifiable {
    case searchHit(index: Int, hit: SearchHitView, row: ThreadRowView?)
    case terminalAttention(TerminalDetailView)
    case sectionHeader(title: String, kind: String, count: UInt32, expanded: Bool, isStatic: Bool, topGap: Bool = false)
    case projectHeader(SidebarProjectView)
    case thread(row: ThreadRowView, showsProject: Bool, sectionKind: String?, dimmed: Bool, tag: String)
    case utilityRow(id: String, title: String, slotWidth: CGFloat, count: UInt32?, expanded: Bool?, action: MacSidebarUtilityAction)

    var id: String {
        switch self {
        case .searchHit(let index, let hit, _): return "hit:\(index):\(hit.threadId)"
        case .terminalAttention(let terminal): return "term:\(terminal.instanceId)"
        case .sectionHeader(_, let kind, _, _, let isStatic, _): return isStatic ? "static-sec:\(kind)" : "sec:\(kind)"
        case .projectHeader(let project): return "proj:\(project.id)"
        case .thread(_, _, let sectionKind, _, let tag): return "thr:\(sectionKind ?? "proj"):\(tag)"
        case .utilityRow(let id, _, _, _, _, _): return "util:\(id)"
        }
    }

    var rowHeight: CGFloat {
        switch self {
        case .sectionHeader(_, _, _, _, _, let topGap): return topGap ? 32 : 26
        case .projectHeader: return 30
        case .searchHit: return 54
        case .terminalAttention: return 46
        case .utilityRow: return 26
        case .thread: return 44
        }
    }

    var isSelectable: Bool {
        switch self {
        case .thread, .searchHit: return true
        default: return false
        }
    }

    var selectionTag: String? {
        switch self {
        case .thread(_, _, _, _, let tag): return tag
        case .searchHit(_, let hit, _): return SidebarPane.hitTag + hit.threadId
        default: return nil
        }
    }

    var iconURL: String? {
        switch self {
        case .projectHeader(let project): return project.icon.imageUrl
        case .thread(let row, let showsProject, _, _, _): return showsProject ? row.projectIcon.imageUrl : nil
        case .searchHit(_, _, let row): return row?.projectIcon.imageUrl
        default: return nil
        }
    }

    func cacheToken(isSelected: Bool, controlActive: Bool) -> Int {
        var h = Hasher()
        h.combine(id)
        h.combine(isSelected)
        h.combine(controlActive)
        switch self {
        case .searchHit(_, let hit, let row):
            h.combine(hit.threadId)
            h.combine(hit.title)
            h.combine(hit.projectTitle)
            h.combine(hit.snippet)
            h.combine(hit.hitLook)
            h.combine(row?.status)
            h.combine(row?.unread)
            h.combine(row?.projectIcon.imageUrl)
            h.combine(row?.projectIcon.text)
            h.combine(row?.projectIcon.symbol)
            h.combine(row?.projectIcon.color)
        case .terminalAttention(let t):
            h.combine(t.title)
            h.combine(t.label)
            h.combine(t.agent?.activity)
            h.combine(t.updatedAt)
            h.combine(t.reportedCwd)
            h.combine(t.cwd)
            h.combine(t.agentThreadId)
        case .sectionHeader(let title, let kind, let count, let expanded, _, let topGap):
            h.combine(title)
            h.combine(kind)
            h.combine(count)
            h.combine(expanded)
            h.combine(topGap)
        case .projectHeader(let p):
            h.combine(p.title)
            h.combine(p.tags)
            h.combine(p.expanded)
            h.combine(p.pinned)
            h.combine(p.hidden)
            h.combine(p.displayCount)
            h.combine(p.activeCount)
            h.combine(p.hasApproval)
            h.combine(p.hasWorking)
            h.combine(p.hasUnread)
            h.combine(p.icon.kind)
            h.combine(p.icon.text)
            h.combine(p.icon.symbol)
            h.combine(p.icon.color)
            h.combine(p.icon.imageUrl)
        case .thread(let r, let showsProject, let sectionKind, let dimmed, _):
            h.combine(showsProject)
            h.combine(sectionKind)
            h.combine(dimmed)
            h.combine(r.title)
            h.combine(r.tags)
            h.combine(r.projectTitle)
            h.combine(r.modelLabel)
            h.combine(r.branch)
            h.combine(r.status)
            h.combine(r.statusLabel)
            h.combine(r.age)
            h.combine(r.unread)
            h.combine(r.pinned)
            h.combine(r.settled)
            h.combine(r.archived)
            h.combine(r.snoozedUntilMs)
            h.combine(r.relation)
            h.combine(r.source)
            h.combine(r.planMode)
            h.combine(r.planReady)
            h.combine(r.secretPending)
            h.combine(r.muted)
            h.combine(r.activeSubagentCount)
            h.combine(r.waitingChildCount)
            h.combine(r.scheduledTaskCount)
            h.combine(r.scheduledActive)
            h.combine(r.bot)
            h.combine(r.inWorktree)
            h.combine(r.issueBadge)
            h.combine(r.pullRequest)
            h.combine(r.pullRequestState)
            if showsProject {
                h.combine(r.projectIcon.kind)
                h.combine(r.projectIcon.text)
                h.combine(r.projectIcon.symbol)
                h.combine(r.projectIcon.color)
                h.combine(r.projectIcon.imageUrl)
            }
        case .utilityRow(_, let title, let slotWidth, let count, let expanded, _):
            h.combine(title)
            h.combine(slotWidth)
            h.combine(count)
            h.combine(expanded)
        }
        return h.finalize()
    }
}

enum MacSidebarUtilityAction {
    case showAllInSection(String)
    case showAllThreads(String)
    case toggleEarlier(String)
    case showAllSearchResults
    /// A line of text, not a button.
    case nothing
}

// MARK: - Helpers

private func projectNSColor(_ key: String) -> NSColor {
    NSColor(name: nil) { appearance in
        let hex = ProjectPalette.rgb(key, dark: appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua)
        return NSColor(
            srgbRed: Double((hex >> 16) & 255) / 255,
            green: Double((hex >> 8) & 255) / 255,
            blue: Double(hex & 255) / 255,
            alpha: 1
        )
    }
}

private func projectBackgroundNSColor(_ key: String) -> NSColor {
    NSColor(name: nil) { appearance in
        let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let hex = ProjectPalette.rgb(key, dark: dark)
        return NSColor(
            srgbRed: Double((hex >> 16) & 255) / 255,
            green: Double((hex >> 8) & 255) / 255,
            blue: Double(hex & 255) / 255,
            alpha: dark ? 0.16 : 0.10
        )
    }
}

/// `text` with a dot in each tag's colour after it, named unless `names` is off.
private func tagged(_ text: String, tags: [TagRefView], font: NSFont, color: NSColor, names: Bool = true) -> NSAttributedString {
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineBreakMode = .byTruncatingTail
    let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color, .paragraphStyle: paragraph]
    let out = NSMutableAttributedString(string: text, attributes: base)
    for tag in tags {
        var dot = base
        dot[.foregroundColor] = NSColor(tagHexColor(tag.color))
        out.append(NSAttributedString(string: out.length == 0 ? "●" : "  ●", attributes: dot))
        if names { out.append(NSAttributedString(string: " \(tag.name)", attributes: base)) }
    }
    return out
}

private func statusNSColor(_ status: String) -> NSColor {
    switch status {
    case "approval": return .systemOrange
    case "failed": return .systemRed
    default: return .secondaryLabelColor
    }
}

private func sectionNSColor(_ kind: String) -> NSColor {
    switch kind {
    case "inbox": return .controlAccentColor
    case "bots": return .systemTeal
    case "plan-ready": return .systemPurple
    case "running": return .systemGreen
    case "inactive": return .systemIndigo
    case "snoozed": return .systemPurple
    case "needs-you": return .systemOrange
    default: return .secondaryLabelColor
    }
}

private func sectionBadgeNSColor(_ kind: String) -> NSColor? {
    switch kind {
    case "needs-you": return .systemOrange
    case "plan-ready": return .systemPurple
    case "running": return .systemGreen
    case "inbox": return .controlAccentColor
    default: return nil
    }
}

private func sourceBadgeInfo(_ name: String) -> (code: String, color: NSColor) {
    switch name {
    case "Claude Code": return ("CC", .systemOrange)
    case "Codex": return ("CX", .systemTeal)
    case "Pi": return ("Pi", .systemPink)
    case "Antigravity": return ("AG", .systemIndigo)
    default:
        let parts = name.split(separator: " ")
        let code: String
        if parts.count >= 2 {
            code = String(parts.prefix(2).compactMap(\.first)).uppercased()
        } else {
            code = String(name.prefix(2)).uppercased()
        }
        return (code, .systemOrange)
    }
}

private func prNSColor(_ state: String) -> NSColor {
    switch state {
    case "open": return .systemGreen
    case "merged": return .systemPurple
    case "closed": return .systemRed
    default: return .secondaryLabelColor
    }
}

private func makeSymbolImage(_ name: String, size: CGFloat, weight: NSFont.Weight = .regular, color: NSColor? = nil) -> NSImage? {
    let config = NSImage.SymbolConfiguration(pointSize: size, weight: weight)
    guard let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) else {
        return nil
    }
    img.isTemplate = (color == nil)
    return img
}

private func singleLineSize(of field: NSTextField) -> CGSize {
    guard let cell = field.cell else { return field.fittingSize }
    let raw = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude))
    return CGSize(width: ceil(raw.width), height: ceil(raw.height))
}

private func makeLabel(_ text: String = "", size: CGFloat, weight: NSFont.Weight = .regular, color: NSColor = .labelColor) -> NSTextField {
    let f = NSTextField(labelWithString: text)
    f.font = .systemFont(ofSize: size, weight: weight)
    f.textColor = color
    f.lineBreakMode = .byTruncatingTail
    f.maximumNumberOfLines = 1
    f.cell?.sendsActionOnEndEditing = false
    return f
}

/// Lightweight rounded capsule badge for counts, planning pills, source codes, and PR/issue tags.
final class SidebarCapsuleView: NSView {
    private let label = NSTextField(labelWithString: "")
    private let iconView = NSImageView()
    private var horizontalPad: CGFloat = 5
    private var verticalPad: CGFloat = 1.5
    private var spacing: CGFloat = 2
    private var hasIcon = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.cornerCurve = .continuous
        iconView.imageScaling = .scaleProportionallyDown
        iconView.isHidden = true
        addSubview(iconView)
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 1
        addSubview(label)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(
        text: String,
        symbol: String? = nil,
        fontSize: CGFloat = 10,
        weight: NSFont.Weight = .medium,
        monospaced: Bool = false,
        monospacedDigits: Bool = false,
        foreground: NSColor,
        background: NSColor,
        hPad: CGFloat = 5,
        vPad: CGFloat = 1.5
    ) {
        horizontalPad = hPad
        verticalPad = vPad
        if monospaced {
            label.font = .monospacedSystemFont(ofSize: fontSize, weight: weight)
        } else if monospacedDigits {
            label.font = .monospacedDigitSystemFont(ofSize: fontSize, weight: weight)
        } else {
            label.font = .systemFont(ofSize: fontSize, weight: weight)
        }
        label.stringValue = text
        label.textColor = foreground
        if let symbol {
            iconView.image = makeSymbolImage(symbol, size: fontSize - 0.5, weight: weight)
            iconView.contentTintColor = foreground
            iconView.isHidden = false
            hasIcon = true
        } else {
            iconView.isHidden = true
            hasIcon = false
        }
        layer?.backgroundColor = background.cgColor
        invalidateIntrinsicContentSize()
        needsLayout = true
    }

    override var intrinsicContentSize: NSSize { preferredSize }

    var preferredSize: CGSize {
        let textSize = singleLineSize(of: label)
        let insets = label.alignmentRectInsets
        let textVisualW = max(0, textSize.width - insets.left - insets.right)
        let iconW: CGFloat = hasIcon ? (label.font?.pointSize ?? 10) + spacing : 0
        let h = max(textSize.height, hasIcon ? (label.font?.pointSize ?? 10) : 0) + verticalPad * 2
        return CGSize(width: ceil(textVisualW + iconW + horizontalPad * 2), height: ceil(h))
    }

    override func layout() {
        super.layout()
        layer?.cornerRadius = bounds.height / 2
        let textSize = singleLineSize(of: label)
        let insets = label.alignmentRectInsets
        var x = horizontalPad
        if hasIcon {
            let iconSide = min(bounds.height - verticalPad * 2, label.font?.pointSize ?? 10)
            iconView.frame = NSRect(x: x, y: (bounds.height - iconSide) / 2, width: iconSide, height: iconSide)
            x += iconSide + spacing
        }
        label.frame = NSRect(x: x - insets.left, y: (bounds.height - textSize.height) / 2, width: textSize.width, height: textSize.height)
    }
}

/// Pure AppKit project icon tile backed synchronously by `ProjectIconStore`.
final class MacProjectIconView: NSView {
    private let tile = NSView()
    private let imageView = NSImageView()
    private let glyphImageView = NSImageView()
    private let glyphLabel = NSTextField(labelWithString: "")
    private var iconSide: CGFloat = 18

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        tile.wantsLayer = true
        tile.layer?.cornerCurve = .continuous
        addSubview(tile)

        imageView.imageScaling = .scaleProportionallyUpOrDown
        imageView.wantsLayer = true
        imageView.isHidden = true
        tile.addSubview(imageView)

        glyphImageView.imageScaling = .scaleProportionallyDown
        glyphImageView.isHidden = true
        tile.addSubview(glyphImageView)

        glyphLabel.alignment = .center
        glyphLabel.lineBreakMode = .byClipping
        glyphLabel.maximumNumberOfLines = 1
        glyphLabel.isHidden = true
        tile.addSubview(glyphLabel)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    /// A bot's picture, in the place of a project's icon.
    func configure(look: CompanionLook, paused: Bool, size: CGFloat) {
        iconSide = size
        tile.frame = NSRect(x: 0, y: 0, width: size, height: size)
        tile.layer?.cornerRadius = 0
        tile.layer?.masksToBounds = false
        tile.layer?.backgroundColor = NSColor.clear.cgColor
        imageView.image = NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            let dark = NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let pose = CompanionPose.pose(mood: paused ? .offline : .idle, time: 0, look: look, seed: 0, still: true)
            CompanionPainter(look: look, dark: dark).draw(in: context, size: rect.size, pose: pose)
            return true
        }
        imageView.frame = tile.bounds
        imageView.isHidden = false
        glyphImageView.isHidden = true
        glyphLabel.isHidden = true
    }

    func configure(icon: ProjectIconView, size: CGFloat) {
        iconSide = size
        tile.frame = NSRect(x: 0, y: 0, width: size, height: size)
        tile.layer?.cornerRadius = size * 0.25
        tile.layer?.masksToBounds = true

        if let cached = ProjectIconStore.shared.cachedImage(for: icon) {
            imageView.image = cached
            imageView.frame = tile.bounds
            imageView.isHidden = false
            glyphImageView.isHidden = true
            glyphLabel.isHidden = true
            tile.layer?.backgroundColor = NSColor.clear.cgColor
            return
        }

        imageView.isHidden = true
        tile.layer?.backgroundColor = projectBackgroundNSColor(icon.color).cgColor
        let fg = projectNSColor(icon.color)

        switch icon.kind {
        case "symbol":
            glyphLabel.isHidden = true
            glyphImageView.image = makeSymbolImage(LucideSymbols.sf(icon.symbol), size: size * 0.55, weight: .semibold)
            glyphImageView.contentTintColor = fg
            glyphImageView.frame = tile.bounds.insetBy(dx: size * 0.14, dy: size * 0.14)
            glyphImageView.isHidden = false
        case "emoji":
            glyphImageView.isHidden = true
            glyphLabel.stringValue = icon.text
            glyphLabel.font = .systemFont(ofSize: size * 0.68)
            glyphLabel.textColor = fg
            let h = ceil(glyphLabel.intrinsicContentSize.height)
            glyphLabel.frame = NSRect(x: 0, y: (size - h) / 2, width: size, height: h)
            glyphLabel.isHidden = false
        default:
            glyphImageView.isHidden = true
            glyphLabel.stringValue = icon.text
            glyphLabel.font = .monospacedSystemFont(ofSize: icon.text.count > 2 ? size * 0.36 : size * 0.45, weight: .bold)
            glyphLabel.textColor = fg
            let h = ceil(glyphLabel.intrinsicContentSize.height)
            glyphLabel.frame = NSRect(x: 0, y: (size - h) / 2, width: size, height: h)
            glyphLabel.isHidden = false
        }
    }
}

/// Reusable status icon slot (spinner / symbol / unread dot / quiet idle dot).
final class MacStatusSlotView: NSView {
    private static let maxActiveSpinners = 3
    private static var activeSpinnerCount = 0

    private let spinner = NSProgressIndicator()
    private let symbolView = NSImageView()
    private let dotView = NSView()
    private var isSpinning = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        spinner.style = .spinning
        spinner.controlSize = .mini
        spinner.isDisplayedWhenStopped = false
        addSubview(spinner)

        symbolView.imageScaling = .scaleProportionallyDown
        symbolView.isHidden = true
        addSubview(symbolView)

        dotView.wantsLayer = true
        dotView.isHidden = true
        addSubview(dotView)
    }

    deinit {
        // Released cleanly when detached from window; guard against early dealloc.
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            setSpinning(false)
        }
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    private func setSpinning(_ on: Bool) {
        if on == isSpinning { return }
        if on {
            guard Self.activeSpinnerCount < Self.maxActiveSpinners else { return }
            Self.activeSpinnerCount += 1
            isSpinning = true
            spinner.startAnimation(nil)
        } else {
            Self.activeSpinnerCount = max(0, Self.activeSpinnerCount - 1)
            isSpinning = false
            spinner.stopAnimation(nil)
        }
    }

    func configurePlanReady(selected: Bool, slotSize: CGFloat) {
        setSpinning(false)
        frame.size = NSSize(width: slotSize, height: slotSize)
        dotView.isHidden = true
        symbolView.image = makeSymbolImage("list.bullet.clipboard.fill", size: max(8, slotSize * 0.62), weight: .semibold)
        symbolView.contentTintColor = selected ? .white : .systemPurple
        symbolView.frame = NSRect(x: 0, y: 0, width: slotSize, height: slotSize)
        symbolView.isHidden = false
    }

    func configure(status: String, unread: Bool, selected: Bool, quietIdleDot: Bool, slotSize: CGFloat) {
        frame.size = NSSize(width: slotSize, height: slotSize)
        if status == "working" {
            if isSpinning || Self.activeSpinnerCount < Self.maxActiveSpinners {
                symbolView.isHidden = true
                dotView.isHidden = true
                let side: CGFloat = min(slotSize, 12)
                spinner.frame = NSRect(x: (slotSize - side) / 2, y: (slotSize - side) / 2, width: side, height: side)
                setSpinning(true)
            } else {
                setSpinning(false)
                symbolView.isHidden = true
                let side = max(6, ThreadListMetrics.quietDot + 1)
                dotView.frame = NSRect(x: (slotSize - side) / 2, y: (slotSize - side) / 2, width: side, height: side)
                dotView.layer?.cornerRadius = side / 2
                dotView.layer?.backgroundColor = (selected ? NSColor.white : statusNSColor("working")).cgColor
                dotView.isHidden = false
            }
            return
        }
        setSpinning(false)
        if let sym = StatusStyle.symbol(status) {
            dotView.isHidden = true
            symbolView.image = makeSymbolImage(sym, size: max(9, slotSize * 0.72), weight: .semibold)
            symbolView.contentTintColor = selected ? .white : statusNSColor(status)
            symbolView.frame = NSRect(x: 0, y: 0, width: slotSize, height: slotSize)
            symbolView.isHidden = false
        } else if unread {
            symbolView.isHidden = true
            let side = ThreadListMetrics.unreadBadge - 1
            dotView.frame = NSRect(x: (slotSize - side) / 2, y: (slotSize - side) / 2, width: side, height: side)
            dotView.layer?.cornerRadius = side / 2
            dotView.layer?.backgroundColor = (selected ? NSColor.white : .controlAccentColor).cgColor
            dotView.isHidden = false
        } else if quietIdleDot {
            symbolView.isHidden = true
            let side = ThreadListMetrics.quietDot
            dotView.frame = NSRect(x: (slotSize - side) / 2, y: (slotSize - side) / 2, width: side, height: side)
            dotView.layer?.cornerRadius = side / 2
            dotView.layer?.backgroundColor = (selected ? NSColor.white.withAlphaComponent(0.45) : NSColor.labelColor.withAlphaComponent(0.22)).cgColor
            dotView.isHidden = false
        } else {
            symbolView.isHidden = true
            dotView.isHidden = true
        }
    }
}

// MARK: - Section Header Cell

final class MacSidebarSectionHeaderCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.SectionHeader")

    private let chevron = NSImageView()
    private let glyph = NSImageView()
    private let spinner = NSProgressIndicator()
    private let titleLabel = makeLabel(size: 12, weight: .semibold, color: .secondaryLabelColor)
    private let countBadge = SidebarCapsuleView()
    private let addButton = NSButton()
    private var onToggle: (() -> Void)?
    private var onAdd: (() -> Void)?
    private var hasTopGap = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        chevron.imageScaling = .scaleProportionallyDown
        chevron.contentTintColor = .tertiaryLabelColor
        addSubview(chevron)

        addButton.isBordered = false
        addButton.image = makeSymbolImage("plus", size: 12, weight: .medium)
        addButton.contentTintColor = .secondaryLabelColor
        addButton.toolTip = "New Bot"
        addButton.setAccessibilityLabel("New Bot")
        addButton.target = self
        addButton.action = #selector(handleAdd)
        addSubview(addButton)

        glyph.imageScaling = .scaleProportionallyDown
        addSubview(glyph)

        spinner.style = .spinning
        spinner.controlSize = .mini
        spinner.isDisplayedWhenStopped = false
        addSubview(spinner)

        addSubview(titleLabel)
        addSubview(countBadge)

        let click = NSClickGestureRecognizer(target: self, action: #selector(handleClick))
        addGestureRecognizer(click)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(title: String, kind: String, count: UInt32, expanded: Bool, topGap: Bool = false, onAdd: (() -> Void)? = nil, onToggle: @escaping () -> Void) {
        self.onToggle = onToggle
        self.onAdd = onAdd
        self.hasTopGap = topGap
        addButton.isHidden = onAdd == nil
        chevron.image = makeSymbolImage(expanded ? "chevron.down" : "chevron.right", size: 9, weight: .bold)
        titleLabel.stringValue = title
        if kind == "running", count > 0 {
            glyph.isHidden = true
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
            glyph.image = makeSymbolImage(SectionStyle.symbol(kind), size: 12, weight: .medium)
            glyph.contentTintColor = sectionNSColor(kind)
            glyph.isHidden = false
        }
        if count > 0 {
            let tint = sectionBadgeNSColor(kind)
            countBadge.configure(
                text: "\(count)",
                fontSize: 10,
                weight: .semibold,
                monospacedDigits: true,
                foreground: tint ?? .secondaryLabelColor,
                background: tint?.withAlphaComponent(0.14) ?? NSColor.labelColor.withAlphaComponent(0.08),
                hPad: 6,
                vPad: 1.5
            )
            countBadge.isHidden = false
        } else {
            countBadge.isHidden = true
        }
        setAccessibilityElement(true)
        setAccessibilityLabel("\(title), \(count) threads, \(expanded ? "expanded" : "collapsed")")
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let x0: CGFloat = ThreadListMetrics.rowHorizontalInset
        let topPad: CGFloat = hasTopGap ? ThreadListMetrics.sectionTopGap : 0
        let midY = (bounds.height - topPad) / 2
        chevron.frame = NSRect(x: x0, y: midY - 5, width: ThreadListMetrics.chevronWidth, height: 10)
        let glyphX = x0 + ThreadListMetrics.chevronWidth + ThreadListMetrics.headerGap
        glyph.frame = NSRect(x: glyphX, y: midY - 7, width: ThreadListMetrics.sectionHeaderIcon, height: 14)
        spinner.frame = NSRect(x: glyphX + 2, y: midY - 6, width: 12, height: 12)
        var rightX = bounds.width - ThreadListMetrics.rowHorizontalInset
        if !addButton.isHidden {
            let side: CGFloat = 20
            addButton.frame = NSRect(x: rightX - side + 4, y: midY - side / 2, width: side, height: side)
            rightX -= side
        }
        if !countBadge.isHidden {
            let cs = countBadge.preferredSize
            countBadge.frame = NSRect(x: rightX - cs.width, y: midY - cs.height / 2, width: cs.width, height: cs.height)
            rightX -= cs.width + Space.xs
        }
        let titleX = glyphX + ThreadListMetrics.sectionHeaderIcon + ThreadListMetrics.headerGap + Space.xxs
        let th = ceil(titleLabel.intrinsicContentSize.height)
        titleLabel.frame = NSRect(x: titleX, y: midY - th / 2, width: max(10, rightX - titleX), height: th)
    }

    @objc private func handleClick() { onToggle?() }
    @objc private func handleAdd() { onAdd?() }
}

// MARK: - Project Header Cell

final class MacSidebarProjectHeaderCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.ProjectHeader")

    private let chevron = NSImageView()
    private let iconTile = MacProjectIconView()
    private let titleLabel = makeLabel(size: 12, weight: .semibold, color: .labelColor)
    private let pinIcon = NSImageView()
    private let hiddenIcon = NSImageView()
    private let collapsedBadge = NSImageView()
    private let collapsedSpinner = NSProgressIndicator()
    private let collapsedDot = NSView()
    private let countBadge = SidebarCapsuleView()
    private let composeButton = NSButton()
    private var trackingAreaRef: NSTrackingArea?
    private var hovering = false { didSet { updateHoverUI() } }

    private var project: SidebarProjectView?
    private var onToggle: (() -> Void)?
    private var onNewThread: (() -> Void)?
    private var menuProvider: ((SidebarProjectView) -> NSMenu)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        chevron.imageScaling = .scaleProportionallyDown
        chevron.contentTintColor = .tertiaryLabelColor
        addSubview(chevron)
        addSubview(iconTile)

        titleLabel.lineBreakMode = .byTruncatingMiddle
        addSubview(titleLabel)

        pinIcon.image = makeSymbolImage("pin.fill", size: 9, weight: .regular)
        pinIcon.contentTintColor = .tertiaryLabelColor
        pinIcon.isHidden = true
        addSubview(pinIcon)

        hiddenIcon.image = makeSymbolImage("eye.slash", size: 9, weight: .regular)
        hiddenIcon.contentTintColor = .tertiaryLabelColor
        hiddenIcon.isHidden = true
        addSubview(hiddenIcon)

        collapsedBadge.imageScaling = .scaleProportionallyDown
        collapsedBadge.isHidden = true
        addSubview(collapsedBadge)

        collapsedSpinner.style = .spinning
        collapsedSpinner.controlSize = .mini
        collapsedSpinner.isDisplayedWhenStopped = false
        addSubview(collapsedSpinner)

        collapsedDot.wantsLayer = true
        collapsedDot.layer?.cornerRadius = 3
        collapsedDot.layer?.backgroundColor = NSColor.controlAccentColor.cgColor
        collapsedDot.isHidden = true
        addSubview(collapsedDot)

        addSubview(countBadge)

        composeButton.isBordered = false
        composeButton.image = makeSymbolImage("square.and.pencil", size: 12, weight: .medium)
        composeButton.contentTintColor = .secondaryLabelColor
        composeButton.target = self
        composeButton.action = #selector(handleNewThread)
        composeButton.isHidden = true
        addSubview(composeButton)

        let click = NSClickGestureRecognizer(target: self, action: #selector(handleClick))
        addGestureRecognizer(click)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(
        project: SidebarProjectView,
        onToggle: @escaping () -> Void,
        onNewThread: @escaping () -> Void,
        menuProvider: @escaping (SidebarProjectView) -> NSMenu
    ) {
        self.project = project
        self.onToggle = onToggle
        self.onNewThread = onNewThread
        self.menuProvider = menuProvider

        chevron.image = makeSymbolImage(project.expanded ? "chevron.down" : "chevron.right", size: 9, weight: .bold)
        iconTile.configure(icon: project.icon, size: ThreadListMetrics.projectHeaderIcon)
        titleLabel.attributedStringValue = tagged(
            project.title, tags: project.tags, font: titleLabel.font ?? .systemFont(ofSize: 11), color: titleLabel.textColor ?? .labelColor, names: false)
        titleLabel.alphaValue = project.hidden ? 0.55 : 1.0
        iconTile.alphaValue = project.hidden ? 0.55 : 1.0
        toolTip = project.hidden ? "\(project.workspaceRoot) (Hidden)" : project.workspaceRoot
        pinIcon.isHidden = !project.pinned
        hiddenIcon.isHidden = !project.hidden

        collapsedBadge.isHidden = true
        collapsedSpinner.stopAnimation(nil)
        collapsedDot.isHidden = true
        if !project.expanded {
            if project.hasApproval {
                collapsedBadge.image = makeSymbolImage("hand.raised.fill", size: 10, weight: .semibold)
                collapsedBadge.contentTintColor = .systemOrange
                collapsedBadge.isHidden = false
            } else if project.hasWorking {
                collapsedSpinner.startAnimation(nil)
            } else if project.hasUnread {
                collapsedDot.isHidden = false
            }
        }

        if project.displayCount > 0 {
            countBadge.configure(
                text: "\(project.displayCount)",
                fontSize: 10,
                weight: .medium,
                monospacedDigits: true,
                foreground: project.activeCount == 0 ? .tertiaryLabelColor : .secondaryLabelColor,
                background: NSColor.labelColor.withAlphaComponent(0.08),
                hPad: 6,
                vPad: 1.5
            )
            countBadge.isHidden = hovering
        } else {
            countBadge.isHidden = true
        }
        composeButton.toolTip = "New thread in \(project.title)"
        composeButton.setAccessibilityLabel("New thread in \(project.title)")
        updateHoverUI()
        setAccessibilityElement(true)
        setAccessibilityLabel("\(project.title), \(project.displayCount) threads, \(project.expanded ? "expanded" : "collapsed")")
        needsLayout = true
    }

    private func updateHoverUI() {
        let hasCount = (project?.displayCount ?? 0) > 0
        countBadge.isHidden = !hasCount || hovering
        composeButton.isHidden = !hovering
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingAreaRef { removeTrackingArea(existing) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        trackingAreaRef = area
    }

    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }
    override func prepareForReuse() {
        super.prepareForReuse()
        hovering = false
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let project else { return nil }
        return menuProvider?(project)
    }

    override func layout() {
        super.layout()
        let x0: CGFloat = ThreadListMetrics.rowHorizontalInset
        let midY = bounds.height / 2
        chevron.frame = NSRect(x: x0, y: midY - 5, width: ThreadListMetrics.chevronWidth, height: 10)
        let iconX = x0 + ThreadListMetrics.chevronWidth + ThreadListMetrics.headerGap
        iconTile.frame = NSRect(x: iconX, y: midY - ThreadListMetrics.projectHeaderIcon / 2, width: ThreadListMetrics.projectHeaderIcon, height: ThreadListMetrics.projectHeaderIcon)

        var rightX = bounds.width - ThreadListMetrics.rowHorizontalInset
        let slotW: CGFloat = max(countBadge.isHidden && (project?.displayCount ?? 0) == 0 ? 0 : countBadge.preferredSize.width, 22)
        if !countBadge.isHidden {
            let cs = countBadge.preferredSize
            countBadge.frame = NSRect(x: rightX - cs.width, y: midY - cs.height / 2, width: cs.width, height: cs.height)
        }
        composeButton.frame = NSRect(x: rightX - 22, y: midY - 11, width: 22, height: 22)
        rightX -= slotW + Space.xs

        if !collapsedBadge.isHidden {
            collapsedBadge.frame = NSRect(x: rightX - 12, y: midY - 6, width: 12, height: 12)
            rightX -= 16
        } else if !collapsedSpinner.isHidden {
            collapsedSpinner.frame = NSRect(x: rightX - 12, y: midY - 6, width: 12, height: 12)
            rightX -= 16
        } else if !collapsedDot.isHidden {
            collapsedDot.frame = NSRect(x: rightX - 6, y: midY - 3, width: 6, height: 6)
            rightX -= 10
        }

        let titleX = iconX + ThreadListMetrics.projectHeaderIcon + ThreadListMetrics.headerGap + Space.xxs
        let th = ceil(titleLabel.intrinsicContentSize.height)
        let pinW: CGFloat = pinIcon.isHidden ? 0 : 14
        let hiddenW: CGFloat = hiddenIcon.isHidden ? 0 : 14
        let avail = max(10, rightX - titleX - pinW - hiddenW)
        let naturalTitleW = singleLineSize(of: titleLabel).width
        let titleW = min(avail, naturalTitleW)
        titleLabel.frame = NSRect(x: titleX, y: midY - th / 2, width: titleW, height: th)
        var badgeX = titleX + titleW + Space.xs
        if !pinIcon.isHidden {
            pinIcon.frame = NSRect(x: badgeX, y: midY - 5, width: 10, height: 10)
            badgeX += 14
        }
        if !hiddenIcon.isHidden {
            hiddenIcon.frame = NSRect(x: badgeX, y: midY - 5, width: 11, height: 10)
        }
    }

    @objc private func handleClick(_ recognizer: NSClickGestureRecognizer) {
        let pt = recognizer.location(in: self)
        if !composeButton.isHidden && composeButton.frame.contains(pt) { return }
        onToggle?()
    }

    @objc private func handleNewThread() { onNewThread?() }
}

// MARK: - Thread Row Cell

final class MacSidebarThreadRowCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.ThreadRow")

    private let selectionPill = NSView()
    private let avatarTile = MacProjectIconView()
    private let unreadBadge = NSView()
    private let statusBadge = MacStatusSlotView()
    private let statusSlot = MacProjectStatusSlotContainer()
    private let titleLabel = makeLabel(size: 13, weight: .regular, color: .labelColor)
    private let timeLabel = makeLabel(size: 10.5, weight: .regular, color: .secondaryLabelColor)
    private let planningPill = SidebarCapsuleView()
    private let subtitleLabel = makeLabel(size: 11, weight: .regular, color: .secondaryLabelColor)
    private let trailingStack = NSStackView()

    private var boundThread: ThreadRowView?
    private var menuProvider: ((ThreadRowView) -> NSMenu)?
    private var showsProject = false
    private var isBesideBot: Bool { boundThread?.bot?.besideChat == true }
    private var showsAvatar: Bool { showsProject && !isBesideBot }
    private var isAccentSelected = false
    private var hasPlanningPill = false
    private var hasTime = false
    private var lastBadgeSignature = 0

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        selectionPill.wantsLayer = true
        selectionPill.layer?.cornerRadius = 6
        selectionPill.layer?.cornerCurve = .continuous
        selectionPill.isHidden = true
        addSubview(selectionPill)

        addSubview(avatarTile)

        unreadBadge.wantsLayer = true
        unreadBadge.layer?.cornerRadius = ThreadListMetrics.unreadBadge / 2
        unreadBadge.layer?.borderWidth = 1.5
        unreadBadge.isHidden = true
        addSubview(unreadBadge)

        statusBadge.wantsLayer = true
        statusBadge.layer?.cornerRadius = 6
        statusBadge.isHidden = true
        addSubview(statusBadge)

        addSubview(statusSlot)
        addSubview(titleLabel)
        addSubview(timeLabel)
        planningPill.isHidden = true
        addSubview(planningPill)
        addSubview(subtitleLabel)

        trailingStack.orientation = .horizontal
        trailingStack.alignment = .centerY
        trailingStack.spacing = 4
        addSubview(trailingStack)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(
        thread: ThreadRowView,
        showsProject: Bool,
        sectionKind: String?,
        isSelected: Bool,
        controlActive: Bool,
        dimmed: Bool,
        menuProvider: @escaping (ThreadRowView) -> NSMenu
    ) {
        self.boundThread = thread
        self.showsProject = showsProject
        self.menuProvider = menuProvider
        let accentSelected = isSelected && controlActive
        self.isAccentSelected = accentSelected

        if isSelected {
            selectionPill.layer?.backgroundColor = (accentSelected ? NSColor.controlAccentColor : NSColor.unemphasizedSelectedContentBackgroundColor).cgColor
            selectionPill.isHidden = false
        } else {
            selectionPill.isHidden = true
        }

        if showsAvatar {
            statusSlot.isHidden = true
            avatarTile.isHidden = false
            if let bot = thread.bot {
                avatarTile.configure(look: bot.botLook, paused: bot.botPaused, size: ThreadListMetrics.avatar)
            } else {
                avatarTile.configure(icon: thread.projectIcon, size: ThreadListMetrics.avatar)
            }
            unreadBadge.isHidden = !thread.unread
            if thread.unread {
                unreadBadge.layer?.backgroundColor = (accentSelected ? NSColor.white : .controlAccentColor).cgColor
                unreadBadge.layer?.borderColor = (accentSelected ? NSColor.controlAccentColor : NSColor.windowBackgroundColor).cgColor
            }
            if StatusStyle.symbol(thread.status) != nil {
                let badgeSide = max(12, ThreadListMetrics.avatar * 0.52)
                statusBadge.configure(status: thread.status, unread: false, selected: accentSelected, quietIdleDot: false, slotSize: badgeSide)
                statusBadge.layer?.backgroundColor = (accentSelected ? NSColor.controlAccentColor : NSColor.windowBackgroundColor).cgColor
                statusBadge.layer?.cornerRadius = badgeSide / 2
                statusBadge.isHidden = false
            } else if thread.planReady, sectionKind != "plan-ready" {
                let badgeSide = max(12, ThreadListMetrics.avatar * 0.52)
                statusBadge.configurePlanReady(selected: accentSelected, slotSize: badgeSide)
                statusBadge.layer?.backgroundColor = (accentSelected ? NSColor.controlAccentColor : NSColor.windowBackgroundColor).cgColor
                statusBadge.layer?.cornerRadius = badgeSide / 2
                statusBadge.isHidden = false
            } else {
                statusBadge.isHidden = true
            }
        } else {
            avatarTile.isHidden = true
            unreadBadge.isHidden = true
            statusBadge.isHidden = true
            statusSlot.isHidden = false
            statusSlot.slot.configure(status: thread.status, unread: thread.unread, selected: accentSelected, quietIdleDot: true, slotSize: ThreadListMetrics.projectStatusSlot)
        }

        titleLabel.stringValue = thread.title.isEmpty ? "New thread" : thread.title
        titleLabel.font = .systemFont(ofSize: 13, weight: thread.unread ? .semibold : .regular)
        let titleColor: NSColor = accentSelected ? .white : .labelColor
        titleLabel.textColor = (dimmed && !accentSelected) ? titleColor.withAlphaComponent(0.78) : titleColor

        let label = thread.displayStatusLabel(inSection: sectionKind)
        let showPlanPill = thread.isPlanning || (thread.isPlanReadyLabel && sectionKind != "plan-ready")
        let showCautionPill = thread.isNeedsChildInput
        hasTime = !label.isEmpty
        hasPlanningPill = hasTime && (showPlanPill || showCautionPill)
        if hasPlanningPill {
            timeLabel.isHidden = true
            planningPill.isHidden = false
            let pillColor: NSColor = showCautionPill ? .systemOrange : .systemPurple
            planningPill.configure(
                text: label,
                fontSize: 10,
                weight: .semibold,
                monospacedDigits: true,
                foreground: accentSelected ? .white : pillColor,
                background: accentSelected ? NSColor.white.withAlphaComponent(0.22) : pillColor.withAlphaComponent(0.15),
                hPad: 6,
                vPad: 1.5
            )
        } else if hasTime {
            planningPill.isHidden = true
            timeLabel.isHidden = false
            timeLabel.stringValue = label
            timeLabel.font = .monospacedDigitSystemFont(ofSize: 10.5, weight: thread.statusLabel.isEmpty ? .regular : .medium)
            if accentSelected {
                timeLabel.textColor = thread.statusLabel.isEmpty ? NSColor.white.withAlphaComponent(0.75) : .white
            } else if thread.statusLabel.isEmpty {
                timeLabel.textColor = NSColor.secondaryLabelColor.withAlphaComponent(0.72)
            } else if thread.isPlanReadyLabel {
                timeLabel.textColor = .systemPurple
            } else if thread.isNeedsChildInput {
                timeLabel.textColor = .systemOrange
            } else {
                timeLabel.textColor = statusNSColor(thread.status)
            }
        } else {
            timeLabel.isHidden = true
            planningPill.isHidden = true
        }

        let subtitle = thread.subtitle(showsProject: showsProject)
        let subtitleColor = accentSelected ? NSColor.white.withAlphaComponent(0.8) : thread.bot?.hasFailed == true ? .systemRed : .secondaryLabelColor
        subtitleLabel.textColor = subtitleColor
        subtitleLabel.attributedStringValue = tagged(
            subtitle, tags: thread.tags, font: .systemFont(ofSize: 11), color: subtitleColor)

        rebuildBadgesIfNeeded(thread: thread, selected: accentSelected)

        setAccessibilityElement(true)
        needsLayout = true
    }

    override func accessibilityLabel() -> String? {
        guard let thread = boundThread else { return nil }
        return [thread.spokenLabel, thread.spokenBadges].filter { !$0.isEmpty }.joined(separator: ", ")
    }

    private func rebuildBadgesIfNeeded(thread: ThreadRowView, selected: Bool) {
        var h = Hasher()
        h.combine(selected)
        h.combine(thread.secretPending)
        h.combine(thread.muted)
        h.combine(thread.activeSubagentCount)
        h.combine(thread.waitingChildCount)
        h.combine(thread.scheduledTaskCount)
        h.combine(thread.scheduledActive)
        h.combine(thread.inWorktree)
        h.combine(thread.planReady)
        h.combine(thread.statusLabel == "Plan ready")
        h.combine(thread.issueBadge)
        h.combine(thread.pullRequest)
        h.combine(thread.pullRequestState)
        h.combine(thread.relation)
        h.combine(thread.source)
        h.combine(thread.pinned)
        let sig = h.finalize()
        guard sig != lastBadgeSignature else { return }
        lastBadgeSignature = sig

        for view in trailingStack.arrangedSubviews {
            trailingStack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }

        func addIcon(_ symbol: String, color: NSColor, tip: String) {
            let v = NSImageView()
            v.image = makeSymbolImage(symbol, size: 10, weight: .medium)
            v.contentTintColor = color
            v.toolTip = tip
            v.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([v.widthAnchor.constraint(equalToConstant: 12), v.heightAnchor.constraint(equalToConstant: 12)])
            trailingStack.addArrangedSubview(v)
        }

        let quiet = selected ? NSColor.white.withAlphaComponent(0.85) : .secondaryLabelColor
        if thread.secretPending { addIcon("key.fill", color: selected ? .white : .systemPink, tip: "Needs a secret") }
        if thread.muted { addIcon("bell.slash", color: quiet, tip: "Notifications muted") }
        if thread.activeSubagentCount > 0 {
            let c = SidebarCapsuleView()
            c.configure(text: "\(thread.activeSubagentCount)", symbol: "person.2", fontSize: 9.5, monospacedDigits: true, foreground: quiet, background: .clear, hPad: 1, vPad: 0)
            let s = c.preferredSize
            c.setFrameSize(s)
            trailingStack.addArrangedSubview(c)
        }
        if thread.waitingChildCount > 0 {
            let c = SidebarCapsuleView()
            c.configure(text: "\(thread.waitingChildCount)", symbol: "hand.raised.fill", fontSize: 9.5, monospacedDigits: true, foreground: selected ? .white : .systemOrange, background: .clear, hPad: 1, vPad: 0)
            c.setFrameSize(c.preferredSize)
            trailingStack.addArrangedSubview(c)
        }
        if thread.scheduledTaskCount > 1 {
            let c = SidebarCapsuleView()
            c.configure(text: "\(thread.scheduledTaskCount)", symbol: "calendar.badge.clock", fontSize: 9.5, monospacedDigits: true, foreground: selected ? NSColor.white.withAlphaComponent(0.9) : (thread.scheduledActive ? .controlAccentColor : .secondaryLabelColor), background: .clear, hPad: 1, vPad: 0)
            c.setFrameSize(c.preferredSize)
            trailingStack.addArrangedSubview(c)
        } else if thread.scheduledTaskCount == 1 {
            addIcon("calendar.badge.clock", color: selected ? NSColor.white.withAlphaComponent(0.9) : (thread.scheduledActive ? .controlAccentColor : .secondaryLabelColor), tip: thread.scheduledActive ? "Scheduled task active on this thread" : "Scheduled task paused on this thread")
        }
        if thread.inWorktree { addIcon("square.stack.3d.up", color: quiet, tip: thread.worktreeTooltip ?? "In its own worktree") }
        if thread.planReady, thread.statusLabel != "Plan ready" {
            addIcon("list.bullet.clipboard", color: selected ? .white : .systemPurple, tip: "Plan ready")
        }
        if let issue = thread.issueBadge, !issue.isEmpty {
            let c = SidebarCapsuleView()
            c.configure(
                text: issue,
                fontSize: 9.5,
                foreground: selected ? .white : .secondaryLabelColor,
                background: selected ? NSColor.white.withAlphaComponent(0.20) : NSColor.secondaryLabelColor.withAlphaComponent(0.15),
                hPad: 5,
                vPad: 1.5
            )
            c.setFrameSize(c.preferredSize)
            trailingStack.addArrangedSubview(c)
        }
        if !thread.pullRequest.isEmpty {
            let tint = prNSColor(thread.pullRequestState)
            let sym = PullRequestState.icon(thread.pullRequestState)
            let c = SidebarCapsuleView()
            c.configure(
                text: thread.pullRequest,
                symbol: sym,
                fontSize: 9.5,
                monospacedDigits: true,
                foreground: selected ? .white : tint,
                background: selected ? NSColor.white.withAlphaComponent(0.22) : tint.withAlphaComponent(0.15),
                hPad: 5,
                vPad: 1.5
            )
            c.setFrameSize(c.preferredSize)
            trailingStack.addArrangedSubview(c)
        }
        if thread.relation == "fork" { addIcon("arrow.branch", color: quiet, tip: "Forked thread") }
        if !thread.source.isEmpty {
            for part in thread.source.components(separatedBy: " · ") where !part.isEmpty {
                let (code, tint) = sourceBadgeInfo(part)
                let c = SidebarCapsuleView()
                c.configure(
                    text: code,
                    fontSize: 9.5,
                    weight: .semibold,
                    monospaced: true,
                    foreground: selected ? .white : tint,
                    background: selected ? NSColor.white.withAlphaComponent(0.20) : tint.withAlphaComponent(0.14),
                    hPad: 4,
                    vPad: 1
                )
                c.setFrameSize(c.preferredSize)
                trailingStack.addArrangedSubview(c)
            }
        }
        if thread.pinned { addIcon("pin.fill", color: quiet, tip: "Pinned") }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let thread = boundThread else { return nil }
        return menuProvider?(thread)
    }

    override func layout() {
        super.layout()
        selectionPill.frame = bounds.insetBy(dx: 6, dy: 2)

        // A bot's run stands under the bot's name.
        let leadingX: CGFloat = isBesideBot ? ThreadListMetrics.rowHorizontalInset + ThreadListMetrics.avatar + ThreadListMetrics.leadingGap : ThreadListMetrics.rowHorizontalInset
        let contentLeading: CGFloat
        if showsAvatar {
            let av = ThreadListMetrics.avatar
            let avY = (bounds.height - av) / 2
            avatarTile.frame = NSRect(x: leadingX, y: avY, width: av, height: av)
            if !unreadBadge.isHidden {
                let d = ThreadListMetrics.unreadBadge
                unreadBadge.frame = NSRect(x: leadingX - av * 0.12, y: avY + av - d + av * 0.12, width: d, height: d)
            }
            if !statusBadge.isHidden {
                let s = max(12, av * 0.52)
                statusBadge.frame = NSRect(x: leadingX + av - s + av * 0.10, y: avY - av * 0.10, width: s, height: s)
            }
            contentLeading = leadingX + av + ThreadListMetrics.leadingGap
        } else {
            contentLeading = leadingX + ThreadListMetrics.projectStatusSlot + ThreadListMetrics.leadingGap
        }

        let rightEdge = bounds.width - ThreadListMetrics.rowHorizontalInset
        let titleSize = titleLabel.intrinsicContentSize
        let subSize = subtitleLabel.intrinsicContentSize
        let hasSubtitle = !subtitleLabel.stringValue.isEmpty
        let hasBadges = !trailingStack.arrangedSubviews.isEmpty
        let totalTextH: CGFloat = (hasSubtitle || hasBadges)
            ? ceil(titleSize.height) + ThreadListMetrics.titleMetaGap + ceil(subSize.height)
            : ceil(titleSize.height)
        let blockBottomY = floor((bounds.height - totalTextH) / 2)
        let titleY = (hasSubtitle || hasBadges) ? blockBottomY + ceil(subSize.height) + ThreadListMetrics.titleMetaGap : blockBottomY

        if !showsAvatar {
            let slot = ThreadListMetrics.projectStatusSlot
            let slotY = titleY + (ceil(titleSize.height) - slot) / 2
            statusSlot.frame = NSRect(x: leadingX, y: slotY, width: slot, height: slot)
        }

        var titleRight = rightEdge
        if hasPlanningPill {
            let ps = planningPill.preferredSize
            planningPill.frame = NSRect(x: rightEdge - ps.width, y: titleY + (ceil(titleSize.height) - ps.height) / 2, width: ps.width, height: ps.height)
            titleRight -= ps.width + Space.xs
        } else if hasTime {
            let ts = singleLineSize(of: timeLabel)
            let rightInset = timeLabel.alignmentRectInsets.right
            timeLabel.frame = NSRect(
                x: rightEdge - ts.width + rightInset,
                y: titleY + (ceil(titleSize.height) - ts.height) / 2,
                width: ts.width,
                height: ts.height
            )
            titleRight -= max(0, ts.width - rightInset) + Space.xs
        }
        titleLabel.frame = NSRect(x: contentLeading, y: titleY, width: max(10, titleRight - contentLeading), height: ceil(titleSize.height))

        let availRowW = max(20, rightEdge - contentLeading)
        let rawBadgesW = hasBadges ? ceil(trailingStack.fittingSize.width) : 0
        let maxBadgesW = hasSubtitle ? max(40, availRowW - 72) : availRowW
        let badgesW = min(rawBadgesW, maxBadgesW)
        let badgesH = max(12, ceil(subSize.height))
        if badgesW > 0 {
            trailingStack.frame = NSRect(x: rightEdge - badgesW, y: blockBottomY, width: badgesW, height: badgesH)
        } else {
            trailingStack.frame = .zero
        }
        let subRight = badgesW > 0 ? rightEdge - badgesW - Space.xs : rightEdge
        subtitleLabel.frame = NSRect(x: contentLeading, y: blockBottomY, width: max(10, subRight - contentLeading), height: ceil(subSize.height))
    }
}

private final class MacProjectStatusSlotContainer: NSView {
    let slot = MacStatusSlotView()
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        addSubview(slot)
    }
    required init?(coder: NSCoder) { fatalError("built in code") }
    override func layout() {
        super.layout()
        slot.frame = bounds
    }
}

// MARK: - Search Hit Cell

final class MacSidebarSearchHitCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.SearchHit")

    private let selectionPill = NSView()
    private let avatar = MacProjectIconView()
    private let searchIcon = NSImageView()
    private let titleLabel = makeLabel(size: 13, weight: .regular, color: .labelColor)
    private let snippetLabel = makeLabel(size: 10, weight: .regular, color: .secondaryLabelColor)

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        selectionPill.wantsLayer = true
        selectionPill.layer?.cornerRadius = 6
        selectionPill.layer?.cornerCurve = .continuous
        selectionPill.isHidden = true
        addSubview(selectionPill)
        addSubview(avatar)
        searchIcon.image = makeSymbolImage("text.magnifyingglass", size: 12, weight: .regular)
        searchIcon.imageScaling = .scaleProportionallyDown
        searchIcon.isHidden = true
        addSubview(searchIcon)
        addSubview(titleLabel)
        snippetLabel.maximumNumberOfLines = 2
        addSubview(snippetLabel)
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(hit: SearchHitView, row: ThreadRowView?, isSelected: Bool, controlActive: Bool) {
        let accent = isSelected && controlActive
        if isSelected {
            selectionPill.layer?.backgroundColor = (accent ? NSColor.controlAccentColor : NSColor.unemphasizedSelectedContentBackgroundColor).cgColor
            selectionPill.isHidden = false
        } else {
            selectionPill.isHidden = true
        }
        if let look = hit.hitLook {
            searchIcon.isHidden = true
            avatar.isHidden = false
            avatar.configure(look: look, paused: false, size: ThreadListMetrics.avatar)
        } else if let row {
            searchIcon.isHidden = true
            avatar.isHidden = false
            avatar.configure(icon: row.projectIcon, size: ThreadListMetrics.avatar)
        } else {
            avatar.isHidden = true
            searchIcon.isHidden = false
            searchIcon.contentTintColor = accent ? .white : .secondaryLabelColor
        }
        titleLabel.stringValue = hit.title
        titleLabel.textColor = accent ? .white : .labelColor
        snippetLabel.stringValue = "\(hit.projectTitle) · \(hit.snippet)"
        snippetLabel.textColor = accent ? NSColor.white.withAlphaComponent(0.8) : .secondaryLabelColor
        needsLayout = true
    }

    override func layout() {
        super.layout()
        selectionPill.frame = bounds.insetBy(dx: 8, dy: 1)
        let leadingX: CGFloat = 14
        let av = ThreadListMetrics.avatar
        let avY = (bounds.height - av) / 2
        avatar.frame = NSRect(x: leadingX, y: avY, width: av, height: av)
        searchIcon.frame = NSRect(x: leadingX + 3, y: avY + 3, width: av - 6, height: av - 6)
        let x = leadingX + av + ThreadListMetrics.leadingGap
        let w = max(10, bounds.width - 14 - x)
        let th = ceil(titleLabel.intrinsicContentSize.height)
        titleLabel.frame = NSRect(x: x, y: bounds.height - 6 - th, width: w, height: th)
        snippetLabel.frame = NSRect(x: x, y: 4, width: w, height: max(12, bounds.height - 12 - th))
    }
}

// MARK: - Utility Row Cell

final class MacSidebarUtilityRowCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.Utility")

    private let hoverBg = NSView()
    private let iconView = NSImageView()
    private let titleLabel = makeLabel(size: 11, weight: .medium, color: .secondaryLabelColor)
    private let countBadge = SidebarCapsuleView()
    private var slotWidth: CGFloat = ThreadListMetrics.avatar
    private var onTap: (() -> Void)?
    private var trackingAreaRef: NSTrackingArea?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        hoverBg.wantsLayer = true
        hoverBg.layer?.cornerRadius = Radius.chip
        hoverBg.layer?.cornerCurve = .continuous
        hoverBg.layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(0.06).cgColor
        hoverBg.isHidden = true
        addSubview(hoverBg)

        iconView.imageScaling = .scaleProportionallyDown
        iconView.contentTintColor = .tertiaryLabelColor
        addSubview(iconView)
        addSubview(titleLabel)
        addSubview(countBadge)

        addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(handleClick)))
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(title: String, slotWidth: CGFloat, count: UInt32?, expanded: Bool?, onTap: @escaping () -> Void) {
        self.slotWidth = slotWidth
        self.onTap = onTap
        titleLabel.stringValue = title
        if let expanded {
            iconView.image = makeSymbolImage(expanded ? "chevron.down" : "chevron.right", size: 9, weight: .bold)
        } else {
            iconView.image = makeSymbolImage("ellipsis", size: 10, weight: .regular)
        }
        if let count, count > 0 {
            countBadge.configure(
                text: "\(count)",
                fontSize: 10,
                weight: .medium,
                monospacedDigits: true,
                foreground: .tertiaryLabelColor,
                background: NSColor.labelColor.withAlphaComponent(0.08),
                hPad: 6,
                vPad: 1.5
            )
            countBadge.isHidden = false
        } else {
            countBadge.isHidden = true
        }
        needsLayout = true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingAreaRef { removeTrackingArea(existing) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        trackingAreaRef = area
    }

    override func mouseEntered(with event: NSEvent) { hoverBg.isHidden = false }
    override func mouseExited(with event: NSEvent) { hoverBg.isHidden = true }
    override func prepareForReuse() {
        super.prepareForReuse()
        hoverBg.isHidden = true
    }

    override func layout() {
        super.layout()
        hoverBg.frame = bounds.insetBy(dx: 8, dy: 1)
        let x0: CGFloat = 14
        let midY = bounds.height / 2
        iconView.frame = NSRect(x: x0, y: midY - 6, width: slotWidth, height: 12)
        var rightX = bounds.width - 14
        if !countBadge.isHidden {
            let cs = countBadge.preferredSize
            countBadge.frame = NSRect(x: rightX - cs.width, y: midY - cs.height / 2, width: cs.width, height: cs.height)
            rightX -= cs.width + Space.xs
        }
        let tx = x0 + slotWidth + ThreadListMetrics.leadingGap
        let th = ceil(titleLabel.intrinsicContentSize.height)
        titleLabel.frame = NSRect(x: tx, y: midY - th / 2, width: max(10, rightX - tx), height: th)
    }

    @objc private func handleClick() { onTap?() }
}

// MARK: - Terminal Attention Cell

final class MacSidebarTerminalAttentionCell: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("MacSidebar.TerminalAttention")

    private let iconView = NSImageView()
    private let titleLabel = makeLabel(size: 13, weight: .regular, color: .labelColor)
    private let statusLabel = makeLabel(size: 11, weight: .regular, color: .secondaryLabelColor)
    private let convoButton = NSButton()
    private var onOpen: (() -> Void)?
    private var onOpenConversation: (() -> Void)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        iconView.image = makeSymbolImage("terminal", size: 12, weight: .medium)
        iconView.imageScaling = .scaleProportionallyDown
        iconView.contentTintColor = .secondaryLabelColor
        addSubview(iconView)
        addSubview(titleLabel)
        statusLabel.lineBreakMode = .byTruncatingMiddle
        addSubview(statusLabel)

        convoButton.isBordered = false
        convoButton.image = makeSymbolImage("bubble.left", size: 13, weight: .medium)
        convoButton.contentTintColor = .secondaryLabelColor
        convoButton.target = self
        convoButton.action = #selector(handleOpenConversation)
        convoButton.toolTip = "Open conversation"
        addSubview(convoButton)

        addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(handleOpen)))
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(terminal: TerminalDetailView, onOpen: @escaping () -> Void, onOpenConversation: ((String) -> Void)?) {
        self.onOpen = onOpen
        if let thread = terminal.agentThreadId, let cb = onOpenConversation {
            self.onOpenConversation = { cb(thread) }
            convoButton.isHidden = false
            convoButton.setAccessibilityLabel("Open the conversation of \(terminal.title ?? terminal.label)")
        } else {
            self.onOpenConversation = nil
            convoButton.isHidden = true
        }
        titleLabel.stringValue = terminal.title ?? terminal.label
        let status: String = switch terminal.agent?.activity {
        case "needsInput": "Needs input"
        case "finished": "Finished"
        default: "Working"
        }
        iconView.contentTintColor = switch terminal.agent?.activity {
        case "needsInput": .systemOrange
        case "finished": .controlAccentColor
        default: .systemGreen
        }
        let path = terminal.reportedCwd ?? terminal.cwd
        let parts = path.split(separator: "/")
        let place = parts.count > 2 ? "…/" + parts.suffix(2).joined(separator: "/") : path
        statusLabel.stringValue = place.isEmpty ? status : "\(status) · \(place)"
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let x0: CGFloat = ThreadListMetrics.rowHorizontalInset
        let av = ThreadListMetrics.avatar
        iconView.frame = NSRect(x: x0 + (av - 16) / 2, y: (bounds.height - 16) / 2, width: 16, height: 16)
        let textX = x0 + av + ThreadListMetrics.leadingGap
        var rightX = bounds.width - ThreadListMetrics.rowHorizontalInset
        if !convoButton.isHidden {
            convoButton.frame = NSRect(x: rightX - 24, y: (bounds.height - 24) / 2, width: 24, height: 24)
            rightX -= 28
        }
        let w = max(10, rightX - textX)
        let sh = ceil(statusLabel.intrinsicContentSize.height)
        let th = ceil(titleLabel.intrinsicContentSize.height)
        let totalH = th + ThreadListMetrics.titleMetaGap + sh
        let bottomY = floor((bounds.height - totalH) / 2)
        statusLabel.frame = NSRect(x: textX, y: bottomY, width: w, height: sh)
        titleLabel.frame = NSRect(x: textX, y: bottomY + sh + ThreadListMetrics.titleMetaGap, width: w, height: th)
    }

    @objc private func handleOpen(_ recognizer: NSClickGestureRecognizer) {
        if !convoButton.isHidden && convoButton.frame.contains(recognizer.location(in: self)) { return }
        onOpen?()
    }

    @objc private func handleOpenConversation() { onOpenConversation?() }
}
