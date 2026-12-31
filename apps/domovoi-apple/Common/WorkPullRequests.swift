import App
import SwiftUI

struct PullRequestBrowser: View {
    @ObservedObject var core: Core
    var openThread: (String) -> Void = { _ in }
    var openComposer: () -> Void = {}
    var initialKey: String? = nil
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var showingDetail = false
    @State private var restored = false
    @State private var integrations = false
    @State private var query = ""
    @State private var drafts: [String: [String: String]] = [:]

    private var page: PullRequestsView { core.view.pullRequests }

    private var hasExtraFilters: Bool {
        !page.checksFilter.isEmpty || !page.reviewFilter.isEmpty || !page.draftFilter.isEmpty
    }

    var body: some View {
        Group {
            if sizeClass == .compact {
                results.navigationDestination(isPresented: $showingDetail) { detail }
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 0) {
                        results.frame(minWidth: 300, idealWidth: 350, maxWidth: 430)
                        Divider()
                        detail.frame(minWidth: 360, maxWidth: .infinity)
                    }
                    if showingDetail {
                        VStack(alignment: .leading, spacing: 0) {
                            Button("Back to Pull Requests", systemImage: "chevron.left") { showingDetail = false }
                                .padding(Space.s)
                            Divider()
                            detail
                        }
                    } else { results }
                }
            }
        }
        .navigationTitle("Pull Requests")
        .toolbar {
            Button("Integrations", systemImage: "link") { integrations = true }
            Button("Refresh", systemImage: "arrow.clockwise") { core.update(.loadPullRequests) }.disabled(page.loading)
        }
        .sheet(isPresented: $integrations) {
            NavigationStack {
                ProjectIntegrationPanel(core: core, initialProject: page.projectId)
                    .toolbar { Button("Done") { integrations = false } }
            }
            #if os(macOS)
            .frame(minWidth: 460, minHeight: 320)
            #endif
        }
        .onAppear {
            query = page.query
            // Once: going back from the detail appears again with the pull
            // request still selected, and `true` with nothing pushed would
            // leave later taps doing nothing.
            if !restored {
                restored = true
                showingDetail = page.selected != nil
                if let initialKey {
                    core.update(.selectPullRequest(key: initialKey))
                    showingDetail = true
                }
            }
            if page.items.isEmpty, !page.loading, page.notice == nil, page.error == nil, page.projectErrors.isEmpty {
                core.update(.loadPullRequests)
            }
        }
        .onChange(of: page.query) { _, value in query = value }
        .onChange(of: page.selected?.key) { _, key in showingDetail = key != nil }
        .onChange(of: core.view.composer.prWorktree) { _, value in
            if !value.isEmpty { openComposer() }
        }
    }

    private var results: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: Space.s) {
                HStack(spacing: Space.s) {
                    Picker("Project", selection: Binding(get: { page.projectId ?? "" }, set: { filter(project: $0) })) {
                        Text("All Projects").tag("")
                        ForEach(core.view.sidebar.projects, id: \.id) { Text($0.title).tag($0.id) }
                    }
                    .labelsHidden()
                    Spacer(minLength: 0)
                    Picker("State", selection: Binding(get: { page.stateFilter }, set: { filter(state: $0) })) {
                        Text("Open").tag("open")
                        Text("Merged").tag("merged")
                        Text("Closed").tag("closed")
                        Text("All").tag("all")
                    }
                    .labelsHidden()
                    .fixedSize()
                }
                TextField("Search pull requests…", text: $query)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { filter(query: query) }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.xs) {
                        filterMenu(
                            title: involvementLabel(page.involvement),
                            active: !page.involvement.isEmpty
                        ) {
                            Button("Everyone") { filter(involvement: "") }
                            Button("Review Requested") { filter(involvement: "reviewing") }
                            Button("My PRs") { filter(involvement: "authored") }
                        }
                        filterMenu(
                            title: checksFilterLabel(page.checksFilter),
                            active: !page.checksFilter.isEmpty
                        ) {
                            Button("Any checks") { filter(checks: "") }
                            Button("Passing") { filter(checks: "passing") }
                            Button("Failing") { filter(checks: "failing") }
                            Button("Pending") { filter(checks: "pending") }
                        }
                        filterMenu(
                            title: reviewFilterLabel(page.reviewFilter),
                            active: !page.reviewFilter.isEmpty
                        ) {
                            Button("Any review") { filter(review: "") }
                            Button("Approved") { filter(review: "approved") }
                            Button("Changes Requested") { filter(review: "changes-requested") }
                            Button("Review Required") { filter(review: "review-required") }
                        }
                        filterMenu(
                            title: draftFilterLabel(page.draftFilter),
                            active: !page.draftFilter.isEmpty
                        ) {
                            Button("Drafts & Ready") { filter(draft: "") }
                            Button("Hide Drafts") { filter(draft: "hide") }
                            Button("Drafts Only") { filter(draft: "only") }
                        }
                        if hasExtraFilters || !page.involvement.isEmpty || !page.query.isEmpty {
                            Button("Clear") {
                                query = ""
                                filter(query: "", involvement: "", checks: "", review: "", draft: "")
                            }
                            .buttonStyle(.borderless)
                            .font(TypeRole.meta)
                        }
                    }
                }
            }
            .padding(Space.m)
            Divider()
            List(selection: Binding(get: { page.selected?.key }, set: { key in
                if let key, page.selected?.key != key { select(key) }
            })) {
                if page.loading && page.items.isEmpty {
                    LoadingRow("Loading pull requests…")
                }
                if let error = page.error {
                    VStack(alignment: .leading, spacing: Space.xs) {
                        ErrorRow(error)
                        Button("Retry") { core.update(.loadPullRequests) }.controlSize(.small)
                    }
                }
                if let notice = page.notice {
                    Text(notice).font(TypeRole.meta).foregroundStyle(.secondary)
                }
                ForEach(Array(page.projectErrors.enumerated()), id: \.offset) { _, error in
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .font(.caption)
                        .foregroundStyle(Tint.caution)
                }
                if page.truncated {
                    Text("Only part of the list is shown. Narrow your search or choose a project.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if page.items.isEmpty, !page.loading, page.error == nil, page.notice == nil, page.projectErrors.isEmpty {
                    ContentUnavailableView(
                        "No Pull Requests",
                        systemImage: "arrow.triangle.pull",
                        description: Text("No pull requests match the current filters.")
                    )
                }
                ForEach(page.items, id: \.key) { pr in
                    Button {
                        select(pr.key)
                    } label: {
                        PullRequestListRow(pr: pr)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .tag(pr.key)
                    .listRowBackground(page.selected?.key == pr.key ? Color.accentColor.opacity(0.14) : nil)
                    .accessibilityAddTraits(page.selected?.key == pr.key ? [.isSelected] : [])
                }
            }
            #if os(iOS)
            .refreshable { await core.refresh(.loadPullRequests) { core.view.pullRequests.loading } }
            #endif
        }
    }

    private func filterMenu<Content: View>(title: String, active: Bool, @ViewBuilder content: () -> Content) -> some View {
        Menu {
            content()
        } label: {
            HStack(spacing: Space.xxs) {
                Text(title).lineLimit(1)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
            }
            .font(TypeRole.meta.weight(active ? .semibold : .regular))
            .foregroundStyle(active ? Color.accentColor : .secondary)
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xs)
            .background(active ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.06), in: Capsule())
        }
        .menuStyle(.borderlessButton)
        .fixedSize()
    }

    @ViewBuilder private var detail: some View {
        if let pr = page.selected {
            WorkPullRequestDetail(
                core: core,
                pr: pr,
                busy: page.busy,
                openThread: openThread,
                drafts: Binding(get: { drafts[pr.key] ?? [:] }, set: { drafts[pr.key] = $0 })
            )
            .id(pr.key)
        } else if !page.items.isEmpty {
            ContentUnavailableView(
                "Select a Pull Request",
                systemImage: "arrow.triangle.pull",
                description: Text("Inspect checks, diffs, review threads, guides, and AI reviews.")
            )
        } else {
            Color.clear
        }
    }

    private func select(_ key: String) {
        core.update(.selectPullRequest(key: key))
        showingDetail = true
    }

    private func filter(
        project: String? = nil,
        state: String? = nil,
        query: String? = nil,
        involvement: String? = nil,
        checks: String? = nil,
        review: String? = nil,
        draft: String? = nil
    ) {
        core.update(.filterPullRequests(
            projectId: project ?? page.projectId ?? "",
            state: state ?? page.stateFilter,
            query: query ?? page.query,
            involvement: involvement ?? page.involvement,
            checks: checks ?? page.checksFilter,
            review: review ?? page.reviewFilter,
            draft: draft ?? page.draftFilter
        ))
    }

    private func involvementLabel(_ v: String) -> String {
        switch v {
        case "reviewing": "Review Requested"
        case "authored": "My PRs"
        default: "Everyone"
        }
    }

    private func checksFilterLabel(_ v: String) -> String {
        v.isEmpty ? "Checks" : "Checks: \(v.capitalized)"
    }

    private func reviewFilterLabel(_ v: String) -> String {
        switch v {
        case "approved": "Approved"
        case "changes-requested": "Changes Requested"
        case "review-required": "Review Needed"
        default: "Review"
        }
    }

    private func draftFilterLabel(_ v: String) -> String {
        switch v {
        case "hide": "Ready Only"
        case "only": "Drafts Only"
        default: "Draft"
        }
    }
}

