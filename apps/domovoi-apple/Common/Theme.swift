import App
import SwiftUI

// The one scale of spacing, corner radii, tints and surfaces both apps draw
// with. Views use these instead of literal numbers, so a row, a card and a
// chip line up wherever they appear.

/// Spacing on a 4 pt grid.
enum Space {
    static let xxs = MevSpacing.xxs
    static let xs = MevSpacing.xs
    /// Between `xs` and `s`: chip insets, compact rows.
    static let tight = MevSpacing.tight
    static let s = MevSpacing.s
    static let m = MevSpacing.m
    static let l = MevSpacing.l
    static let xl = MevSpacing.xl
    static let xxl = MevSpacing.xxl

    /// The transcript's side margin: narrow on a phone.
    #if os(iOS)
    @MainActor static var gutter: CGFloat { Platform.isPhone ? l : xl }
    #else
    static let gutter: CGFloat = xl
    #endif

    /// The conversation with its margins: the transcript and the composer under
    /// it are never wider than this, so their edges line up.
    static var column: CGFloat { Reading.column + xl * 2 }

    /// Widest a page of settings-like rows gets.
    static let page: CGFloat = 900

    /// Content under a disclosure header starts under its icon, not its chevron.
    static let disclosureIndent: CGFloat = Size.chevron + s
}

/// Fixed sizes: tap targets, icon columns, dots, avatars.
enum Size {
    /// The smallest a thing to tap gets on a touch screen.
    static let tap: CGFloat = 44
    /// Every chip: the composer's, the new thread's, the palette's back chip.
    static let chip = MevSize.chip
    /// The icon column of a card or transcript row: titles line up whatever the symbol.
    static let rowIcon = MevSize.rowIcon
    /// The leading column of a list or settings row, and of option cards.
    static let listIcon = MevSize.listIcon
    /// A thread's avatar (the base for `@ScaledMetric`).
    static let avatar: CGFloat = 32
    /// Status and unread dots.
    static let dot = MevSize.dot
    /// A disclosure chevron's column.
    static let chevron = MevSize.chevron
    /// The big symbol over an empty state or the pairing screen.
    static let heroIcon: CGFloat = 44
    /// An icon-only button: a panel header's, a message's actions, the sidebar's footer.
    static let iconButton = MevSize.iconButton
    /// An icon-only button inside a row or a chip.
    static let iconButtonCompact = MevSize.iconButtonCompact
}

/// Shared layout geometry for the thread list across macOS, iPadOS, and iPhone,
/// keeping headers, rows, utility disclosures, and quick-nav controls on one
/// consistent 2-rail grid.
enum ThreadListMetrics {
    #if os(macOS)
    static let avatar: CGFloat = 22
    static let projectStatusSlot: CGFloat = 14
    static let projectHeaderIcon: CGFloat = 18
    static let sectionHeaderIcon: CGFloat = 16
    static let chevronWidth: CGFloat = 10
    static let leadingGap: CGFloat = Space.tight      // 6 pt
    static let headerGap: CGFloat = Space.xs          // 4 pt
    static let rowVerticalInset: CGFloat = 4
    static let sectionTopGap: CGFloat = 6
    static let rowHorizontalInset: CGFloat = 12
    static let titleMetaGap: CGFloat = 3
    static let unreadBadge: CGFloat = 7
    static let quietDot: CGFloat = 4.5
    #else
    static let avatar: CGFloat = 30
    static let projectStatusSlot: CGFloat = 16
    static let projectHeaderIcon: CGFloat = 20
    static let sectionHeaderIcon: CGFloat = 18
    static let chevronWidth: CGFloat = Size.chevron   // 12 pt
    static let leadingGap: CGFloat = 10
    static let projectLeadingGap: CGFloat = Space.s   // 8 pt
    static let headerGap: CGFloat = Space.tight       // 6 pt
    static let rowHorizontalInset: CGFloat = 14
    static let rowVerticalInset: CGFloat = 8
    static let titleMetaGap: CGFloat = 3
    static let sectionSpacing: CGFloat = Space.m      // 12 pt
    static let unreadBadge: CGFloat = 8
    static let quietDot: CGFloat = 5
    #endif
}

