import App
import SwiftUI

/// Semantic visual helpers for pull request states, checks, and reviews across macOS & iOS.
enum PrVisuals {
    static func stateTitle(_ state: String, draft: Bool = false) -> String {
        if draft || state == "draft" { return "Draft" }
        switch state {
        case "open": return "Open"
        case "merged": return "Merged"
        case "closed": return "Closed"
        default: return state.isEmpty ? "PR" : state.capitalized
        }
    }

    static func stateIcon(_ state: String, draft: Bool = false) -> String {
        if draft || state == "draft" { return "doc.badge.ellipsis" }
        return PullRequestState.icon(state)
    }

    static func stateTint(_ state: String, draft: Bool = false) -> Color {
        if draft || state == "draft" { return .secondary }
        return PullRequestState.tint(state)
    }

    static func checksInfo(_ status: String) -> (label: String, icon: String, tint: Color)? {
        switch status {
        case "passing", "success": ("Passing", "checkmark.circle.fill", Tint.success)
        case "failing", "failure": ("Failing", "xmark.circle.fill", Tint.danger)
        case "pending": ("Pending", "clock.fill", Tint.caution)
        case "action-required": ("Action needed", "exclamationmark.triangle.fill", Tint.caution)
        case "cancelled": ("Cancelled", "slash.circle", .secondary)
        case "skipped", "neutral": (status.capitalized, "minus.circle", .secondary)
        default: nil
        }
    }

    static func reviewInfo(_ decision: String, requested: Bool = false) -> (label: String, icon: String, tint: Color)? {
        if requested {
            return ("Review requested", "eye.fill", Tint.question)
        }
        switch decision {
        case "approved": return ("Approved", "checkmark.seal.fill", Tint.success)
        case "changes-requested": return ("Changes requested", "exclamationmark.bubble.fill", Tint.danger)
        case "review-required": return ("Review needed", "eye", Tint.caution)
        default: return nil
        }
    }
}

/// Colored state pill for a pull request (`Open`, `Draft`, `Merged`, `Closed`).
struct PrStateBadge: View {
    let state: String
    var draft: Bool = false
    var number: UInt32? = nil

    private var tint: Color { PrVisuals.stateTint(state, draft: draft) }

    var body: some View {
        HStack(spacing: Space.xxs) {
            Image(systemName: PrVisuals.stateIcon(state, draft: draft))
            if let number, number > 0 {
                Text("#\(number)").monospacedDigit().fontWeight(.semibold)
                if !state.isEmpty || draft {
                    Text(PrVisuals.stateTitle(state, draft: draft))
                }
            } else {
                Text(PrVisuals.stateTitle(state, draft: draft))
            }
        }
        .foregroundStyle(tint)
        .badgeCapsule(tint: tint)
        .fixedSize()
    }
}

/// Compact pill summarizing CI checks (`Passing`, `Failing`, `Pending`).
struct PrChecksBadge: View {
    let status: String

    var body: some View {
        if let info = PrVisuals.checksInfo(status) {
            HStack(spacing: Space.xxs) {
                Image(systemName: info.icon)
                Text(info.label)
            }
            .foregroundStyle(info.tint)
            .badgeCapsule(tint: info.tint)
            .fixedSize()
        }
    }
}

/// Compact pill summarizing review state (`Approved`, `Changes requested`, `Review requested`).
struct PrReviewBadge: View {
    let status: String
    var requested: Bool = false

    var body: some View {
        if let info = PrVisuals.reviewInfo(status, requested: requested) {
            HStack(spacing: Space.xxs) {
                Image(systemName: info.icon)
                Text(info.label)
            }
            .foregroundStyle(info.tint)
            .badgeCapsule(tint: info.tint)
            .fixedSize()
        }
    }
}

/// Color-coded monospaced `+add −del` and optional file count.
struct PrDiffStatView: View {
    let additions: UInt32
    let deletions: UInt32
    var changedFiles: UInt32? = nil

    var body: some View {
        if additions > 0 || deletions > 0 || (changedFiles ?? 0) > 0 {
            HStack(spacing: Space.xs) {
                if additions > 0 {
                    Text("+\(additions)").foregroundStyle(Tint.diffAdd)
                }
                if deletions > 0 {
                    Text("−\(deletions)").foregroundStyle(Tint.diffDel)
                }
                if let files = changedFiles, files > 0 {
                    Text("· \(files) file\(files == 1 ? "" : "s")")
                        .foregroundStyle(.secondary)
                }
            }
            .font(TypeRole.meta.monospacedDigit())
            .fixedSize()
        }
    }
}