private struct PullRequestListRow: View {
    let pr: PullRequestRowView

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(alignment: .firstTextBaseline, spacing: Space.xs) {
                PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                Text(pr.title)
                    .font(.callout.weight(.semibold))
                    .lineLimit(2)
            }
            HStack(spacing: Space.xs) {
                Text(pr.repository).lineLimit(1)
                if !pr.author.isEmpty { Text("· @\(pr.author)") }
                if !pr.age.isEmpty { Text("· \(pr.age)") }
                Spacer(minLength: 0)
                PrDiffStatView(additions: pr.additions, deletions: pr.deletions)
            }
            .font(TypeRole.metaSmall)
            .foregroundStyle(.secondary)
            if !pr.head.isEmpty || !pr.checks.isEmpty || !pr.reviewStatus.isEmpty || pr.reviewRequested {
                HStack(spacing: Space.xs) {
                    if !pr.head.isEmpty {
                        Text("\(pr.head) → \(pr.base)")
                            .font(TypeRole.monoSmall)
                            .foregroundStyle(.tertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                    if !pr.checks.isEmpty { PrChecksBadge(status: pr.checks) }
                    if !pr.reviewStatus.isEmpty || pr.reviewRequested {
                        PrReviewBadge(status: pr.reviewStatus, requested: pr.reviewRequested)
                    }
                }
            }
        }
        .padding(.vertical, Space.xxs)
    }
}

