import App
import SwiftUI

struct PullRequestBrowser: View {
    @ObservedObject var core: Core
    var openThread: (String) -> Void = { _ in }
    var openComposer: () -> Void = {}
    var initialKey: String? = nil
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var showingDetail = false
    @State private var integrations = false
    @State private var query = ""
    @State private var drafts: [String: [String: String]] = [:]

    private var page: PullRequestsView { core.view.pullRequests }

    var body: some View {
        Group {
            if sizeClass == .compact {
                results.navigationDestination(isPresented: $showingDetail) { detail }
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 0) {
                        results.frame(minWidth: 290, idealWidth: 340, maxWidth: 420)
                        Divider()
                        detail.frame(minWidth: 340, maxWidth: .infinity)
                    }
                    if showingDetail {
                        VStack(alignment: .leading, spacing: 0) {
                            Button("Back to Pull Requests", systemImage: "chevron.left") { showingDetail = false }
                                .padding(Space.s)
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
            showingDetail = page.selected != nil
            if let initialKey {
                core.update(.selectPullRequest(key: initialKey))
                showingDetail = true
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
                Picker("Project", selection: Binding(get: { page.projectId ?? "" }, set: { filter(project: $0) })) {
                    Text("All Projects").tag("")
                    ForEach(core.view.sidebar.projects, id: \.id) { Text($0.title).tag($0.id) }
                }
                TextField("Search pull requests", text: $query).textFieldStyle(.roundedBorder)
                    .onSubmit { filter(query: query) }
                HStack {
                    Picker("State", selection: Binding(get: { page.stateFilter }, set: { filter(state: $0) })) {
                        Text("Open").tag("open")
                        Text("Closed").tag("closed")
                        Text("Merged").tag("merged")
                        Text("All").tag("all")
                    }
                    Picker("Involvement", selection: Binding(get: { page.involvement }, set: { filter(involvement: $0) })) {
                        Text("Everyone").tag("")
                        Text("Review Requested").tag("reviewing")
                        Text("My PRs").tag("authored")
                    }
                }
            }
            .padding(Space.m)
            List(selection: Binding(get: { page.selected?.key }, set: { key in
                if let key, page.selected?.key != key { select(key) }
            })) {
                if page.loading { ProgressView("Loading pull requests…") }
                if let error = page.error { Label(error, systemImage: "exclamationmark.triangle") }
                if let notice = page.notice { Text(notice).foregroundStyle(.secondary) }
                ForEach(Array(page.projectErrors.enumerated()), id: \.offset) { _, error in
                    Label(error, systemImage: "exclamationmark.triangle").font(.caption)
                }
                if page.truncated { Text("Only part of the list is available. Narrow your search or choose a project.").font(.caption) }
                if page.items.isEmpty, !page.loading, page.error == nil, page.notice == nil, page.projectErrors.isEmpty {
                    Text("No pull requests match this view.").foregroundStyle(.secondary)
                }
                ForEach(page.items, id: \.key) { pr in
                    Button {
                        select(pr.key)
                    } label: {
                        VStack(alignment: .leading, spacing: Space.xs) {
                            Text(pr.title).font(.callout.weight(.semibold)).lineLimit(2)
                            Text([pr.repository + " #\(pr.number)", pr.draft ? "Draft" : pr.state.capitalized, pr.checks.capitalized, pr.reviewStatus.replacingOccurrences(of: "-", with: " ").capitalized, pr.age]
                                .filter { !$0.isEmpty }.joined(separator: " · "))
                                .font(.caption).foregroundStyle(.secondary)
                        }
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

    @ViewBuilder private var detail: some View {
        if let pr = page.selected {
            WorkPullRequestDetail(core: core, pr: pr, busy: page.busy, openThread: openThread,
                drafts: Binding(get: { drafts[pr.key] ?? [:] }, set: { drafts[pr.key] = $0 }))
                .id(pr.key)
        } else if !page.items.isEmpty {
            ContentUnavailableView("Select a Pull Request", systemImage: "arrow.triangle.pull")
        } else {
            Color.clear
        }
    }

    private func select(_ key: String) {
        core.update(.selectPullRequest(key: key))
        showingDetail = true
    }

    private func filter(project: String? = nil, state: String? = nil, query: String? = nil, involvement: String? = nil) {
        core.update(.filterPullRequests(
            projectId: project ?? page.projectId ?? "",
            state: state ?? page.stateFilter,
            query: query ?? page.query,
            involvement: involvement ?? page.involvement
        ))
    }
}

private struct WorkPullRequestDetail: View {
    @ObservedObject var core: Core
    let pr: PullRequestDetailView
    let busy: Bool
    let openThread: (String) -> Void
    @State private var section = "Overview"
    @State private var confirmation: String?
    @State private var writing: String?
    @Binding var drafts: [String: String]
    @State private var submitting = false
    @State private var submissionError: String?

    private var open: Bool { pr.state == "open" }
    private var blocked: Bool { ["conflicting", "blocked", "dirty"].contains(pr.mergeStatus) }
    private var identity: String { "\(pr.repository) #\(pr.number)" }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.m) {
                Text(identity).font(.callout).foregroundStyle(.secondary)
                Text(pr.title).font(.title2.bold())
                Text([pr.draft ? "Draft" : pr.state.capitalized, pr.author, pr.head.isEmpty || pr.base.isEmpty ? "" : "\(pr.head) → \(pr.base)", pr.reviewStatus.replacingOccurrences(of: "-", with: " ").capitalized]
                    .filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.callout).foregroundStyle(.secondary)
                if blocked { Label(pr.mergeStatus == "blocked" ? "A repository rule is blocking the merge." : "Resolve conflicts before merging.", systemImage: "exclamationmark.triangle") }
                ViewThatFits(in: .horizontal) {
                    HStack { actions }
                    VStack(alignment: .leading) { actions }
                }
                if pr.loading { ProgressView("Loading pull request…") }
                if let error = pr.error {
                    Text(error).foregroundStyle(.secondary)
                    Button("Retry") { core.update(.selectPullRequest(key: pr.key)) }
                }
                if !pr.loading, pr.error == nil {
                    ViewThatFits(in: .horizontal) {
                        Picker("Detail", selection: $section) { detailSections }
                            .pickerStyle(.segmented)
                            .fixedSize()
                        Picker("Detail", selection: $section) { detailSections }
                            .pickerStyle(.menu)
                    }
                    switch section {
                    case "Conversation":
                        if pr.conversationLoading { ProgressView("Loading conversation…") }
                        else if let error = pr.conversationError {
                            Text(error)
                            Button("Retry") { core.update(.selectPullRequest(key: pr.key)) }
                        } else {
                            if pr.conversationTruncated { Text("Some comments are available on the provider.").foregroundStyle(.secondary) }
                            WorkConversation(comments: pr.conversation)
                        }
                    case "Checks":
                        if pr.checks.isEmpty { Text("No checks reported").foregroundStyle(.secondary) }
                        ForEach(Array(pr.checks.enumerated()), id: \.offset) { _, check in
                            HStack {
                                Text(check.name)
                                Spacer()
                                Text(check.status.capitalized)
                                if !check.url.isEmpty, let url = URL(string: check.url) { Link("Details", destination: url) }
                            }
                        }
                    case "Files":
                        if pr.filesLoading { ProgressView("Loading changed files…") }
                        if let error = pr.filesError {
                            Text(error)
                            Button("Retry") { core.update(.loadPullRequestFiles(key: pr.key)) }
                        }
                        if pr.filesTruncated { Text("More files are available on the provider.").foregroundStyle(.secondary) }
                        if pr.filesLoaded, pr.files.isEmpty { Text("No changed files").foregroundStyle(.secondary) }
                        ForEach(pr.files, id: \.path) { file in
                            DisclosureGroup {
                                if file.hunks.isEmpty { Text("No text diff available").foregroundStyle(.secondary) }
                                else { DiffFileBody(file: file) }
                            } label: {
                                Text(file.path).font(.system(.caption, design: .monospaced))
                            }
                        }
                    case "AI Review":
                        AiCodeReviewBody(core: core, detail: pr, busy: busy)
                    default:
                        Text("+\(pr.additions) −\(pr.deletions) · \(pr.changedFiles) files").font(.callout.monospacedDigit())
                        if pr.body.isEmpty { Text("No description").foregroundStyle(.secondary) }
                        else { MarkdownBlocks(blocks: pr.body) }
                        if let url = URL(string: pr.url + (pr.provider == "gitlab" ? "/diffs" : "/files")), !pr.url.isEmpty {
                            Link("View Changed Files", destination: url)
                        }
                    }
                }
            }
            .padding(Space.l)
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
                        .disabled(submitting)
                    if let submissionError { Text(submissionError).foregroundStyle(.secondary) }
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

    private var detailSections: some View {
        ForEach(["Overview", "Conversation", "Checks", "Files", "AI Review"], id: \.self) { Text($0).tag($0) }
    }

    @ViewBuilder private var actions: some View {
        Group {
            if let id = pr.linkedThreadId {
                Button("Open Thread") {
                    core.update(.selectThread(threadId: id))
                    openThread(id)
                }
                .buttonStyle(.borderedProminent)
                .accessibilityHint(pr.linkedThreadTitle ?? "")
            } else {
                Button("Start Thread in Worktree") { core.update(.startPullRequestThread(key: pr.key)) }
                    .buttonStyle(.bordered)
            }
            if open, !pr.reviewVerdicts.isEmpty {
                Menu("Review") {
                    ForEach(pr.reviewVerdicts, id: \.self) { verdict in
                        Button(noteTitle(verdict)) { startWriting(verdict) }
                    }
                }
            }
            if pr.canComment { Button("Comment") { startWriting("discussion") } }
            if open, !pr.draft, !blocked, pr.allowedActions.contains("merge"), !pr.mergeMethods.isEmpty {
                Menu("Merge") {
                    ForEach(pr.mergeMethods, id: \.self) { method in
                        Button(methodTitle(method)) { confirmation = method }
                    }
                }
            }
            if pr.linkedThreadId != nil || pr.allowedActions.contains(where: { ["ready", "draft", "close", "reopen"].contains($0) }) {
                Menu("More") {
                    if pr.linkedThreadId != nil {
                        Button("Start New Thread in Worktree") { core.update(.startPullRequestThread(key: pr.key)) }
                    }
                    if open, pr.draft, pr.allowedActions.contains("ready") { Button("Ready for Review") { act("ready") } }
                    if open, !pr.draft, pr.allowedActions.contains("draft") { Button("Convert to Draft") { act("draft") } }
                    if open, pr.allowedActions.contains("close") { Button("Close Pull Request…", role: .destructive) { confirmation = "close" } }
                    if pr.state == "closed", pr.allowedActions.contains("reopen") { Button("Reopen") { act("reopen") } }
                }
            }
            if !pr.url.isEmpty, let url = URL(string: pr.url) {
                Link(providerLinkTitle(url, provider: pr.provider), destination: url)
            }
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
