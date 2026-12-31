import App
import SwiftUI

/// Item describing a file list opened in `WideDiffSheet`.
struct WideDiffItem: Identifiable, Hashable {
    let path: String
    let oldPath: String?
    let change: DiffChangeKind?
    let additions: UInt32
    let deletions: UInt32
    var id: String { path }
}

/// Full-height wide diff inspector sheet with searchable file sidebar,
/// Unified / Split mode switch, line wrap (`⌥Z`), Find (`⌘F`), hunk jumping,
/// image comparison modes (`Side by Side` / `Swipe` / `Onion Skin`), and
/// `Ask About This Line` integration.
struct WideDiffSheet: View {
    let title: String
    let items: [WideDiffItem]
    @State var selectedPath: String
    let resolveFile: (String) -> (file: DiffFileView?, loading: Bool, error: String?, truncated: Bool)
    let onEnsureLoaded: (String) -> Void
    var canExpandContext: Bool = false
    var isContextExpanded: (String) -> Bool = { _ in false }
    var onExpandContext: ((String) -> Void)? = nil
    var onOpenInFiles: ((String) -> Void)? = nil
    var onFetchLfs: ((String) -> Void)? = nil
    var onAskLine: ((String, DiffLineView) -> Void)? = nil
    var onAskSelection: ((String, String, DiffLineView?) -> Void)? = nil
    @Environment(\.dismiss) private var dismiss

    @AppStorage("diffSplit") private var split = false
    @AppStorage("diffWraps") private var wraps = false
    @State private var sidebarVisible = true
    @State private var filter = ""
    @State private var findTrigger = 0
    @State private var jumpHunkTrigger: (id: Int, delta: Int) = (0, 0)
    @State private var showAllLines = false

    private var filteredItems: [WideDiffItem] {
        let needle = filter.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !needle.isEmpty else { return items }
        return items.filter {
            $0.path.lowercased().contains(needle) || ($0.oldPath?.lowercased().contains(needle) ?? false)
        }
    }

    private var currentItem: WideDiffItem? {
        items.first { $0.path == selectedPath } ?? filteredItems.first ?? items.first
    }

    var body: some View {
        NavigationSplitView(columnVisibility: .constant(sidebarVisible ? .all : .detailOnly)) {
            sidebar
                .navigationSplitViewColumnWidth(min: 200, ideal: 250, max: 360)
        } detail: {
            detail
        }
        .frame(minWidth: 880, idealWidth: 1120, minHeight: 600, idealHeight: 760)
        .onAppear {
            if let path = currentItem?.path {
                selectedPath = path
                onEnsureLoaded(path)
            }
        }
        .onChange(of: selectedPath) { _, next in
            showAllLines = false
            onEnsureLoaded(next)
        }
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.xs) {
                Text(title)
                    .font(TypeRole.sectionHeader)
                    .lineLimit(1)
                Spacer()
                Text("\(items.count)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
            TextField("Filter files…", text: $filter)
                .textFieldStyle(.roundedBorder)
                .padding(.horizontal, Space.s)
                .padding(.bottom, Space.s)
            Divider()
            List(selection: $selectedPath) {
                ForEach(filteredItems) { item in
                    let name = (item.path as NSString).lastPathComponent
                    let folder = (item.path as NSString).deletingLastPathComponent
                    HStack(spacing: Space.xs) {
                        if let change = item.change {
                            DiffStatusBadge(change: change)
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            Text(name).font(.callout).lineLimit(1).truncationMode(.middle)
                            if !folder.isEmpty {
                                Text(folder).font(.caption2).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                            }
                        }
                        Spacer(minLength: 4)
                        if item.additions > 0 {
                            Text("+\(item.additions)").font(.caption2.monospacedDigit()).foregroundStyle(Tint.success)
                        }
                        if item.deletions > 0 {
                            Text("−\(item.deletions)").font(.caption2.monospacedDigit()).foregroundStyle(Tint.danger)
                        }
                    }
                    .tag(item.path)
                    .help(item.oldPath.map { "\($0) → \(item.path)" } ?? item.path)
                }
            }
            .listStyle(.sidebar)
        }
    }