/// Reusable PR inspector pane for macOS SidePanel (`tab == "pr"`) and mobile sheets.
struct PullRequestInspectorPane: View {
    @ObservedObject var core: Core
    var openThread: (String) -> Void = { _ in }
    var onExpand: (() -> Void)? = nil
    @State private var drafts: [String: [String: String]] = [:]
    @State private var linkingPr = false
    @State private var prReference = ""

    private var page: PullRequestsView { core.view.pullRequests }
    private var thread: ThreadChrome? { core.view.threadChrome }

    var body: some View {
        Group {
            if let pr = page.selected {
                WorkPullRequestDetail(
                    core: core,
                    pr: pr,
                    busy: page.busy,
                    openThread: openThread,
                    drafts: Binding(get: { drafts[pr.key] ?? [:] }, set: { drafts[pr.key] = $0 }),
                    compact: true,
                    onExpand: onExpand
                )
                .id(pr.key)
            } else {
                ScrollView {
                    VStack(spacing: Space.m) {
                        Image(systemName: "arrow.triangle.pull")
                            .font(.system(size: 36, weight: .regular))
                            .foregroundStyle(.secondary)
                        VStack(spacing: Space.xs) {
                            Text("No Pull Request Linked")
                                .font(.title3.weight(.semibold))
                                .multilineTextAlignment(.center)
                            Text("Create a pull request from this thread or link an existing one to inspect checks, reviews, and diffs alongside the conversation.")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                        }
                        VStack(spacing: Space.s) {
                            if thread?.canCreatePullRequest == true {
                                Button("Create Pull Request…") { core.update(.preparePullRequest) }
                                    .buttonStyle(.borderedProminent)
                                    .frame(maxWidth: .infinity)
                            }
                            if thread != nil {
                                Button("Link Pull Request…") { linkingPr = true }
                                    .buttonStyle(.bordered)
                                    .frame(maxWidth: .infinity)
                            }
                            if let onExpand {
                                Button("Browse Pull Requests", action: onExpand)
                                    .buttonStyle(.bordered)
                                    .frame(maxWidth: .infinity)
                            }
                        }
                        .frame(maxWidth: 220)
                    }
                    .padding(.horizontal, Space.l)
                    .padding(.vertical, Space.xl)
                    .frame(maxWidth: .infinity)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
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

struct WorkPullRequestDetail: View {
    @ObservedObject var core: Core
    let pr: PullRequestDetailView
    let busy: Bool
    let openThread: (String) -> Void
    @Binding var drafts: [String: String]
    var compact: Bool = false
    var onExpand: (() -> Void)? = nil

    @State private var section = "Overview"
    @State private var confirmation: String?
    @State private var writing: String?
    @State private var submitting = false
    @State private var submissionError: String?
    @State private var replyDrafts: [String: String] = [:]

    private var open: Bool { pr.state == "open" }
    private var blocked: Bool { ["conflicting", "blocked", "dirty"].contains(pr.mergeStatus) }
    private var identity: String { "\(pr.repository) #\(pr.number)" }
    private var totalConversation: Int { pr.conversation.count + pr.reviewThreads.count }
    private var passingChecks: Int { pr.checks.filter { $0.status == "success" }.count }
    private var failingChecks: Int { pr.checks.filter { $0.status == "failure" || $0.status == "action-required" }.count }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.m) {
                headerCard

                if let result = pr.submissionResult, !result.isEmpty, writing == nil {
                    ErrorRow(result)
                        .font(TypeRole.meta)
                        .padding(Space.s)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .cardSurface(Radius.chip + 2, tint: Tint.danger)
                }

                if pr.loading {
                    LoadingRow("Loading pull request…")
                }
                if let error = pr.error {
                    VStack(alignment: .leading, spacing: Space.s) {
                        ErrorRow(error)
                        Button("Retry") { core.update(.selectPullRequest(key: pr.key)) }
                            .buttonStyle(.bordered)
                    }
                    .padding(Space.m)
                    .cardSurface(Radius.chip + 2, tint: Tint.danger)
                }

                if !pr.loading, pr.error == nil {
                    sectionPicker

                    switch section {
                    case "Conversation": conversationSection
                    case "Checks": checksSection
                    case "Files": filesSection
                    case "Guide": guideSection
                    case "AI Review": AiCodeReviewBody(core: core, detail: pr, busy: busy)
                    default: overviewSection
                    }
                }
            }
            .padding(compact ? Space.m : Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .confirmationDialog("Update \(identity)?", isPresented: Binding(
            get: { confirmation != nil },
            set: { if !$0 { confirmation = nil } }
        ), titleVisibility: .visible, presenting: confirmation) { action in
            Button(action == "close" ? "Close Pull Request" : methodTitle(action), role: action == "close" ? .destructive : nil) {
                core.update(.pullRequestAction(key: pr.key, action: action == "close" ? "close" : "merge", mergeMethod: action == "close" ? "" : action))
            }
        } message: { action in
            Text(action == "close" ? "Close \(identity) without merging." : "\(methodTitle(action)) for \(identity) into \(pr.base).")
        }
        .sheet(isPresented: Binding(get: { writing != nil }, set: { if !$0 { writing = nil } })) {
            if let kind = writing {
                VStack(alignment: .leading, spacing: Space.m) {
                    Text("\(noteTitle(kind)) · \(identity)").font(.headline)
                    TextEditor(text: Binding(get: { drafts[kind] ?? "" }, set: { drafts[kind] = $0 }))
                        .accessibilityLabel(kind == "discussion" ? "Comment" : "Review summary")
                        .frame(minHeight: 140)
                        .padding(Space.xs)
                        .background(.background, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).strokeBorder(Color.primary.opacity(0.14), lineWidth: 1))
                        .disabled(submitting)
                    if let submissionError { ErrorRow(submissionError).font(TypeRole.meta) }
                    HStack {
                        Button("Cancel", role: .cancel) { writing = nil }.disabled(submitting)
                        Spacer()
                        if submitting { ProgressView().controlSize(.small) }
                        Button(kind == "discussion" ? "Post Comment" : "Submit Review") { submit(kind) }
                            .buttonStyle(.borderedProminent)
                            .disabled(submitting || (kind != "approve" && (drafts[kind] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
                    }
                }
                .padding(Space.l)
                .interactiveDismissDisabled(submitting)
                #if os(macOS)
                .frame(minWidth: 460)
                #endif
            }
        }
        .onChange(of: section) { _, value in
            if value == "Files", !pr.filesLoaded, !pr.filesLoading {
                core.update(.loadPullRequestFiles(key: pr.key))
            }
        }
        .onChange(of: pr.filesLoaded) { wasLoaded, loaded in
            if section == "Files", wasLoaded, !loaded, !pr.filesLoading {
                core.update(.loadPullRequestFiles(key: pr.key))
            }
        }
        .onChange(of: pr.submissionResult) { _, result in
            guard submitting, let result, let writing else { return }
            submitting = false
            if result.isEmpty {
                drafts.removeValue(forKey: writing)
                self.writing = nil
            } else {
                submissionError = result
            }
        }
    }

    private var headerCard: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.xs) {
                PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                Text(pr.repository)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                if pr.autoMergeEnabled {
                    Label("Auto-merge", systemImage: "bolt.fill")
                        .foregroundStyle(Tint.success)
                        .badgeCapsule(tint: Tint.success)
                }
                Spacer(minLength: Space.xs)
                if let onExpand {
                    Button {
                        onExpand()
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                    }
                    .buttonStyle(.icon)
                    .help("Open in full Pull Requests view")
                }
                Button {
                    core.update(.selectPullRequest(key: pr.key))
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.icon)
                .help("Refresh pull request")
            }

            Text(pr.title)
                .font(compact ? .headline : .title2.bold())
                .selectableText()

            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.s) {
                    PrBranchBadge(head: pr.head, base: pr.base, behindBy: pr.behindBy)
                    Spacer(minLength: 0)
                    PrDiffStatView(additions: pr.additions, deletions: pr.deletions, changedFiles: pr.changedFiles)
                }
                VStack(alignment: .leading, spacing: Space.xs) {
                    PrBranchBadge(head: pr.head, base: pr.base, behindBy: pr.behindBy)
                    PrDiffStatView(additions: pr.additions, deletions: pr.deletions, changedFiles: pr.changedFiles)
                }
            }

            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.s) {
                    if !pr.author.isEmpty {
                        Label("@\(pr.author)", systemImage: "person")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                    if !pr.reviewStatus.isEmpty {
                        PrReviewBadge(status: pr.reviewStatus)
                    }
                    if !pr.reviewers.isEmpty {
                        Text("Reviewers: \(pr.reviewers.map { "@\($0)" }.joined(separator: ", "))")
                            .font(TypeRole.metaSmall)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                VStack(alignment: .leading, spacing: Space.xs) {
                    HStack(spacing: Space.s) {
                        if !pr.author.isEmpty {
                            Label("@\(pr.author)", systemImage: "person")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                        }
                        if !pr.reviewStatus.isEmpty {
                            PrReviewBadge(status: pr.reviewStatus)
                        }
                    }
                    if !pr.reviewers.isEmpty {
                        Text("Reviewers: \(pr.reviewers.map { "@\($0)" }.joined(separator: ", "))")
                            .font(TypeRole.metaSmall)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
            }

            if !pr.labels.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.xs) {
                        ForEach(pr.labels, id: \.self) { label in
                            Text(label).badgeCapsule()
                        }
                    }
                }
            }

            if blocked {
                HStack(spacing: Space.s) {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Tint.danger)
                    Text(pr.mergeStatus == "blocked" ? "A repository rule is blocking merge." : "Resolve merge conflicts before merging.")
                        .font(TypeRole.meta)
                }
                .padding(Space.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .cardSurface(Radius.chip, tint: Tint.danger)
            }

            if pr.behindBy > 0, !pr.updateMethods.isEmpty {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: Space.s) {
                        Image(systemName: "arrow.triangle.2.circlepath").foregroundStyle(Tint.caution)
                        Text("Branch is \(pr.behindBy) commit\(pr.behindBy == 1 ? "" : "s") behind \(pr.base).")
                            .font(TypeRole.meta)
                        Spacer()
                        updateBranchButton
                    }
                    VStack(alignment: .leading, spacing: Space.xs) {
                        HStack(spacing: Space.xs) {
                            Image(systemName: "arrow.triangle.2.circlepath").foregroundStyle(Tint.caution)
                            Text("Branch is \(pr.behindBy) commit\(pr.behindBy == 1 ? "" : "s") behind \(pr.base).")
                                .font(TypeRole.meta)
                        }
                        updateBranchButton
                    }
                }
                .padding(Space.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .cardSurface(Radius.chip, tint: Tint.caution)
            }

            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.xs) { actions }
                VStack(alignment: .leading, spacing: Space.xs) { actions }
            }
        }
        .padding(Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface(Radius.card)
    }

    private var sectionPicker: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.xs) {
                sectionTab("Overview", badge: nil)
                sectionTab("Conversation", badge: totalConversation > 0 ? "\(totalConversation)" : nil)
                sectionTab("Checks", badge: pr.checks.isEmpty ? nil : "\(passingChecks)/\(pr.checks.count)", tint: failingChecks > 0 ? Tint.danger : nil)
                sectionTab("Files", badge: pr.changedFiles > 0 ? "\(pr.changedFiles)" : nil)
                sectionTab("Guide", badge: pr.reviewGuide?.stops.isEmpty == false ? "\(pr.reviewGuide!.stops.count)" : nil)
                sectionTab("AI Review", badge: pr.aiReview.map { $0.findings.isEmpty ? nil : "\($0.findings.count)" } ?? nil)
            }
        }
    }

    private func sectionTab(_ name: String, badge: String?, tint: Color? = nil) -> some View {
        let selected = section == name
        return Button {
            section = name
        } label: {
            HStack(spacing: Space.xxs) {
                Text(name)
                    .font(TypeRole.meta.weight(selected ? .semibold : .regular))
                if let badge {
                    Text(badge)
                        .font(TypeRole.badge.monospacedDigit())
                        .foregroundStyle(tint ?? (selected ? Color.accentColor : .secondary))
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background((tint ?? (selected ? Color.accentColor : .secondary)).opacity(0.15), in: Capsule())
                }
            }
            .foregroundStyle(selected ? .primary : .secondary)
            .padding(.horizontal, Space.s + 2)
            .padding(.vertical, Space.tight)
            .background(selected ? AnyShapeStyle(.fill.secondary) : AnyShapeStyle(.clear), in: Capsule())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder private var updateBranchButton: some View {
        if pr.updateMethods.count == 1, let method = pr.updateMethods.first {
            Button("Update Branch") {
                core.update(.pullRequestAction(key: pr.key, action: "update-branch", mergeMethod: method))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .disabled(busy)
        } else {
            Menu("Update Branch") {
                ForEach(pr.updateMethods, id: \.self) { method in
                    Button(method == "rebase" ? "Rebase on \(pr.base)" : "Merge \(pr.base) into branch") {
                        core.update(.pullRequestAction(key: pr.key, action: "update-branch", mergeMethod: method))
                    }
                }
            }
            .controlSize(.small)
            .disabled(busy)
        }
    }

    @ViewBuilder private var overviewSection: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            if !pr.breakdownSummary.isEmpty {
                HStack(spacing: Space.s) {
                    Image(systemName: "chart.bar.xaxis").foregroundStyle(.secondary)
                    Text(pr.breakdownSummary)
                        .font(TypeRole.meta.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                .padding(Space.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .cardSurface(Radius.chip + 2)
            }
            if pr.body.isEmpty {
                Text("No description provided.").foregroundStyle(.secondary).font(.callout)
            } else {
                MarkdownBlocks(blocks: pr.body)
            }
            if !pr.linkedThreads.isEmpty {
                VStack(alignment: .leading, spacing: Space.xs) {
                    Text("Linked Threads").font(TypeRole.sectionHeader)
                    ForEach(pr.linkedThreads, id: \.id) { t in
                        Button {
                            core.update(.selectThread(threadId: t.id))
                            openThread(t.id)
                        } label: {
                            HStack(spacing: Space.s) {
                                Image(systemName: "bubble.left.and.bubble.right").foregroundStyle(.secondary)
                                Text(t.title.isEmpty ? "Untitled thread" : t.title).lineLimit(1)
                                Spacer()
                                if t.settled { Text("Settled").badgeCapsule() }
                                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
                            }
                            .padding(Space.s)
                            .cardSurface(Radius.chip + 2)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    @ViewBuilder private var conversationSection: some View {
        if pr.conversationLoading {
            LoadingRow("Loading conversation…")
        } else if let error = pr.conversationError {
            VStack(alignment: .leading, spacing: Space.xs) {
                ErrorRow(error)
                Button("Retry") { core.update(.selectPullRequest(key: pr.key)) }.buttonStyle(.bordered)
            }
        } else {
            VStack(alignment: .leading, spacing: Space.m) {
                if pr.conversationTruncated {
                    Text("Some older comments are available on the provider.")
                        .font(TypeRole.meta).foregroundStyle(.secondary)
                }
                if !pr.reviewThreads.isEmpty {
                    Text("Review Threads (\(pr.reviewThreads.filter { !$0.resolved }.count) open)")
                        .font(TypeRole.sectionHeader)
                    ForEach(pr.reviewThreads, id: \.id) { thread in
                        reviewThreadCard(thread)
                    }
                }
                if !pr.conversation.isEmpty {
                    if !pr.reviewThreads.isEmpty {
                        Text("Discussion").font(TypeRole.sectionHeader)
                    }
                    WorkConversation(comments: pr.conversation)
                } else if pr.reviewThreads.isEmpty {
                    ContentUnavailableView("No Comments Yet", systemImage: "text.bubble")
                }
            }
        }
    }

    private func reviewThreadCard(_ thread: PullRequestReviewThreadView) -> some View {
        let draftBinding = Binding(
            get: { replyDrafts[thread.id] ?? "" },
            set: { replyDrafts[thread.id] = $0 }
        )
        return VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.xs) {
                Image(systemName: thread.resolved ? "checkmark.circle.fill" : "text.bubble")
                    .foregroundStyle(thread.resolved ? Tint.success : Tint.caution)
                Text(thread.path.isEmpty ? "Overview thread" : (thread.line > 0 ? "\(thread.path):\(thread.line)" : thread.path))
                    .font(TypeRole.monoSmall)
                    .lineLimit(1)
                    .truncationMode(.head)
                if thread.outdated { Text("Outdated").badgeCapsule() }
                if thread.resolved { Text("Resolved").foregroundStyle(Tint.success).badgeCapsule(tint: Tint.success) }
                Spacer()
                if thread.canResolve, !thread.id.isEmpty {
                    Button(thread.resolved ? "Reopen" : "Resolve") {
                        core.update(.setPullRequestThreadResolved(key: pr.key, threadId: thread.id, resolved: !thread.resolved))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(busy)
                }
            }
            WorkConversation(comments: thread.comments)
            if !thread.id.isEmpty, pr.canComment {
                HStack(spacing: Space.xs) {
                    TextField("Reply to thread…", text: draftBinding)
                        .textFieldStyle(.roundedBorder)
                    Button("Reply") {
                        let text = (replyDrafts[thread.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !text.isEmpty else { return }
                        core.update(.replyToPullRequestThread(key: pr.key, threadId: thread.id, body: text))
                        replyDrafts[thread.id] = ""
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(busy || (replyDrafts[thread.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .padding(Space.m)
        .cardSurface(Radius.chip + 2)
    }

    @ViewBuilder private var checksSection: some View {
        if pr.checks.isEmpty {
            ContentUnavailableView("No Checks Reported", systemImage: "checkmark.shield")
        } else {
            let sorted = pr.checks.sorted { checkRank($0.status) < checkRank($1.status) }
            VStack(alignment: .leading, spacing: Space.xs) {
                ForEach(Array(sorted.enumerated()), id: \.offset) { _, check in
                    let info = PrVisuals.checksInfo(check.status)
                    HStack(spacing: Space.s) {
                        Image(systemName: info?.icon ?? "circle")
                            .foregroundStyle(info?.tint ?? .secondary)
                        VStack(alignment: .leading, spacing: 1) {
                            HStack(spacing: Space.xs) {
                                Text(check.name).font(.callout.weight(.medium)).lineLimit(1)
                                if check.required {
                                    Text("Required").badgeCapsule(tint: .secondary)
                                }
                            }
                            if !check.description.isEmpty {
                                Text(check.description)
                                    .font(TypeRole.metaSmall)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(2)
                            }
                        }
                        Spacer(minLength: Space.xs)
                        Text(info?.label ?? check.status.capitalized)
                            .foregroundStyle(info?.tint ?? .secondary)
                            .badgeCapsule(tint: info?.tint)
                        if !check.url.isEmpty, let url = URL(string: check.url) {
                            Link(destination: url) {
                                Image(systemName: "arrow.up.right.square")
                            }
                            .help("Open check details")
                        }
                    }
                    .padding(Space.s)
                    .cardSurface(Radius.chip + 2)
                }
            }
        }
    }

    private func checkRank(_ status: String) -> Int {
        switch status {
        case "failure", "action-required": 0
        case "pending": 1
        case "cancelled": 2
        case "success": 3
        default: 4
        }
    }

    @ViewBuilder private var filesSection: some View {
        if pr.filesLoading {
            LoadingRow("Loading changed files…")
        }
        if let error = pr.filesError {
            VStack(alignment: .leading, spacing: Space.xs) {
                ErrorRow(error)
                Button("Retry") { core.update(.loadPullRequestFiles(key: pr.key)) }.buttonStyle(.bordered)
            }
        }
        if pr.filesTruncated {
            Text("More changed files are available on the provider.")
                .font(TypeRole.meta).foregroundStyle(Tint.caution)
        }
        if pr.filesLoaded, pr.files.isEmpty {
            ContentUnavailableView("No Changed Files", systemImage: "doc")
        }
        VStack(alignment: .leading, spacing: Space.s) {
            ForEach(pr.files, id: \.path) { file in
                PullRequestDiffFileCard(file: file) { viewed in
                    core.update(.setPullRequestFileViewed(key: pr.key, path: file.path, viewed: viewed))
                }
            }
        }
    }

    @ViewBuilder private var guideSection: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            let guide = pr.reviewGuide
            HStack {
                if guide?.status == "running" {
                    LoadingRow("Generating review guide…")
                } else {
                    Button {
                        core.update(.generatePullRequestGuide(key: pr.key))
                    } label: {
                        Label(guide?.stops.isEmpty == false ? "Regenerate Guide" : "Generate Review Guide", systemImage: "map")
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .disabled(busy)
                }
                Spacer()
            }
            if let guide {
                if guide.isStale {
                    Label("PR head changed since this guide was generated.", systemImage: "exclamationmark.triangle.fill")
                        .font(TypeRole.meta)
                        .foregroundStyle(Tint.caution)
                }
                if let err = guide.error, !err.isEmpty {
                    ErrorRow(err).font(TypeRole.meta)
                }
                ForEach(Array(guide.stops.enumerated()), id: \.offset) { index, stop in
                    VStack(alignment: .leading, spacing: Space.xs) {
                        HStack(spacing: Space.xs) {
                            Text("\(index + 1)").badgeCapsule(tint: .accentColor)
                            Text(stop.title).font(.callout.weight(.semibold))
                            Spacer()
                            if !stop.attentionKind.isEmpty {
                                Text(stop.attentionKind.capitalized)
                                    .foregroundStyle(Tint.caution)
                                    .badgeCapsule(tint: Tint.caution)
                            }
                        }
                        if !stop.summary.isEmpty {
                            Text(stop.summary).font(.callout)
                        }
                        if !stop.attentionNote.isEmpty {
                            Text(stop.attentionNote).font(TypeRole.meta).foregroundStyle(Tint.caution)
                        }
                        if !stop.files.isEmpty {
                            ForEach(stop.files, id: \.self) { file in
                                Text(file).font(TypeRole.monoSmall).foregroundStyle(.secondary)
                            }
                        }
                        if !stop.questions.isEmpty {
                            ForEach(stop.questions, id: \.self) { q in
                                Label(q, systemImage: "questionmark.circle")
                                    .font(TypeRole.meta)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                    .padding(Space.m)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .cardSurface(Radius.chip + 2)
                }
                if guide.status == "idle" || (guide.status == "ready" && guide.stops.isEmpty) {
                    Text("A review guide walks you stop-by-stop through the most important parts of this pull request.")
                        .font(TypeRole.meta).foregroundStyle(.secondary)
                }
            } else {
                Text("Generate a guided tour of this pull request to review key changes in logical order.")
                    .font(TypeRole.meta).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var actions: some View {
        Group {
            if let first = pr.linkedThreads.first {
                if pr.linkedThreads.count == 1 {
                    Button("Open Thread") {
                        core.update(.selectThread(threadId: first.id))
                        openThread(first.id)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                } else {
                    Menu("Open Thread (\(pr.linkedThreads.count))") {
                        ForEach(pr.linkedThreads, id: \.id) { t in
                            Button(t.title.isEmpty ? "Untitled thread" : t.title) {
                                core.update(.selectThread(threadId: t.id))
                                openThread(t.id)
                            }
                        }
                    }
                    .controlSize(.small)
                }
            } else {
                Button("Start Thread in Worktree") { core.update(.startPullRequestThread(key: pr.key)) }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
            }
            if open, !pr.reviewVerdicts.isEmpty {
                Menu("Review") {
                    ForEach(pr.reviewVerdicts, id: \.self) { verdict in
                        Button(noteTitle(verdict)) { startWriting(verdict) }
                    }
                }
                .controlSize(.small)
            }
            if pr.canComment {
                Button("Comment") { startWriting("discussion") }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
            if open, !pr.draft, !blocked, pr.allowedActions.contains("merge"), !pr.mergeMethods.isEmpty {
                Menu("Merge") {
                    ForEach(pr.mergeMethods, id: \.self) { method in
                        Button(methodTitle(method)) { confirmation = method }
                    }
                    if pr.allowedActions.contains("enable-auto-merge") {
                        Divider()
                        ForEach(pr.mergeMethods, id: \.self) { method in
                            Button("Enable Auto-Merge (\(method.capitalized))") {
                                core.update(.pullRequestAction(key: pr.key, action: "enable-auto-merge", mergeMethod: method))
                            }
                        }
                    }
                }
                .controlSize(.small)
            }
            Menu("More") {
                if !pr.linkedThreads.isEmpty {
                    Button("Start New Thread in Worktree") { core.update(.startPullRequestThread(key: pr.key)) }
                }
                if pr.autoMergeEnabled, pr.allowedActions.contains("disable-auto-merge") {
                    Button("Disable Auto-Merge") { act("disable-auto-merge") }
                }
                if open, pr.draft, pr.allowedActions.contains("ready") { Button("Ready for Review") { act("ready") } }
                if open, !pr.draft, pr.allowedActions.contains("draft") { Button("Convert to Draft") { act("draft") } }
                if pr.allowedActions.contains("approve-workflows") { Button("Approve Workflows") { act("approve-workflows") } }
                if pr.allowedActions.contains("delete-branch") { Button("Delete Branch") { act("delete-branch") } }
                if pr.allowedActions.contains("revert") { Button("Revert Pull Request") { act("revert") } }
                if open, pr.allowedActions.contains("close") { Button("Close Pull Request…", role: .destructive) { confirmation = "close" } }
                if pr.state == "closed", pr.allowedActions.contains("reopen") { Button("Reopen") { act("reopen") } }
                if !pr.url.isEmpty, let url = URL(string: pr.url) {
                    Divider()
                    Link(providerLinkTitle(url, provider: pr.provider), destination: url)
                }
            }
            .controlSize(.small)
        }
        .disabled(busy)
    }

    private func act(_ action: String) {
        core.update(.pullRequestAction(key: pr.key, action: action, mergeMethod: ""))
    }

    private func startWriting(_ kind: String) {
        submissionError = nil
        writing = kind
    }

    private func submit(_ kind: String) {
        submitting = true
        submissionError = nil
        let text = drafts[kind] ?? ""
        if kind == "discussion" { core.update(.commentOnPullRequest(key: pr.key, body: text)) }
        else { core.update(.reviewPullRequest(key: pr.key, verdict: kind, body: text)) }
    }

    private func noteTitle(_ verdict: String) -> String {
        switch verdict {
        case "approve": "Approve"
        case "request-changes": "Request Changes"
        case "comment": "Comment as Review"
        default: "Comment"
        }
    }

    private func methodTitle(_ method: String) -> String {
        switch method {
        case "squash": "Squash and Merge"
        case "rebase": "Rebase and Merge"
        default: "Create a Merge Commit"
        }
    }
}

private struct PullRequestDiffFileCard: View {
    let file: DiffFileView
    let onToggleViewed: (Bool) -> Void
    @State private var expanded = false
    @AppStorage("diffWraps") private var wraps = false
    #if os(macOS)
    @State private var showWide = false
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.s) {
                Button { expanded.toggle() } label: {
                    HStack(spacing: Space.xs) {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right")
                            .font(.caption2.bold())
                            .foregroundStyle(.secondary)
                        Text(file.oldPath.map { "\($0) → \(file.path)" } ?? file.path)
                            .font(TypeRole.monoSmall)
                            .lineLimit(1)
                            .truncationMode(.head)
                        Spacer(minLength: Space.xs)
                        if file.additions > 0 {
                            Text("+\(file.additions)").foregroundStyle(Tint.diffAdd).font(.caption.monospacedDigit())
                        }
                        if file.deletions > 0 {
                            Text("−\(file.deletions)").foregroundStyle(Tint.diffDel).font(.caption.monospacedDigit())
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                if expanded && !file.hunks.isEmpty {
                    Button { wraps.toggle() } label: {
                        Image(systemName: "arrow.turn.down.left")
                            .font(.caption)
                            .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                    }
                    .buttonStyle(.plain)
                    .help(wraps ? "Disable wrap" : "Wrap lines")
                    #if os(macOS)
                    Button { showWide = true } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help("Open in Wide View")
                    #endif
                }

                Button {
                    onToggleViewed(!file.viewed)
                } label: {
                    Image(systemName: file.viewed ? "checkmark.square.fill" : "square")
                        .foregroundStyle(file.viewed ? Tint.success : .secondary)
                }
                .buttonStyle(.plain)
                .help(file.viewed ? "Marked as viewed" : "Mark file as viewed")
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
            .background(.fill.tertiary)

            if expanded {
                Divider()
                if file.hunks.isEmpty && file.images == nil {
                    Text("No text diff available").font(TypeRole.meta).foregroundStyle(.secondary).padding(Space.m)
                } else {
                    DiffFileBody(file: file, wraps: wraps)
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous))
        .cardSurface(Radius.chip + 2)
        #if os(macOS)
        .sheet(isPresented: $showWide) {
            WideDiffSheet(
                title: "Pull Request",
                items: [WideDiffItem(path: file.path, oldPath: file.oldPath, change: file.change, additions: file.additions, deletions: file.deletions)],
                selectedPath: file.path,
                resolveFile: { _ in (file, false, nil, false) },
                onEnsureLoaded: { _ in }
            )
        }
        #endif
    }
}