/// Monospaced `head → base` branch pill with optional behind-base indicator.
struct PrBranchBadge: View {
    let head: String
    let base: String
    var behindBy: UInt32 = 0

    var body: some View {
        if !head.isEmpty || !base.isEmpty {
            HStack(spacing: Space.xs) {
                Button {
                    if !head.isEmpty { Platform.copy(head) }
                } label: {
                    HStack(spacing: Space.xxs) {
                        Image(systemName: "arrow.triangle.branch")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                        Text(head.isEmpty ? base : base.isEmpty ? head : "\(head) → \(base)")
                            .font(TypeRole.monoSmall)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.xxs + 1)
                    .background(.fill.tertiary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                }
                .buttonStyle(.plain)
                .help("Copy branch name \(head)")

                if behindBy > 0 {
                    Label("\(behindBy) behind", systemImage: "arrow.down.circle")
                        .foregroundStyle(Tint.caution)
                        .badgeCapsule(tint: Tint.caution)
                        .fixedSize()
                }
            }
        }
    }
}

/// Unified, first-party top-of-thread bar showing the active PR (with status, checks,
/// review count, quick actions, and in-app inspector tap) plus any non-duplicate
/// secondary PRs and linked issues.
struct ThreadWorkBar: View {
    @ObservedObject var core: Core
    var onInspectPr: (String) -> Void
    @State private var linkingPr = false
    @State private var prReference = ""

    private var thread: ThreadChrome? { core.view.threadChrome }

    var body: some View {
        if let thread, thread.pullRequestStatus != nil || !thread.links.isEmpty {
            VStack(alignment: .leading, spacing: Space.xs) {
                if let pr = thread.pullRequestStatus {
                    primaryPrBanner(pr, canCreate: thread.canCreatePullRequest)
                }
                if !thread.links.isEmpty {
                    secondaryLinksRow(thread.links)
                }
            }
            .padding(.horizontal, Space.gutter)
            .padding(.vertical, Space.xs)
            .frame(maxWidth: Space.page, alignment: .leading)
            .frame(maxWidth: .infinity)
            .alert("Link Pull Request", isPresented: $linkingPr) {
                TextField("PR URL or #123", text: $prReference)
                Button("Link") {
                    let ref = prReference.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !ref.isEmpty { core.update(.linkPullRequest(reference: ref)) }
                    prReference = ""
                }
                Button("Cancel", role: .cancel) { prReference = "" }
            } message: {
                Text("Enter a pull request URL or number from this repository.")
            }
        }
    }

