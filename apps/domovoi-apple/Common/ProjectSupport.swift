import App
import SwiftUI

extension SidebarView {
    /// Every project known to the sidebar, visible and hidden, deduplicated by id.
    var allProjects: [SidebarProjectView] {
        var seen: Set<String> = []
        var out: [SidebarProjectView] = []
        for project in projects where seen.insert(project.id).inserted {
            out.append(project)
        }
        for project in hiddenProjects where seen.insert(project.id).inserted {
            out.append(project)
        }
        return out
    }
}

extension String {
    /// Collapses `/Users/<name>/...` or `/home/<name>/...` to `~/...` for scannable rows.
    var shortProjectPath: String {
        for prefix in ["/Users/", "/home/"] where hasPrefix(prefix) {
            let rest = dropFirst(prefix.count)
            if let slash = rest.firstIndex(of: "/") {
                return "~" + rest[slash...]
            }
            return "~"
        }
        return self
    }
}

/// Shared search, visibility, and sorting rules for the macOS and mobile project pickers.
enum ProjectPickerFilter {
    static func items(
        visible: [SidebarProjectView],
        hidden: [SidebarProjectView],
        query: String,
        showHidden: Bool,
        includeScratch: Bool
    ) -> [SidebarProjectView] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let includeHidden = showHidden || !trimmed.isEmpty
        var seen: Set<String> = []
        var combined: [SidebarProjectView] = []
        for p in visible where seen.insert(p.id).inserted {
            combined.append(p)
        }
        if includeHidden {
            for p in hidden where seen.insert(p.id).inserted {
                combined.append(p)
            }
        }
        let filtered = combined.filter { p in
            if !includeScratch && p.isScratch { return false }
            guard !trimmed.isEmpty else { return true }
            return p.title.localizedCaseInsensitiveContains(trimmed)
                || p.workspaceRoot.localizedCaseInsensitiveContains(trimmed)
        }
        return filtered.sorted { a, b in
            if a.isScratch != b.isScratch { return !a.isScratch }
            if a.pinned != b.pinned { return a.pinned }
            if a.lastActiveMs != b.lastActiveMs { return a.lastActiveMs > b.lastActiveMs }
            return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
        }
    }
}

/// Filter buckets for Project Settings on macOS and iPhone.
enum ProjectSettingsFilter: String, CaseIterable, Identifiable {
    case all
    case visible
    case hidden
    case pinned

    var id: String { rawValue }

    var label: String {
        switch self {
        case .all: "All"
        case .visible: "Visible"
        case .hidden: "Hidden"
        case .pinned: "Pinned"
        }
    }

    func matches(_ project: ProjectSettingsView) -> Bool {
        switch self {
        case .all: true
        case .visible: !project.hidden
        case .hidden: project.hidden
        case .pinned: project.pinned
        }
    }
}

/// Sort orders for Project Settings on macOS and iPhone.
enum ProjectSettingsSort: String, CaseIterable, Identifiable {
    case recent
    case name
    case threads

    var id: String { rawValue }

    var label: String {
        switch self {
        case .recent: "Recent Activity"
        case .name: "Name"
        case .threads: "Most Threads"
        }
    }

    var symbol: String {
        switch self {
        case .recent: "clock"
        case .name: "textformat.abc"
        case .threads: "bubble.left.and.bubble.right"
        }
    }
}

struct ProjectSettingsSummary: Equatable {
    let total: Int
    let visible: Int
    let hidden: Int
    let pinned: Int

    init(_ projects: [ProjectSettingsView]) {
        total = projects.count
        hidden = projects.filter(\.hidden).count
        visible = total - hidden
        pinned = projects.filter(\.pinned).count
    }

    var text: String {
        var parts = ["\(total) \(total == 1 ? "project" : "projects")"]
        if hidden > 0 {
            parts.append("\(visible) visible")
            parts.append("\(hidden) hidden")
        }
        if pinned > 0 {
            parts.append("\(pinned) pinned")
        }
        return parts.joined(separator: " · ")
    }