/// Corner radii. One per kind of thing, never adjusted by a point or two:
/// `card` for transcript cards and inline banners, `chip` for blocks set in
/// text (code, tables, hunks) and thumbnails in a bubble, `bubble` for
/// floating banners, `panel` for the composer and what stacks on it.
enum Radius {
    /// Code blocks, inline badges, diff hunks.
    static let chip: CGFloat = ChatMetrics.blockRadius
    /// Tool rows, plans, to-dos, approvals.
    static let card: CGFloat = ChatMetrics.cardRadius
    /// Floating chrome.
    static let bubble = MevRadius.bubble
    /// The composer, and what stacks on it.
    static let panel: CGFloat = ChatMetrics.composerRadius
}

/// What a colour means, not which colour it is.
enum Tint {
    static let plan = Color.purple
    static let danger = Color.red
    static let caution = Color.orange
    static let success = Color.green
    static let question = Color.blue
    /// Find matches.
    static let highlight = Color.yellow
    /// A favourite (a starred model).
    static let favorite = Color.yellow
    /// Added and removed lines in a diff.
    static let diffAdd = Color.green
    static let diffDel = Color.red
    /// Which agent a thread runs on.
    static let codex = Color.teal
    static let claude = Color.orange
    static let pi = Color.pink
    static let antigravity = Color.indigo
    private static let others: [Color] = [.blue, .mint, .brown, .cyan, .yellow]

    /// The tint of a provider by its key (`claude`, `codex`, `pi`,
    /// `antigravity`); any other gets one of a few more, the same each time.
    static func provider(_ key: String) -> Color {
        switch key {
        case "claude": claude
        case "codex": codex
        case "pi": pi
        case "antigravity": antigravity
        default: others[key.unicodeScalars.reduce(0) { $0 + Int($1.value) } % others.count]
        }
    }

    /// The tint of an agent as the core names it ("Claude Code", "Codex", "Pi", "Antigravity").
    static func agent(_ name: String) -> Color {
        switch name {
        case "Codex": codex
        case "Pi": pi
        case "Antigravity": antigravity
        default: claude
        }
    }
}

/// Type roles.
enum TypeRole {
    static let rowTitle = Font.callout
    static let meta = Font.caption
    static let mono = Font.system(.callout, design: .monospaced)
    /// A step's line in the conversation, and the counts and times beside one.
    #if os(macOS)
    static let step = Font.system(size: ChatMetrics.step)
    static let stepMono = Font.system(size: ChatMetrics.step - 0.5, design: .monospaced)
    static let note = Font.system(size: ChatMetrics.meta)
    #else
    static let step = Font.callout
    static let stepMono = Font.system(.callout, design: .monospaced)
    static let note = Font.caption
    #endif
    static let monoSmall = Font.system(.caption, design: .monospaced)
    /// Code blocks and diffs: a touch under `mono`, so more fits per line.
    /// On iPhone and iPad it follows the user's text size.
    #if os(iOS)
    static let code = Font.system(.caption, design: .monospaced)
    #else
    static let code = Font.system(size: 11.5, design: .monospaced)
    #endif
    /// A section's title in options and panels.
    static let sectionHeader = Font.subheadline.weight(.semibold)
    /// A card's own title (plan, to-dos, subagent).
    static let cardTitle = Font.callout.weight(.semibold)
    /// The second line of meta: under `meta`, or beside it.
    static let metaSmall = Font.caption2
    /// Text in a badge capsule.
    static let badge = Font.caption2.weight(.medium)
}

extension EnvironmentValues {
    #if os(macOS)
    /// The Mac's prose size against `ChatMetrics.body`. Outside the transcript it is
    /// the system's body size.
    @Entry var proseScale: CGFloat = 13 / ChatMetrics.body
    #endif
}

/// The user's own text, in the size of the replies to it.
private struct MessageText: ViewModifier {
    #if os(macOS)
    @Environment(\.proseScale) private var proseScale
    #endif

    func body(content: Content) -> some View {
        #if os(macOS)
        content.font(.system(size: (ChatMetrics.body * proseScale).rounded())).lineSpacing(Prose.lineSpacing)
        #else
        content.lineSpacing(Prose.lineSpacing)
        #endif
    }
}

extension View {
    func messageText() -> some View { modifier(MessageText()) }
}

