import App
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Shared palette; darker light-mode shades keep small letters legible.
enum ProjectPalette {
    static let keys = ["gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose"]
    static let light: [UInt32] = [0x4b5563, 0x991b1b, 0x9a3412, 0x92400e, 0x854d0e, 0x3f6212, 0x166534, 0x065f46, 0x115e59, 0x155e75, 0x075985, 0x1e40af, 0x4338ca, 0x6d28d9, 0x7e22ce, 0xa21caf, 0x9d174d, 0x9f1239]
    static let dark: [UInt32] = [0x9ca3af, 0xfca5a5, 0xfb923c, 0xfbbf24, 0xfacc15, 0xa3e635, 0x4ade80, 0x34d399, 0x2dd4bf, 0x22d3ee, 0x38bdf8, 0x60a5fa, 0xa5b4fc, 0xc4b5fd, 0xd8b4fe, 0xe879f9, 0xf9a8d4, 0xfda4af]
    static func rgb(_ key: String, dark usesDarkPalette: Bool) -> UInt32 {
        let index = keys.firstIndex(of: key) ?? 0
        return usesDarkPalette ? dark[index] : light[index]
    }

    static func foreground(_ key: String) -> Color {
        #if os(macOS)
        return Color(nsColor: NSColor(name: nil) { appearance in
            let hex = rgb(key, dark: appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua)
            return NSColor(srgbRed: Double((hex >> 16) & 255) / 255, green: Double((hex >> 8) & 255) / 255, blue: Double(hex & 255) / 255, alpha: 1)
        })
        #else
        return Color(uiColor: UIColor { traits in
            let hex = rgb(key, dark: traits.userInterfaceStyle == .dark)
            return UIColor(red: Double((hex >> 16) & 255) / 255, green: Double((hex >> 8) & 255) / 255, blue: Double(hex & 255) / 255, alpha: 1)
        })
        #endif
    }
}

enum LucideSymbols {
    static let names = ["folder-code", "code-2", "terminal", "globe-2", "server", "database", "bot", "sparkles", "smartphone", "monitor", "cloud-cog", "package", "book-open", "flask-conical", "shield-check", "rocket", "gamepad-2", "music", "image", "shopping-bag", "git-branch", "workflow", "wrench", "layers-3"]
    static let symbols = ["folder", "chevron.left.forwardslash.chevron.right", "terminal", "globe", "server.rack", "externaldrive", "cpu", "sparkles", "iphone", "desktopcomputer", "cloud", "shippingbox", "book", "flask", "checkmark.shield", "paperplane", "gamecontroller", "music.note", "photo", "bag", "arrow.triangle.branch", "point.3.connected.trianglepath.dotted", "wrench", "square.3.layers.3d"]
    static func sf(_ name: String) -> String {
        if name == "message-square-dashed" { return "bubble.left" }
        return names.firstIndex(of: name).map { symbols[$0] } ?? "folder"
    }
}

@MainActor
struct ProjectIconTile: View, @preconcurrency Equatable {
    let icon: ProjectIconView
    let size: CGFloat
    var core: Core? = nil
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        // Observe `version` only when this tile actually displays a remote image URL.
        let image: PlatformImage? = icon.imageUrl.flatMap { url in
            _ = ProjectIconStore.shared.version
            return ProjectIconStore.shared.cachedImage(for: icon)
        }
        Group {
            if let image {
                Image(platformImage: image).resizable().scaledToFit()
            } else {
                glyph
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: size * 0.25, style: .continuous))
        .onAppear {
            if icon.loadKey != nil || icon.imageUrl != nil {
                ProjectIconStore.shared.ensureResolved(icon, core: core)
            }
        }
        .accessibilityHidden(true)
    }

    private var glyph: some View {
        Group {
            switch icon.kind {
            case "emoji": Text(icon.text).font(.system(size: size * 0.7))
            case "symbol": Image(systemName: LucideSymbols.sf(icon.symbol)).font(.system(size: size * 0.55, weight: .semibold))
            default: Text(icon.text).font(.system(size: size * 0.45, weight: .bold, design: .monospaced)).lineLimit(1).minimumScaleFactor(0.5)
            }
        }
        .foregroundStyle(ProjectPalette.foreground(icon.color))
        .frame(width: size, height: size)
        .background(ProjectPalette.foreground(icon.color).opacity(scheme == .dark ? 0.16 : 0.10))
    }
    static func == (lhs: Self, rhs: Self) -> Bool { lhs.icon == rhs.icon && lhs.size == rhs.size }
}