    static func filter(
        _ projects: [ProjectSettingsView],
        query: String,
        filter: ProjectSettingsFilter,
        sort: ProjectSettingsSort
    ) -> [ProjectSettingsView] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = projects.filter { p in
            guard filter.matches(p) else { return false }
            guard !q.isEmpty else { return true }
            return p.title.localizedCaseInsensitiveContains(q)
                || p.workspaceRoot.localizedCaseInsensitiveContains(q)
        }
        return matches.sorted { a, b in
            if a.isScratch != b.isScratch { return !a.isScratch }
            switch sort {
            case .recent:
                if a.pinned != b.pinned { return a.pinned }
                if a.lastActiveMs != b.lastActiveMs { return a.lastActiveMs > b.lastActiveMs }
                return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
            case .name:
                return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
            case .threads:
                if a.threadCount != b.threadCount { return a.threadCount > b.threadCount }
                return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
            }
        }
    }
}

/// Compact capsule badge for project state pills (Hidden, Pinned, Scratch, Linear team).
struct ProjectStatusPill: View {
    let text: String
    var symbol: String? = nil
    var tint: Color = .secondary

    var body: some View {
        HStack(spacing: 3) {
            if let symbol {
                Image(systemName: symbol)
                    .imageScale(.small)
            }
            Text(text)
        }
        .foregroundStyle(tint)
        .badgeCapsule(tint: tint)
    }
}

/// Shared row used by both the macOS popover picker and the mobile searchable picker sheet.
struct ProjectPickerRow: View {
    let core: Core
    let project: SidebarProjectView
    let selected: Bool
    var iconSize: CGFloat = 20
    var compact: Bool = false

    var body: some View {
        HStack(spacing: compact ? Space.s : Space.m) {
            ProjectIconTile(icon: project.icon, size: iconSize, core: core)
            VStack(alignment: .leading, spacing: compact ? 1 : Space.xxs) {
                HStack(spacing: Space.xs) {
                    Text(project.title)
                        .font(compact ? .callout : .body.weight(selected ? .semibold : .regular))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if project.pinned {
                        Image(systemName: "pin.fill")
                            .font(.caption2)
                            .foregroundStyle(Tint.caution)
                    }
                    if project.hidden {
                        ProjectStatusPill(text: "Hidden", symbol: "eye.slash", tint: .secondary)
                    }
                }
                let meta = subtitle
                if !meta.isEmpty {
                    Text(meta)
                        .font(compact ? .caption2 : TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
            }
            Spacer(minLength: Space.xs)
            if selected {
                Image(systemName: "checkmark")
                    .font(compact ? .caption.weight(.semibold) : .body.weight(.semibold))
                    .foregroundStyle(.tint)
            }
        }
        .opacity(project.hidden ? 0.65 : 1)
        .contentShape(Rectangle())
    }

    private var subtitle: String {
        if project.isScratch {
            return "Threads without a project"
        }
        var parts: [String] = []
        if !project.workspaceRoot.isEmpty {
            parts.append(project.workspaceRoot.shortProjectPath)
        }
        if !compact {
            if project.threadCount > 0 {
                parts.append("\(project.threadCount) \(project.threadCount == 1 ? "thread" : "threads")")
            }
            if !project.lastActive.isEmpty {
                parts.append(project.lastActive)
            }
        }
        return parts.joined(separator: " · ")
    }
}

/// Reusable one-tap eye / eye.slash visibility button for Project Settings.
struct ProjectVisibilityButton: View {
    let title: String
    let isHidden: Bool
    let enabled: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            Image(systemName: isHidden ? "eye.slash" : "eye")
                .foregroundStyle(isHidden ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.secondary))
        }
        .disabled(!enabled)
        .accessibilityLabel(isHidden ? "Show \(title)" : "Hide \(title)")
        #if os(macOS)
        .buttonStyle(.icon)
        .help(isHidden ? "Show project in sidebar and pickers" : "Hide project from sidebar and pickers")
        #else
        .buttonStyle(.borderless)
        .frame(minWidth: Size.tap, minHeight: Size.tap)
        .contentShape(Rectangle())
        #endif
    }
}

/// Compact codebase index status dot + label for collapsed rows.
struct ProjectIndexStatusBadge: View {
    let status: String

    private var info: (label: String, tint: Color) {
        switch status {
        case "ready": ("Indexed", Tint.success)
        case "indexing": ("Indexing…", Tint.caution)
        case "failed": ("Index failed", Tint.danger)
        default: ("Not indexed", .secondary)
        }
    }

    var body: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(info.tint)
                .frame(width: 6, height: 6)
            Text(info.label)
                .foregroundStyle(status == "failed" ? Tint.danger : .secondary)
        }
        .font(TypeRole.metaSmall)
    }
}