/// Symbol sizes for icons that stand alone. A symbol beside text in a label
/// or a badge takes the text's font instead. The Mac's are fixed: its small
/// text styles are all 10 pt, too small for a symbol to read.
enum IconRole {
    #if os(macOS)
    /// An icon-only button.
    static let action = Font.system(size: 15, weight: .medium)
    /// An icon-only button inside a row or a chip.
    static let compact = Font.system(size: 12, weight: .medium)
    /// The icon column of a transcript row or card.
    static let row = Font.system(size: 14, weight: .medium)
    /// `pencil` as an icon-only button: it draws small in its box, so two
    /// points up it weighs the same as the symbols beside it.
    static let pencil = Font.system(size: pencilPointSize, weight: .medium)
    #else
    static let action = Font.body.weight(.medium)
    static let compact = Font.subheadline.weight(.medium)
    static let row = Font.body.weight(.medium)
    static let pencil = action
    #endif
    /// `action` and `pencil` for AppKit buttons.
    static let actionPointSize: CGFloat = 15
    static let pencilPointSize: CGFloat = 17
}

/// How big an icon-only control is.
enum IconControl {
    case regular, compact

    var font: Font { self == .regular ? IconRole.action : IconRole.compact }
    var side: CGFloat { self == .regular ? Size.iconButton : Size.iconButtonCompact }
}

/// An icon-only button: one symbol size, a square to click with a quiet
/// fill under the pointer on the Mac, a full tap target on a touch screen.
struct IconButtonStyle: ButtonStyle {
    var size = IconControl.regular

    func makeBody(configuration: Configuration) -> some View {
        IconButtonBody(configuration: configuration, size: size)
    }
}

extension ButtonStyle where Self == IconButtonStyle {
    static var icon: IconButtonStyle { IconButtonStyle() }
    static var iconCompact: IconButtonStyle { IconButtonStyle(size: .compact) }
}

private struct IconButtonBody: View {
    let configuration: ButtonStyleConfiguration
    let size: IconControl
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    var body: some View {
        configuration.label
            .iconGlyph(size)
            #if os(macOS)
            .foregroundStyle(tint)
            .background {
                RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                    .fill(Color.primary.opacity(!enabled ? 0 : configuration.isPressed ? 0.14 : hovering ? 0.08 : 0))
                    .padding(Space.xxs)
            }
            .onHover { hovering = $0 }
            .opacity(enabled ? 1 : 0.4)
            #else
            .foregroundStyle(configuration.role == .destructive ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.tint))
            .opacity(!enabled ? 0.4 : configuration.isPressed ? 0.5 : 1)
            #endif
    }

    private var tint: AnyShapeStyle {
        guard hovering, enabled else { return AnyShapeStyle(.secondary) }
        return configuration.role == .destructive ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.primary)
    }
}

#if os(macOS)
/// What `IconButtonStyle` draws around its symbol, for a `Menu`.
private struct IconMenuChrome: ViewModifier {
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    func body(content: Content) -> some View {
        content
            .foregroundStyle(hovering && enabled ? .primary : .secondary)
            .background {
                RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                    .fill(Color.primary.opacity(hovering && enabled ? 0.08 : 0))
                    .padding(Space.xxs)
            }
            .onHover { hovering = $0 }
            .opacity(enabled ? 1 : 0.4)
    }
}
#endif

extension View {
    /// A quiet card: one fill and a hairline edge, the same everywhere.
    func cardSurface(_ radius: CGFloat = Radius.card, tint: Color? = nil) -> some View {
        modifier(CardSurface(radius: radius, tint: tint))
    }

    /// A chip on glass where the OS has it (iOS 26, macOS 26), on a
    /// material otherwise. `selected` fills it with `tint`.
    func glassChip(tint: Color? = nil, selected: Bool = false, in shape: some Shape = Capsule()) -> some View {
        modifier(GlassChip(tint: tint, selected: selected, shape: AnyShape(shape)))
    }

    /// Floating chrome (the composer, banners, jump-to-end) on glass.
    func glassPanel(in shape: some Shape = RoundedRectangle(cornerRadius: Radius.bubble, style: .continuous), tint: Color? = nil) -> some View {
        modifier(GlassPanel(shape: AnyShape(shape), tint: tint))
    }
}

private struct CardSurface: ViewModifier {
    let radius: CGFloat
    let tint: Color?

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content
            .background {
                if let tint {
                    shape.fill(tint.opacity(0.08))
                } else {
                    shape.fill(.fill.quaternary)
                }
            }
            .overlay {
                shape.strokeBorder(tint.map { $0.opacity(0.28) } ?? Color.primary.opacity(0.07), lineWidth: 0.5)
            }
    }
}