    @ViewBuilder
    private var detail: some View {
        if let item = currentItem {
            let resolved = resolveFile(item.path)
            VStack(spacing: 0) {
                toolbar(item: item, file: resolved.file)
                Divider()
                if resolved.loading && resolved.file == nil {
                    ProgressView("Loading diff…")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if let error = resolved.error, resolved.file == nil {
                    ContentUnavailableView("Couldn't load diff", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if let file = resolved.file {
                    diffBody(item: item, file: file, truncated: resolved.truncated)
                } else {
                    ContentUnavailableView("No changes", systemImage: "doc.text")
                }
            }
        } else {
            ContentUnavailableView("No file selected", systemImage: "doc.text")
        }
    }

    private func toolbar(item: WideDiffItem, file: DiffFileView?) -> some View {
        let name = (item.path as NSString).lastPathComponent
        let folder = (item.path as NSString).deletingLastPathComponent
        let hasText = file.map { !$0.hunks.isEmpty } ?? false
        let showContextExpand = canExpandContext && onExpandContext != nil && !isContextExpanded(item.path) && hasText

        return HStack(spacing: Space.s) {
            Button {
                sidebarVisible.toggle()
            } label: {
                Image(systemName: "sidebar.leading")
            }
            .buttonStyle(.icon)
            .help("Toggle file list")

            if let change = file?.change ?? item.change {
                DiffStatusBadge(change: change)
            }
            Text(name)
                .font(.callout.weight(.semibold))
                .lineLimit(1)
                .help(item.path)
            if !folder.isEmpty {
                Text(folder)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.head)
            }
            Spacer(minLength: Space.s)
            if item.additions > 0 || item.deletions > 0 {
                Text("+\(item.additions)").font(.caption.monospacedDigit()).foregroundStyle(Tint.success)
                Text("−\(item.deletions)").font(.caption.monospacedDigit()).foregroundStyle(Tint.danger)
            }
            if hasText {
                Picker("Layout", selection: $split) {
                    Text("Unified").tag(false)
                    Text("Split").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.small)
                .fixedSize()

                Button {
                    wraps.toggle()
                } label: {
                    Image(systemName: "arrow.turn.down.left")
                        .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                }
                .buttonStyle(.icon)
                .keyboardShortcut("z", modifiers: .option)
                .help(wraps ? "Disable wrap (⌥Z)" : "Wrap lines (⌥Z)")

                Button {
                    jumpHunkTrigger = (jumpHunkTrigger.id + 1, -1)
                } label: {
                    Image(systemName: "chevron.up")
                }
                .buttonStyle(.icon)
                .help("Previous hunk")

                Button {
                    jumpHunkTrigger = (jumpHunkTrigger.id + 1, 1)
                } label: {
                    Image(systemName: "chevron.down")
                }
                .buttonStyle(.icon)
                .help("Next hunk")

                Button {
                    findTrigger &+= 1
                } label: {
                    Image(systemName: "magnifyingglass")
                }
                .buttonStyle(.icon)
                .keyboardShortcut("f", modifiers: .command)
                .help("Find in diff (⌘F)")
            }
            if showContextExpand {
                Button("Full Context") {
                    onExpandContext?(item.path)
                }
                .controlSize(.small)
            }
            if let onOpenInFiles {
                Button {
                    dismiss()
                    onOpenInFiles(item.path)
                } label: {
                    Image(systemName: "doc.text")
                }
                .buttonStyle(.icon)
                .help("Open in Files")
            }
            Button("Done") { dismiss() }
                .keyboardShortcut(.cancelAction)
                .controlSize(.small)
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
    }

    @ViewBuilder
    private func diffBody(item: WideDiffItem, file: DiffFileView, truncated: Bool) -> some View {
        let hasText = !file.hunks.isEmpty
        let hasImages = file.images != nil
        VStack(spacing: 0) {
            if truncated {
                HStack(spacing: Space.xs) {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Tint.caution)
                    Text("Only part of this file's diff fit; the rest is omitted.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.xs)
                .background(Tint.caution.opacity(0.08))
                Divider()
            }
            if hasImages, let images = file.images {
                if hasText {
                    VSplitView {
                        ScrollView {
                            DiffImagePreview(
                                path: item.path,
                                change: file.change,
                                images: images,
                                showCompareModes: true,
                                maxImageHeight: 320,
                                onFetchLfs: onFetchLfs.map { cb in { cb(item.path) } },
                                onOpenInFiles: onOpenInFiles.map { cb in { dismiss(); cb(item.path) } }
                            )
                        }
                        .frame(minHeight: 160, idealHeight: 280)
                        textDiffView(item: item, file: file, maxHeight: nil)
                            .frame(minHeight: 220, maxHeight: .infinity)
                    }
                } else {
                    ScrollView {
                        DiffImagePreview(
                            path: item.path,
                            change: file.change,
                            images: images,
                            showCompareModes: true,
                            maxImageHeight: 560,
                            onFetchLfs: onFetchLfs.map { cb in { cb(item.path) } },
                            onOpenInFiles: onOpenInFiles.map { cb in { dismiss(); cb(item.path) } }
                        )
                    }
                }
            } else if hasText {
                textDiffView(item: item, file: file, maxHeight: nil)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ContentUnavailableView(
                    file.change == .binary ? "Binary file" : "No text changes",
                    systemImage: file.change == .binary ? "doc" : "doc.text",
                    description: Text(file.change == .binary ? "There is no text or image preview for this file." : "Only metadata or mode changed.")
                )
            }
        }
    }

    @ViewBuilder
    private func textDiffView(item: WideDiffItem, file: DiffFileView, maxHeight: CGFloat?) -> some View {
        let lineCount = file.hunks.reduce(0) { $0 + $1.lines.count + ($1.header.isEmpty ? 0 : 1) }
        VStack(spacing: 0) {
            if !showAllLines && lineCount > DiffDocumentBuilder.defaultDisplayLimit {
                HStack(spacing: Space.s) {
                    Image(systemName: "info.circle").foregroundStyle(.secondary)
                    Text("Showing the first \(DiffDocumentBuilder.defaultDisplayLimit) of \(lineCount) lines.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Show All Lines") { showAllLines = true }
                        .controlSize(.small)
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.xs)
                .background(Color.accentColor.opacity(0.08))
                Divider()
            }
            if split {
                NativeSplitDiffView(
                    file: file,
                    wraps: wraps,
                    findTrigger: findTrigger,
                    jumpHunkTrigger: jumpHunkTrigger,
                    showAllLines: showAllLines,
                    onAskLine: onAskLine.map { cb in { line in dismiss(); cb(item.path, line) } },
                    onAskSelection: onAskSelection.map { cb in { text, line in dismiss(); cb(item.path, text, line) } },
                    onExpandContext: onExpandContext.map { cb in { cb(item.path) } },
                    canExpandContext: canExpandContext && !isContextExpanded(item.path)
                )
            } else {
                NativeDiffView(
                    file: file,
                    maxHeight: maxHeight,
                    wraps: wraps,
                    compactSingleGutter: false,
                    showStickyHunk: true,
                    findTrigger: findTrigger,
                    jumpHunkTrigger: jumpHunkTrigger,
                    showAllLines: showAllLines,
                    onAskLine: onAskLine.map { cb in { line in dismiss(); cb(item.path, line) } },
                    onAskSelection: onAskSelection.map { cb in { text, line in dismiss(); cb(item.path, text, line) } },
                    onExpandContext: onExpandContext.map { cb in { cb(item.path) } },
                    canExpandContext: canExpandContext && !isContextExpanded(item.path)
                )
            }
        }
    }
}

/// Compact change-kind badge matching `gitrs-mac`'s `StatusBadge`.
struct DiffStatusBadge: View {
    let change: DiffChangeKind

    private var meta: (letter: String, tint: Color, label: String) {
        switch change {
        case .added: ("A", Tint.success, "Added")
        case .deleted: ("D", Tint.danger, "Deleted")
        case .renamed: ("R", .accentColor, "Renamed")
        case .binary: ("B", .secondary, "Binary")
        case .modified: ("M", Tint.caution, "Modified")
        }
    }

    var body: some View {
        let info = meta
        Text(info.letter)
            .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
            .foregroundStyle(info.tint)
            .frame(width: 16, height: 16)
            .background(info.tint.opacity(0.18), in: RoundedRectangle(cornerRadius: 3, style: .continuous))
            .help(info.label)
            .accessibilityLabel(info.label)
    }
}