struct ThreadAvatar: View, @MainActor Equatable {
    let icon: ProjectIconView
    /// A bot's picture stands for the project's icon.
    var bot: ThreadBotView? = nil
    let status: String
    var unread: Bool = false
    var selected: Bool = false
    var planReady: Bool = false
    var sectionKind: String? = nil
    let size: CGFloat
    let core: Core

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.icon == rhs.icon
            && lhs.bot?.botLook == rhs.bot?.botLook
            && lhs.bot?.botPaused == rhs.bot?.botPaused
            && lhs.status == rhs.status
            && lhs.unread == rhs.unread
            && lhs.selected == rhs.selected
            && lhs.planReady == rhs.planReady
            && lhs.sectionKind == rhs.sectionKind
            && lhs.size == rhs.size
    }

    var body: some View {
        Group {
            if let bot {
                BotPicture(look: bot.botLook, paused: bot.botPaused, size: size)
            } else {
                ProjectIconTile(icon: icon, size: size, core: core)
            }
        }
            .overlay(alignment: .topLeading) {
                if unread {
                    let dot = ThreadListMetrics.unreadBadge
                    Circle()
                        .fill(selected ? Color.white : Color.accentColor)
                        .frame(width: dot, height: dot)
                        .overlay {
                            Circle()
                                .stroke(selected ? Color.accentColor : Color.clear, lineWidth: 1.5)
                        }
                        .background {
                            if !selected {
                                Circle()
                                    .fill(.background)
                                    .frame(width: dot + 3, height: dot + 3)
                            }
                        }
                        .offset(x: -size * 0.12, y: -size * 0.12)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if StatusStyle.symbol(status) != nil {
                    let badge = max(12, size * 0.52)
                    StatusIcon(status: status, selected: selected, slotSize: badge)
                        .background {
                            if selected {
                                Circle().fill(Color.accentColor)
                            } else {
                                Circle().fill(.background)
                            }
                        }
                        .offset(x: size * 0.10, y: size * 0.10)
                } else if planReady, sectionKind != "plan-ready" {
                    let badge = max(12, size * 0.52)
                    Image(systemName: "list.bullet.clipboard.fill")
                        .font(.system(size: badge * 0.62, weight: .semibold))
                        .foregroundStyle(selected ? .white : Tint.plan)
                        .frame(width: badge, height: badge)
                        .background {
                            if selected {
                                Circle().fill(Color.accentColor)
                            } else {
                                Circle().fill(.background)
                            }
                        }
                        .offset(x: size * 0.10, y: size * 0.10)
                }
            }
            .accessibilityHidden(true)
    }
}

enum SectionStyle {
    static func symbol(_ kind: String) -> String {
        switch kind {
        case "bots": "person.2.fill"
        case "inbox": "tray.fill"
        case "plan-ready": "list.bullet.clipboard.fill"
        case "running": "play.circle"
        case "inactive": "moon.zzz.fill"
        case "archived": "archivebox.fill"
        case "snoozed": "moon.zzz"
        default: "hand.raised.fill"
        }
    }
    static func tint(_ kind: String) -> Color {
        switch kind {
        case "bots": .teal
        case "inbox": .accentColor
        case "plan-ready": Tint.plan
        case "running": .green
        case "inactive": .indigo
        case "snoozed": .purple
        case "needs-you": Tint.caution
        default: .secondary
        }
    }
    static func badgeTint(_ kind: String) -> Color? {
        switch kind {
        case "needs-you": Tint.caution
        case "plan-ready": Tint.plan
        case "running": .green
        case "inbox": .accentColor
        default: nil
        }
    }
}

struct SectionGlyph: View {
    let kind: String
    var count: UInt32 = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var body: some View {
        Group {
            if kind == "running", count > 0, !reduceMotion {
                ProgressView().controlSize(.mini)
            } else {
                Image(systemName: SectionStyle.symbol(kind)).foregroundStyle(SectionStyle.tint(kind))
            }
        }
        .iconColumn(ThreadListMetrics.sectionHeaderIcon)
        .accessibilityHidden(true)
    }
}

struct CountCapsule: View {
    let count: UInt32
    var muted: Bool = false
    var tint: Color? = nil
    var body: some View {
        Text("\(count)").monospacedDigit()
            .foregroundStyle(tint.map { AnyShapeStyle($0) } ?? (muted ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.secondary)))
            .badgeCapsule(tint: tint)
            .accessibilityHidden(true)
    }
}

extension SidebarProjectView {
    /// Active (non-settled) threads in this project, including ones behind "Show more".
    var activeCount: UInt32 { UInt32(threads.count) + hiddenCount }

    /// Count shown in the project header: active threads when any exist, else earlier sessions.
    var displayCount: UInt32 { activeCount > 0 ? activeCount : earlierCount }

    var hasApproval: Bool { threads.contains { $0.status == "approval" } }
    var hasWorking: Bool { threads.contains { $0.status == "working" } }
    var hasUnread: Bool { threads.contains(where: \.unread) }
}

extension ThreadRowView {
    var spokenLabel: String {
        [title.isEmpty ? "New thread" : title, bot.map { "Bot, \($0.liveLine)" } ?? projectTitle, statusLabel.isEmpty ? age : statusLabel, unread ? "Unread" : "", pinned ? "Pinned" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
    }
    func subtitle(showsProject: Bool) -> String {
        if let bot { return bot.liveLine }
        return threadSubtitle(showsProject: showsProject)
    }
    private func threadSubtitle(showsProject: Bool) -> String {
        [fromBot.map { "From \($0.originBotName)" } ?? "", showsProject ? projectTitle : "", modelLabel, branch.map { "⑂ \($0)" } ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// Compact trailing time or status text: inside the `Running` section, the
    /// header and avatar spinner already say "Working", so show just the elapsed
    /// duration (`"7m"` instead of `"Working 7m"`). Inside `Plan Ready`, omit
    /// the redundant `"Plan ready"` text and show age. Inside `Snoozed`, show
    /// the wake time.
    func displayStatusLabel(inSection sectionKind: String?) -> String {
        if sectionKind == "snoozed", snoozedUntilMs > 0 {
            return SnoozeTimes.label(snoozedUntilMs)
        }
        if !statusLabel.isEmpty {
            if sectionKind == "running", status == "working", !isPlanning {
                if statusLabel.hasPrefix("Working ") {
                    return String(statusLabel.dropFirst("Working ".count))
                }
                if statusLabel == "Working" {
                    return ""
                }
            }
            if sectionKind == "plan-ready", statusLabel == "Plan ready" {
                return age
            }
            return statusLabel
        }
        if snoozedUntilMs > 0 { return SnoozeTimes.label(snoozedUntilMs) }
        return age
    }
}