private struct GlassChip: ViewModifier {
    let tint: Color?
    let selected: Bool
    let shape: AnyShape

    func body(content: Content) -> some View {
        if #available(iOS 26, macOS 26, *) {
            content.glassEffect(selected ? .regular.tint((tint ?? .accentColor).opacity(0.55)).interactive() : .regular.interactive(), in: shape)
        } else {
            content
                .background(selected ? AnyShapeStyle((tint ?? .accentColor).opacity(0.25)) : AnyShapeStyle(.regularMaterial), in: shape)
                .overlay(shape.stroke(Color.primary.opacity(0.08), lineWidth: 0.5))
        }
    }
}

private struct GlassPanel: ViewModifier {
    let shape: AnyShape
    let tint: Color?

    func body(content: Content) -> some View {
        if #available(iOS 26, macOS 26, *) {
            content.glassEffect(tint.map { .regular.tint($0.opacity(0.5)) } ?? .regular, in: shape)
        } else {
            content
                .background(.regularMaterial, in: shape)
                .background(tint.map { $0.opacity(0.3) } ?? .clear, in: shape)
                .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
        }
    }
}

/// Groups glass shapes so they blend and morph into each other (iOS 26),
/// or just stacks them.
struct GlassGroup<Content: View>: View {
    var spacing: CGFloat = Space.s
    @ViewBuilder let content: () -> Content

    var body: some View {
        if #available(iOS 26, macOS 26, *) {
            GlassEffectContainer(spacing: spacing) { content() }
        } else {
            content()
        }
    }
}

/// A gentle pulse for "something is happening", off under Reduce Motion.
struct Pulse: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var on = false

    func body(content: Content) -> some View {
        // The repeating animation reaches only the opacity in the closure.
        // Started with `withAnimation`, or keyed to `on` with
        // `.animation(_:value:)`, it also took any move or resize of the view
        // made in the same update (a lazy row settling from its estimated
        // place, the transcript following its end) and repeated that
        // forever: dots swung between stale heights, tiles slid off icons.
        content
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.8).repeatForever(autoreverses: true)) {
                $0.opacity(reduceMotion || on ? 1 : 0.35)
            }
            .onAppear { on = true }
    }
}

extension View {
    /// Selectable text that may be cut to a few lines. On macOS a selectable
    /// `Text` with a line limit lays out at the limit but draws every line,
    /// over whatever is below it: while `limited` it isn't selectable there
    /// (and is clipped to its frame).
    @ViewBuilder
    func selectable(limited: Bool) -> some View {
        #if os(macOS)
        if limited { clipped() } else { textSelection(.enabled) }
        #else
        textSelection(.enabled)
        #endif
    }

    /// Selectable text on the Mac. On iPhone a long press on a transcript
    /// row opens its menu (Copy, Select Text), which inline selection would
    /// take over.
    @ViewBuilder
    func selectableText() -> some View {
        #if os(macOS)
        textSelection(.enabled)
        #else
        self
        #endif
    }