    private func primaryPrBanner(_ pr: PullRequestStatusView, canCreate: Bool) -> some View {
        let isOpen = pr.prStatusState == "open" || pr.prStatusState == "draft"
        let bannerTint: Color? = {
            if !isOpen { return nil }
            if pr.prStatusChecks == "failing" { return Tint.danger }
            if pr.prStatusUnresolvedCount > 0 || pr.prStatusReview == "changes-requested" { return Tint.caution }
            return nil
        }()

        return HStack(spacing: Space.s) {
            Button {
                if !pr.prStatusKey.isEmpty {
                    inspectOrOpen(key: pr.prStatusKey, url: pr.prStatusUrl)
                } else if let url = URL(string: pr.prStatusUrl) {
                    openExternal(url)
                }
            } label: {
                HStack(spacing: Space.s) {
                    PrStateBadge(
                        state: pr.prStatusState,
                        draft: pr.prStatusState == "draft",
                        number: pr.prStatusNumber
                    )
                    if !pr.prStatusTitle.isEmpty {
                        Text(pr.prStatusTitle)
                            .font(TypeRole.meta.weight(.semibold))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                    }
                    if let checks = pr.prStatusChecks, !checks.isEmpty {
                        PrChecksBadge(status: checks)
                    }
                    if let review = pr.prStatusReview, !review.isEmpty {
                        PrReviewBadge(status: review)
                    }
                    if pr.prStatusFollowing {
                        Image(systemName: "bell.fill")
                            .font(.caption2)
                            .foregroundStyle(Color.accentColor)
                            .help("Watching for check and review updates")
                    }
                    if pr.prStatusUnresolvedCount > 0 {
                        HStack(spacing: 2) {
                            Image(systemName: "text.bubble.fill")
                            Text("\(pr.prStatusUnresolvedCount)").monospacedDigit()
                        }
                        .foregroundStyle(Tint.caution)
                        .badgeCapsule(tint: Tint.caution)
                        .fixedSize()
                    }
                    Spacer(minLength: Space.xs)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Inspect pull request #\(pr.prStatusNumber)")

            if pr.prStatusUnresolvedCount > 0 {
                Button {
                    core.update(.handReviewCommentsToAgent)
                } label: {
                    Label("Fix Review", systemImage: "sparkles")
                        .font(TypeRole.meta.weight(.medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help("Send unresolved review comments to the agent")
            }

            Menu {
                if !pr.prStatusKey.isEmpty {
                    Button("Inspect Pull Request", systemImage: "sidebar.right") {
                        onInspectPr(pr.prStatusKey)
                    }
                }
                if pr.prStatusUnresolvedCount > 0 {
                    Button("Send Review to Agent", systemImage: "sparkles") {
                        core.update(.handReviewCommentsToAgent)
                    }
                }
                if isOpen {
                    Divider()
                    if pr.prStatusFollowing {
                        Button("Stop Watching", systemImage: "bell.slash") {
                            core.update(.watchPullRequest(key: pr.prStatusKey, until: ""))
                        }
                    } else {
                        Button("Watch Until Checks Finish", systemImage: "bell") {
                            core.update(.watchPullRequest(key: pr.prStatusKey, until: "checks"))
                        }
                        Button("Watch Until Merged", systemImage: "bell.badge") {
                            core.update(.watchPullRequest(key: pr.prStatusKey, until: "merged"))
                        }
                    }
                }
                Divider()
                if !pr.prStatusUrl.isEmpty, let url = URL(string: pr.prStatusUrl) {
                    Link(destination: url) {
                        Label(providerLinkTitle(url), systemImage: "arrow.up.right.square")
                    }
                    Button("Copy Link", systemImage: "doc.on.doc") {
                        Platform.copy(pr.prStatusUrl)
                    }
                }
                if canCreate {
                    Button("Create Pull Request…", systemImage: "plus.circle") {
                        core.update(.preparePullRequest)
                    }
                }
                Button("Link Another Pull Request…", systemImage: "link.badge.plus") {
                    linkingPr = true
                }
                Divider()
                Button("Unlink from Thread", systemImage: "link.badge.minus", role: .destructive) {
                    core.update(.unlinkPullRequest(key: pr.prStatusKey))
                }
            } label: {
                Image(systemName: "ellipsis.circle")
                    .iconGlyph()
                    .foregroundStyle(.secondary)
            }
            .iconMenu()
            .fixedSize()
            .accessibilityLabel("Pull request actions")
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface(Radius.chip + 4, tint: bannerTint)
    }

    private func secondaryLinksRow(_ links: [WorkLinkView]) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.xs) {
                ForEach(links, id: \.url) { link in
                    if link.kind == "pull_request", !link.prKey.isEmpty {
                        Button {
                            inspectOrOpen(key: link.prKey, url: link.url)
                        } label: {
                            secondaryChip(link)
                        }
                        .buttonStyle(.plain)
                        .help("Inspect \(link.label) in Domovoi")
                    } else if let url = URL(string: link.url) {
                        Link(destination: url) { secondaryChip(link) }
                            .buttonStyle(.plain)
                            .help(link.kind == "pull_request" ? "Open pull request in browser" : "Open issue in browser")
                    }
                }
            }
        }
    }

    private func secondaryChip(_ link: WorkLinkView) -> some View {
        let isPr = link.kind == "pull_request"
        let tint: Color = isPr ? PrVisuals.stateTint(link.state) : .secondary
        return HStack(spacing: Space.xs) {
            Image(systemName: isPr ? PrVisuals.stateIcon(link.state) : "smallcircle.filled.circle")
                .font(.caption2)
                .foregroundStyle(tint)
            Text(link.label)
                .font(TypeRole.meta.weight(.semibold))
                .foregroundStyle(.primary)
            if !link.title.isEmpty {
                Text(link.title)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            if !link.state.isEmpty {
                Text(PrVisuals.stateTitle(link.state))
                    .foregroundStyle(tint)
                    .badgeCapsule(tint: tint)
            }
        }
        .padding(.horizontal, Space.s)
        .padding(.vertical, Space.xs)
        .background(.fill.quaternary, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.5))
        .accessibilityElement(children: .combine)
    }

    /// Inspect in Domovoi where the session offers its PR tab; elsewhere
    /// the host page is still one click away.
    private func inspectOrOpen(key: String, url: String) {
        if core.view.panelChrome.pullRequestTab != .absent {
            onInspectPr(key)
        } else if let url = URL(string: url) {
            openExternal(url)
        }
    }

    private func openExternal(_ url: URL) {
        #if os(macOS)
        NSWorkspace.shared.open(url)
        #else
        UIApplication.shared.open(url)
        #endif
    }
}

/// Polished Create Pull Request modal sheet shared across macOS and iOS.
struct CreatePullRequestSheetHost: View {
    @ObservedObject var core: Core
    var onInspectPr: ((String) -> Void)? = nil

    var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .sheet(isPresented: Binding(
                get: { core.view.threadChrome?.pullRequestSheet != nil },
                set: { if !$0 { core.update(.closePullRequestSheet) } }
            )) {
                if let sheet = core.view.threadChrome?.pullRequestSheet {
                    CreatePullRequestSheetContent(core: core, sheet: sheet)
                }
            }
    }
}

private struct CreatePullRequestSheetContent: View {
    @ObservedObject var core: Core
    let sheet: PullRequestSheetView

    private var hasSelectedFiles: Bool {
        sheet.prSheetFiles.contains(where: \.prFileSelected)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.s) {
                Image(systemName: "arrow.triangle.pull")
                    .foregroundStyle(Color.accentColor)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Create Pull Request")
                        .font(.headline)
                    if let repo = sheet.prSheetRepository, !repo.isEmpty {
                        Text(repo)
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if let branch = sheet.prSheetBranch, !branch.isEmpty {
                    PrBranchBadge(head: branch, base: sheet.prSheetBase)
                }
            }
            .padding(Space.l)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: Space.m) {
                    if let notice = sheet.prSheetNotice, !notice.isEmpty {
                        HStack(alignment: .top, spacing: Space.s) {
                            Image(systemName: "info.circle.fill")
                                .foregroundStyle(Tint.caution)
                            Text(notice)
                                .font(TypeRole.meta)
                                .foregroundStyle(.primary)
                        }
                        .padding(Space.m)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .cardSurface(Radius.chip + 2, tint: Tint.caution)
                    }

                    if let value = sheet.prSheetExistingUrl, let url = URL(string: value) {
                        VStack(alignment: .leading, spacing: Space.s) {
                            Label("A pull request already exists for this branch.", systemImage: "checkmark.circle.fill")
                                .font(.callout.weight(.medium))
                                .foregroundStyle(Tint.success)
                            Link(destination: url) {
                                Label(providerLinkTitle(url), systemImage: "arrow.up.right.square")
                            }
                            .buttonStyle(.borderedProminent)
                        }
                        .padding(Space.m)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .cardSurface(Radius.card, tint: Tint.success)
                    } else {
                        VStack(alignment: .leading, spacing: Space.s) {
                            HStack {
                                Text("Details").font(TypeRole.sectionHeader)
                                Spacer()
                                if sheet.prSheetTicket != nil || sheet.prSheetLinkedTicket != nil {
                                    Button {
                                        core.update(.generatePullRequestDraft)
                                    } label: {
                                        Label(
                                            sheet.prSheetGenerating ? "Generating…" : "Generate with AI",
                                            systemImage: "sparkles"
                                        )
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                    .disabled(!sheet.prSheetCanGenerate)
                                }
                            }

                            TextField("Pull request title", text: field("title", \.prSheetTitle))
                                .textFieldStyle(.roundedBorder)

                            TextEditor(text: field("body", \.prSheetBody))
                                .font(.callout)
                                .accessibilityLabel("Description")
                                .frame(minHeight: 120)
                                .padding(Space.xs)
                                .background(.background, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                                        .strokeBorder(Color.primary.opacity(0.14), lineWidth: 1)
                                )
                        }

                        VStack(alignment: .leading, spacing: Space.s) {
                            Text("Options").font(TypeRole.sectionHeader)
                            VStack(alignment: .leading, spacing: Space.s) {
                                if !sheet.prSheetBases.isEmpty {
                                    HStack {
                                        Text("Base branch").font(.callout)
                                        Spacer()
                                        Picker("Base branch", selection: field("base", \.prSheetBase)) {
                                            ForEach(sheet.prSheetBases, id: \.self) { Text($0).tag($0) }
                                        }
                                        .labelsHidden()
                                    }
                                }
                                if sheet.prSheetTemplates.count > 1 {
                                    HStack {
                                        Text("PR template").font(.callout)
                                        Spacer()
                                        Picker("PR template", selection: Binding(
                                            get: { core.view.threadChrome?.pullRequestSheet?.prSheetTemplate ?? "" },
                                            set: { core.update(.setPullRequestSheetField(field: "template", value: $0)) }
                                        )) {
                                            if sheet.prSheetTemplate == nil { Text("Choose a template").tag("") }
                                            ForEach(sheet.prSheetTemplates, id: \.self) { Text($0).tag($0) }
                                        }
                                        .labelsHidden()
                                    }
                                }
                                if let ticket = sheet.prSheetLinkedTicket {
                                    HStack {
                                        Text("Linked issue").font(.callout)
                                        Spacer()
                                        Text(ticket).badgeCapsule(tint: .accentColor)
                                    }
                                } else if sheet.prSheetTicket != nil {
                                    TextField("Ticket reference (optional)", text: Binding(
                                        get: { core.view.threadChrome?.pullRequestSheet?.prSheetTicket ?? "" },
                                        set: { core.update(.setPullRequestSheetField(field: "ticket", value: $0)) }
                                    ))
                                    .textFieldStyle(.roundedBorder)
                                }
                                if sheet.prSheetSupportsDraft {
                                    Toggle("Create as Draft Pull Request", isOn: Binding(
                                        get: { core.view.threadChrome?.pullRequestSheet?.prSheetDraft ?? false },
                                        set: { core.update(.setPullRequestSheetField(field: "draft", value: $0 ? "true" : "false")) }
                                    ))
                                }
                            }
                            .padding(Space.m)
                            .cardSurface(Radius.chip + 2)
                        }

                        if !sheet.prSheetFiles.isEmpty {
                            VStack(alignment: .leading, spacing: Space.s) {
                                HStack {
                                    Text("Uncommitted Files (\(sheet.prSheetFiles.filter(\.prFileSelected).count)/\(sheet.prSheetFiles.count))")
                                        .font(TypeRole.sectionHeader)
                                    Spacer()
                                }
                                VStack(alignment: .leading, spacing: Space.xs) {
                                    ForEach(sheet.prSheetFiles, id: \.prFilePath) { file in
                                        Toggle(isOn: Binding(
                                            get: { file.prFileSelected },
                                            set: { _ in core.update(.togglePullRequestFile(path: file.prFilePath)) }
                                        )) {
                                            Text(file.prFilePath)
                                                .font(TypeRole.monoSmall)
                                                .lineLimit(1)
                                                .truncationMode(.head)
                                        }
                                    }
                                }
                                .padding(Space.m)
                                .cardSurface(Radius.chip + 2)
                            }
                        }
                    }
                }
                .padding(Space.l)
            }

            Divider()

            HStack(spacing: Space.s) {
                Button("Close") { core.update(.closePullRequestSheet) }
                    .keyboardShortcut(.cancelAction)
                Spacer()
                if let step = sheet.prSheetProgress, !step.isEmpty {
                    Text(step)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                if sheet.prSheetLoading {
                    ProgressView().controlSize(.small)
                }
                if sheet.prSheetExistingUrl == nil {
                    Button(hasSelectedFiles ? "Commit, Push & Create PR" : "Create Pull Request") {
                        core.update(.createPullRequest)
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(!sheet.prSheetCanCreate)
                }
            }
            .padding(Space.l)
        }
        #if os(macOS)
        .frame(minWidth: 580, idealWidth: 620, minHeight: 460, idealHeight: 540)
        #endif
    }

    private func field(_ field: String, _ key: KeyPath<PullRequestSheetView, String>) -> Binding<String> {
        Binding(
            get: { core.view.threadChrome?.pullRequestSheet?[keyPath: key] ?? "" },
            set: { core.update(.setPullRequestSheetField(field: field, value: $0)) }
        )
    }
}
