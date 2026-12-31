import SwiftUI

/// Compact side-by-side quick-navigation strip at the top of the thread list.
/// Replaces the tall stacked "Project Work" section on macOS/iPad (~56 pt saved)
/// and houses Issues, PRs, and Command Palette on iPhone so the top navigation bar
/// stays uncluttered and keeps the server title visible.
struct SidebarQuickNavStrip: View {
    let activeRoute: String?
    let openIssues: () -> Void
    let openPullRequests: () -> Void
    var openPalette: (() -> Void)? = nil
    var openTerminals: (() -> Void)? = nil
    var openBots: (() -> Void)? = nil

    var body: some View {
        HStack(spacing: Space.tight) {
            if let openTerminals {
                stripButton(
                    title: "Terminals",
                    shortTitle: "Shells",
                    icon: "terminal",
                    active: activeRoute == "host-terminals",
                    action: openTerminals
                )
            }
            if let openBots {
                stripButton(
                    title: "Bots",
                    shortTitle: "Bots",
                    icon: "person.2",
                    active: activeRoute == "bots",
                    action: openBots
                )
            }
            stripButton(
                title: "Issues",
                shortTitle: "Issues",
                icon: "number",
                active: activeRoute == "issues",
                action: openIssues
            )
            stripButton(
                title: openPalette == nil ? "Pull Requests" : "PRs",
                shortTitle: "PRs",
                icon: "arrow.triangle.pull",
                active: activeRoute == "pull-requests",
                action: openPullRequests
            )
            if let openPalette {
                stripButton(
                    title: "Palette",
                    shortTitle: "Palette",
                    icon: "command",
                    active: false,
                    action: openPalette
                )
            }
        }
    }

    private func stripButton(
        title: String,
        shortTitle: String,
        icon: String,
        active: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            ViewThatFits(in: .horizontal) {
                chipLabel(title, icon: icon, active: active)
                chipLabel(shortTitle, icon: icon, active: active)
                Image(systemName: icon)
            }
            .font(chipFont)
            .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
            .frame(maxWidth: .infinity)
            .padding(.horizontal, chipHorizontalPadding)
            .padding(.vertical, chipVerticalPadding)
            .background {
                RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                    .fill(active ? AnyShapeStyle(Color.accentColor.opacity(0.16)) : AnyShapeStyle(.fill.quaternary))
            }
            .overlay {
                RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                    .strokeBorder(active ? Color.accentColor.opacity(0.35) : Color.primary.opacity(0.06), lineWidth: 0.5)
            }
            .hoverHighlight(Radius.chip, active: active)
            .contentShape(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        }
        .buttonStyle(.plain)
        .help(title)
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? [.isSelected] : [])
    }

    private func chipLabel(_ text: String, icon: String, active: Bool) -> some View {
        HStack(spacing: Space.xs) {
            Image(systemName: icon)
                .font(.caption.weight(.medium))
                .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            Text(text)
                .lineLimit(1)
        }
        .fixedSize()
    }

    private var chipFont: Font {
        #if os(macOS)
        .caption.weight(.medium)
        #else
        .footnote.weight(.medium)
        #endif
    }

    private var chipHorizontalPadding: CGFloat {
        #if os(macOS)
        Space.tight
        #else
        Space.s
        #endif
    }

    private var chipVerticalPadding: CGFloat {
        #if os(macOS)
        Space.tight
        #else
        Space.s
        #endif
    }
}