    /// A glass button (`prominent`: tinted) where the OS has glass.
    @ViewBuilder
    func glassButton(prominent: Bool = false) -> some View {
        if #available(iOS 26, macOS 26, *) {
            if prominent { buttonStyle(.glassProminent) } else { buttonStyle(.glass) }
        } else {
            if prominent { buttonStyle(.borderedProminent) } else { buttonStyle(.bordered) }
        }
    }

    /// A quiet fill under the pointer (Mac rows, chips and tabs); nothing
    /// on a touch screen.
    func hoverHighlight(_ radius: CGFloat = Radius.chip, active: Bool = false) -> some View {
        modifier(HoverHighlight(radius: radius, active: active))
    }

    func pulsing() -> some View { modifier(Pulse()) }

    /// On a touch screen, at least `Size.tap` tall and tappable across its
    /// frame; as is elsewhere. Goes on a button's label, inside the button.
    @ViewBuilder
    func tapTarget(width: Bool = false) -> some View {
        #if os(iOS)
        frame(minWidth: width ? Size.tap : nil, minHeight: Size.tap).contentShape(Rectangle())
        #else
        self
        #endif
    }

    /// A button's label in a padded panel (a toast, a notice): `Size.tap`
    /// tall on a touch screen, reaching into the panel's own padding
    /// (`inset`) instead of making the panel taller. As is elsewhere.
    @ViewBuilder
    func tapTarget(inPadding inset: CGFloat, width: Bool = false) -> some View {
        #if os(iOS)
        tapTarget(width: width).padding(.vertical, -inset)
        #else
        self
        #endif
    }

    /// A card's header (or the button row that sets a card's height): the
    /// card's top and bottom padding inside the button, so all of it taps.
    /// The card itself then pads only its sides.
    func cardRowInset() -> some View {
        padding(.vertical, Space.m).contentShape(Rectangle()).tapTarget()
    }

    /// A card's action buttons: small on the Mac, full size on a touch screen.
    @ViewBuilder
    func cardControlSize() -> some View {
        #if os(iOS)
        controlSize(.regular)
        #else
        controlSize(.small)
        #endif
    }

    /// A small capsule beside a title (a PR, a source, a count): one size
    /// and fill everywhere. No tint: a quiet grey.
    func badgeCapsule(tint: Color? = nil) -> some View { mevBadgeCapsule(tint: tint) }

    /// The symbol of an icon-only control at its size: a square to click on
    /// the Mac, a full tap target on a touch screen. `IconButtonStyle` adds
    /// it; a `Menu`'s label, which takes no button style of ours, wears it
    /// directly.
    @ViewBuilder
    func iconGlyph(_ size: IconControl = .regular) -> some View {
        #if os(macOS)
        font(size.font).frame(width: size.side, height: size.side).contentShape(Rectangle())
        #else
        font(size.font).tapTarget(width: true)
        #endif
    }

    /// A `Menu` whose label is one symbol (wearing `iconGlyph`), drawn like
    /// an icon button: no indicator, the same fill under the pointer.
    @ViewBuilder
    func iconMenu() -> some View {
        #if os(macOS)
        menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize().modifier(IconMenuChrome())
        #else
        menuIndicator(.hidden).buttonStyle(.borderless)
        #endif
    }

    /// A fixed-width icon column, so the titles beside icons line up.
    func iconColumn(_ width: CGFloat = Size.rowIcon) -> some View { mevIconColumn(width) }

    /// The sheets that hold options and pickers: half height, pulled up for
    /// more, with the grabber showing.
    func standardSheet() -> some View {
        #if os(iOS)
        presentationDetents([.medium, .large]).presentationDragIndicator(.visible)
        #else
        self
        #endif
    }
}

// The rows every screen shares (MevAppleSwiftUI).
typealias DisclosureChevron = MevDisclosureChevron
typealias LoadingRow = MevLoadingRow
typealias ErrorRow = MevErrorRow
typealias SettingsRow = MevSettingsRow
typealias FileChangeRow = MevFileChangeRow

extension MevFileChangeRow {
    /// A changed file as the core names the change.
    init(path: String, added: Int, removed: Int, oldPath: String? = nil, change: DiffChangeKind) {
        let kind: MevDiffChangeKind = switch change {
        case .modified: .modified
        case .added: .added
        case .deleted: .deleted
        case .renamed: .renamed
        case .binary: .binary
        }
        self.init(path: path, added: added, removed: removed, oldPath: oldPath, change: kind)
    }
}

extension MevFileEntry {
    /// A row of the thread folder's tree; ignored files are dimmed.
    init(_ entry: FileEntryView) {
        self.init(
            path: entry.path,
            name: entry.name,
            isDirectory: entry.directory,
            depth: Int(entry.depth),
            expanded: entry.expanded,
            isDimmed: entry.ignored
        )
    }
}

private struct HoverHighlight: ViewModifier {
    let radius: CGFloat
    /// Drawn as if hovered (the highlighted row of a list driven by keys).
    let active: Bool
    @State private var hovering = false

    func body(content: Content) -> some View {
        content
            .background {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .fill(active ? AnyShapeStyle(Color.accentColor.opacity(0.18)) : hovering ? AnyShapeStyle(Color.primary.opacity(0.06)) : AnyShapeStyle(.clear))
            }
            #if os(macOS)
            .onHover { hovering = $0 }
            #endif
    }
}

/// `DOMOVOI_PRINT_CHANGES=1` (debug builds): the heavy views print why they
/// drew again (`Self._printChanges()`), to find what redraws per token.
enum DebugViews {
    #if DEBUG
    static let printChanges = ProcessInfo.processInfo.environment["DOMOVOI_PRINT_CHANGES"] == "1"
    #else
    static let printChanges = false
    #endif
}
