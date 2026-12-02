import App
import SwiftUI

struct IssueBrowser: View {
    @ObservedObject var core: Core
    var openThread: (String) -> Void = { _ in }
    var openPullRequest: ((String) -> Void)?
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var showingDetail = false
    @State private var query = ""
    @State private var integrations = false

    private var page: IssuesView { core.view.issues }
    private var compact: Bool { sizeClass == .compact }

    var body: some View {
        Group {
            if compact {
                issueList
                    .navigationDestination(isPresented: $showingDetail) { issueDetail }
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 0) {
                        issueList.frame(minWidth: 280, idealWidth: 330, maxWidth: 400)
                        Divider()
                        issueDetail.frame(minWidth: 320, maxWidth: .infinity)
                    }
                    Group {
                        if showingDetail {
                            VStack(alignment: .leading, spacing: 0) {
                                Button("Back to Issues", systemImage: "chevron.left") { showingDetail = false }
                                    .padding(Space.s)
                                issueDetail
                            }
                        } else { issueList }
                    }
                }
            }
        }
        .navigationTitle("Issues")
        .toolbar {
            Button("Integrations", systemImage: "link") { integrations = true }
            if let project = page.issueProject {
                Button("Refresh", systemImage: "arrow.clockwise") { core.update(.loadIssues(projectId: project)) }
                    .disabled(page.issuesLoading)
            }
        }
        .sheet(isPresented: $integrations) {
            NavigationStack {
                ProjectIntegrationPanel(core: core, initialProject: page.issueProject)
                    .toolbar { Button("Done") { integrations = false } }
            }
            #if os(macOS)
            .frame(minWidth: 460, minHeight: 320)
            #endif
        }
        .onAppear {
            query = page.issueQuery
            showingDetail = page.issueSelected != nil
            let sharedProject = core.view.pullRequests.projectId.flatMap { $0.isEmpty ? nil : $0 }
            if let project = sharedProject ?? page.issueProject ?? core.view.sidebar.selectedProjectId, page.issueProject != project {
                core.update(.loadIssues(projectId: project))
            }
        }
        .onChange(of: page.issueQuery) { _, value in query = value }
        .onChange(of: page.issueSelected?.issueId) { _, id in showingDetail = id != nil }
    }

    private var issueList: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: Space.s) {
                Picker("Project", selection: Binding(
                    get: { page.issueProject ?? "" },
                    set: { core.update(.loadIssues(projectId: $0)) }
                )) {
                    Text("Choose a project").tag("").disabled(true)
                    ForEach(core.view.sidebar.projects, id: \.id) { project in
                        Text(project.title).tag(project.id)
                    }
                }
                if page.issueProject != nil {
                    TextField("Search issues, #123, or a URL", text: $query)
                        .textFieldStyle(.roundedBorder)
                        .onSubmit { core.update(.searchIssues(query: query)) }
                    Picker("State", selection: Binding(get: { page.issueFilter }, set: { core.update(.setIssueFilter(filter: $0)) })) {
                        Text("Open").tag("open")
                        Text("Closed").tag("closed")
                        Text("All").tag("all")
                    }
                    .pickerStyle(.segmented)
                }
            }
            .padding(Space.m)
            List(selection: Binding(get: { page.issueSelected?.issueId }, set: { id in
                if let id, page.issueSelected?.issueId != id { select(id) }
            })) {
                if page.issuesLoading { ProgressView("Loading issues…") }
                if let notice = page.issuesNotice { Text(notice).foregroundStyle(.secondary) }
                if page.issueProject == nil {
                    Text("Choose a project to browse its issues.").foregroundStyle(.secondary)
                }
                ForEach(page.issueRows, id: \.issueId) { issue in
                    Button {
                        select(issue.issueId)
                    } label: {
                        IssueResultLabel(issue: issue)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .tag(issue.issueId)
                    .listRowBackground(page.issueSelected?.issueId == issue.issueId ? Color.accentColor.opacity(0.14) : nil)
                    .accessibilityAddTraits(page.issueSelected?.issueId == issue.issueId ? [.isSelected] : [])
                }
                if page.moreIssues {
                    Button("Load more") { core.update(.loadMoreIssues) }.disabled(page.issuesLoading)
                }
            }
        }
    }

    @ViewBuilder private var issueDetail: some View {
        if let selected = page.issueSelected {
            ScrollView {
                VStack(alignment: .leading, spacing: Space.m) {
                    Text(selected.issueLabel).font(.title2.bold())
                    Text([selected.issueSource, selected.issueState, selected.issueAssignees].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.callout).foregroundStyle(.secondary)
                    ViewThatFits(in: .horizontal) {
                        HStack { actions(selected) }
                        VStack(alignment: .leading) { actions(selected) }
                    }
                    if page.issueDetailLoading { ProgressView("Loading issue…") }
                    if let error = page.issueDetailError {
                        Text(error).foregroundStyle(.secondary)
                        Button("Retry") { core.update(.selectIssue(issueId: selected.issueId)) }
                    }
                    if let issue = page.issueDetail {
                        if issue.description.isEmpty { Text("No description").foregroundStyle(.secondary) }
                        else { MarkdownBlocks(blocks: issue.description) }
                        if !issue.related.isEmpty {
                            Text("Related Pull Requests").font(.headline)
                            ForEach(issue.related, id: \.url) { pr in
                                if let key = pr.key, let openPullRequest {
                                    Button("\(pr.title) · \(pr.state.capitalized)") { openPullRequest(key) }
                                } else if let url = URL(string: pr.url) {
                                    Link("\(pr.title) · \(pr.state.capitalized)", destination: url)
                                }
                            }
                        }
                        Text("Conversation").font(.headline)
                        if issue.olderComments {
                            Button("Load Older Comments") { core.update(.loadOlderIssueComments) }
                                .disabled(issue.loadingComments)
                        }
                        if let error = issue.commentsError { Text(error).foregroundStyle(.secondary) }
                        WorkConversation(comments: issue.comments)
                    }
                }
                .padding(Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            ContentUnavailableView("Select an Issue", systemImage: "number")
        }
    }

    private func select(_ id: String) {
        core.update(.selectIssue(issueId: id))
        showingDetail = true
    }

    @ViewBuilder private func actions(_ issue: IssueRowView) -> some View {
        if let id = issue.linkedThreadId {
            Button("Open Thread") {
                core.update(.selectThread(threadId: id))
                openThread(id)
            }
            .buttonStyle(.borderedProminent)
            .accessibilityHint(issue.linkedThreadTitle ?? "")
        } else {
            Button("Start Thread") { core.update(.startIssueThread(issueId: issue.issueId)) }.buttonStyle(.borderedProminent)
        }
        if let url = URL(string: issue.issueUrl) { Link(providerLinkTitle(url), destination: url) }
    }
}

func providerLinkTitle(_ url: URL, provider: String = "") -> String {
    let host = url.host()?.lowercased() ?? ""
    if provider == "github" || host == "github.com" { return "Open on GitHub" }
    if provider == "gitlab" || host.contains("gitlab") { return "Open on GitLab" }
    if host == "linear.app" { return "Open in Linear" }
    return "Open in Browser"
}

struct WorkConversation: View {
    let comments: [WorkCommentView]

    var body: some View {
        if comments.isEmpty {
            Text("No comments").foregroundStyle(.secondary)
        }
        ForEach(Array(comments.enumerated()), id: \.offset) { _, comment in
            VStack(alignment: .leading, spacing: Space.xs) {
                HStack {
                    Text(comment.author.isEmpty ? "Unknown author" : comment.author).font(.callout.bold())
                    Spacer()
                    if let date = try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(comment.time) {
                        Text(date.formatted(date: .abbreviated, time: .shortened))
                    } else if let date = try? Date.ISO8601FormatStyle().parse(comment.time) {
                        Text(date.formatted(date: .abbreviated, time: .shortened))
                    }
                    if !comment.url.isEmpty, let url = URL(string: comment.url) {
                        Link("Open comment", destination: url)
                    }
                }
                .font(.caption)
                MarkdownBlocks(blocks: comment.body)
                Divider()
            }
        }
    }
}

struct ProjectIntegrationPanel: View {
    @ObservedObject var core: Core
    var initialProject: String? = nil
    @State private var project = ""

    var body: some View {
        Form {
            Section("Repository connection") {
                LabeledContent("Domovoi Server", value: core.view.connection.environmentLabel)
                Picker("Project", selection: $project) {
                    Text("Choose a project").tag("")
                    ForEach(core.view.sidebar.projects, id: \.id) { Text($0.title).tag($0.id) }
                }
                if project.isEmpty {
                    ForEach(core.view.pullRequests.viewers, id: \.self) { Text($0) }
                }
                if let status = core.view.pullRequests.integration, status.projectId == project {
                    if status.status == "checking" { ProgressView("Checking the server…") }
                    if !status.provider.isEmpty { LabeledContent("Provider", value: status.provider == "github" ? "GitHub" : "GitLab") }
                    if !status.host.isEmpty { LabeledContent("Host", value: status.host) }
                    if !status.repository.isEmpty { LabeledContent("Repository", value: status.repository) }
                    if !status.account.isEmpty { LabeledContent("Server account", value: status.account) }
                    if !status.message.isEmpty { Text(status.message) }
                }
                Button("Check Connection Again") { check() }.disabled(project.isEmpty)
            }
            Text("Repository commands run on the connected Domovoi server.")
                .font(.footnote).foregroundStyle(.secondary)
        }
        .padding(Space.m)
        .navigationTitle("Integrations")
        .onAppear {
            if project.isEmpty { project = initialProject ?? core.view.sidebar.selectedProjectId ?? "" }
        }
        .onChange(of: project) { _, _ in check() }
    }

    private func check() {
        guard !project.isEmpty else { return }
        core.update(.checkProjectIntegration(projectId: project))
    }
}

struct IssueComposerControls: View {
    @ObservedObject var core: Core
    var beforeOpening: () -> Void = {}

    var body: some View {
        let composer = core.view.composer
        VStack(alignment: .leading, spacing: Space.xs) {
            if let issue = composer.issueChip {
                VStack(alignment: .leading, spacing: Space.xs) {
                    Text(issue).font(.callout.weight(.medium))
                    ViewThatFits(in: .horizontal) {
                        HStack { attachedActions(composer) }
                        VStack(alignment: .leading) { attachedActions(composer) }
                    }
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
            } else if composer.issueAvailable {
                Button {
                    open(fromDraft: composer.issueReferenceInDraft)
                } label: {
                    Label(composer.issueReferenceInDraft ? "Attach issue from draft" : "Attach issue", systemImage: "number")
                }
                .buttonStyle(.bordered)
            }
        }
        .sheet(isPresented: Binding(
            get: { core.view.composer.issuePicker != nil },
            set: { if !$0 { core.update(.closeIssuePicker) } }
        )) {
            IssuePickerSheet(core: core, query: core.view.composer.issuePicker?.issuePickerQuery ?? "")
        }
    }

    @ViewBuilder
    private func attachedActions(_ composer: ComposerView) -> some View {
        #if os(iOS)
        if composer.workspaceRequired {
            Menu {
                Button("Current checkout") { core.update(.setWorkspaceMode(mode: "local")) }
                Button("New worktree") { core.update(.setWorkspaceMode(mode: "worktree")) }
            } label: {
                Label("Choose workspace", systemImage: "folder")
            }
            .buttonStyle(.borderedProminent)
        }
        #endif
        Menu("Issue options") {
            Button("Change issue") { open(fromDraft: false) }
            Button("Remove issue") { core.update(.detachIssue) }
            if composer.issueCanAssign {
                Toggle("Assign to me", isOn: Binding(
                    get: { composer.issueAssignToMe },
                    set: { core.update(.setAssignIssueToMe(assign: $0)) }
                ))
            }
        }
        .buttonStyle(.bordered)
    }

    private func open(fromDraft: Bool) {
        beforeOpening()
        core.update(.openIssuePicker(projectId: nil, fromDraft: fromDraft))
    }
}

private struct IssueResultLabel: View {
    let issue: IssueRowView

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text(issue.issueLabel).font(.callout.weight(.medium))
            Text([issue.issueSource, issue.issueState, issue.issueAssignees, issue.linkedThreadId == nil ? "" : "Linked thread"].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.footnote).foregroundStyle(.secondary)
        }
    }
}

private struct IssuePickerSheet: View {
    @ObservedObject var core: Core
    @State private var query: String
    @FocusState private var searchFocused: Bool

    init(core: Core, query: String) {
        self.core = core
        _query = State(initialValue: query)
    }

    private func search() {
        searchFocused = false
        core.update(.setIssuePickerQuery(query: query))
        core.update(.searchIssuePicker)
    }

    var body: some View {
        NavigationStack {
            if let picker = core.view.composer.issuePicker {
                List {
                    Section(picker.issuePickerProject) {
                        TextField("Search issues, #123, or a URL", text: $query)
                            .focused($searchFocused)
                            .autocorrectionDisabled()
                            .onSubmit(search)
                        Button("Search", action: search)
                    }
                    if picker.issuePickerLoading { ProgressView("Loading issues…") }
                    if let notice = picker.issuePickerNotice {
                        Text(notice).foregroundStyle(.secondary)
                    }
                    if picker.issuePickerRetry {
                        Button("Retry", action: search)
                    }
                    if let confirmation = picker.issuePickerConfirmation {
                        Section("Issue from another project") {
                            Text(confirmation)
                            Button("Attach to this thread") { core.update(.confirmOutsideIssue) }
                        }
                    } else {
                        ForEach(picker.issuePickerRows, id: \.issueId) { issue in
                            VStack(alignment: .leading, spacing: Space.s) {
                                IssueResultLabel(issue: issue)
                                if let id = issue.linkedThreadId {
                                    Button("Open thread") { core.update(.selectThread(threadId: id)) }
                                        .accessibilityHint(issue.linkedThreadTitle ?? "")
                                } else {
                                    Button("Attach") { core.update(.selectIssuePickerResult(issueId: issue.issueId)) }
                                        .accessibilityLabel("Attach \(issue.issueLabel)")
                                }
                            }
                        }
                        if picker.issuePickerMore {
                            Button("Load more") { core.update(.loadMoreIssuePicker) }
                                .disabled(picker.issuePickerLoading)
                        }
                    }
                }
                .navigationTitle("Attach issue")
                .toolbar {
                    Button("Close") { core.update(.closeIssuePicker) }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 480, minHeight: 440)
        #endif
    }
}

struct ThreadPullRequestControls: View {
    @ObservedObject var core: Core
    var showStatus = true
    var showSheet = true

    var body: some View {
        let thread = core.view.threadChrome
        Group {
            if !showStatus {
                Color.clear.frame(width: 0, height: 0)
            } else if let pr = thread?.pullRequestStatus {
                HStack {
                    if let url = URL(string: pr.prStatusUrl) { Link(pr.prStatusLabel, destination: url).lineLimit(1) }
                    if let checks = pr.prStatusChecks { Text(checks) }
                    if let review = pr.prStatusReview { Text(review) }
                    Menu("Actions") {
                        if pr.prStatusHasComments { Button("Send review to agent") { core.update(.handReviewCommentsToAgent) } }
                        if pr.prStatusFollowing { Button("Stop following") { core.update(.stopFollowingPullRequest) } }
                        if thread?.canCreatePullRequest == true { Button("Create pull request") { core.update(.preparePullRequest) } }
                    }
                }
            } else if thread?.canCreatePullRequest == true {
                Button("Create pull request") { core.update(.preparePullRequest) }
            }
        }
        .sheet(isPresented: Binding(
            get: { showSheet && core.view.threadChrome?.pullRequestSheet != nil },
            set: { if !$0 { core.update(.closePullRequestSheet) } }
        )) {
            if let sheet = core.view.threadChrome?.pullRequestSheet {
                VStack(alignment: .leading) {
                    Text("Create pull request").font(.headline)
                    Form {
                        if let repository = sheet.prSheetRepository { LabeledContent("Repository", value: repository) }
                        if let branch = sheet.prSheetBranch { Text("\(branch) → \(sheet.prSheetBase)") }
                        if let notice = sheet.prSheetNotice { Text(notice).foregroundStyle(.secondary) }
                        if let value = sheet.prSheetExistingUrl, let url = URL(string: value) {
                            Link("Open existing pull request", destination: url)
                        } else {
                            TextField("Title", text: field("title", \.prSheetTitle))
                            TextEditor(text: field("body", \.prSheetBody))
                                .accessibilityLabel("Description")
                                .frame(minHeight: 100)
                            if let ticket = sheet.prSheetLinkedTicket {
                                LabeledContent("Ticket", value: ticket)
                            } else if sheet.prSheetTicket != nil {
                                TextField("Ticket number (optional)", text: Binding(
                                    get: { core.view.thread?.pullRequestSheet?.prSheetTicket ?? "" },
                                    set: { core.update(.setPullRequestSheetField(field: "ticket", value: $0)) }
                                ))
                            }
                            if sheet.prSheetTemplates.count > 1 {
                                Picker("PR template", selection: Binding(
                                    get: { core.view.thread?.pullRequestSheet?.prSheetTemplate ?? "" },
                                    set: { core.update(.setPullRequestSheetField(field: "template", value: $0)) }
                                )) {
                                    if sheet.prSheetTemplate == nil { Text("Choose a template").tag("") }
                                    ForEach(sheet.prSheetTemplates, id: \.self) { Text($0).tag($0) }
                                }
                            }
                            if sheet.prSheetTicket != nil || sheet.prSheetLinkedTicket != nil {
                                Button(sheet.prSheetGenerating ? "Generating…" : "Generate with AI") {
                                    core.update(.generatePullRequestDraft)
                                }
                                .disabled(!sheet.prSheetCanGenerate)
                            }
                            if !sheet.prSheetBases.isEmpty {
                                Picker("Base branch", selection: field("base", \.prSheetBase)) {
                                    ForEach(sheet.prSheetBases, id: \.self) { Text($0).tag($0) }
                                }
                            }
                            if sheet.prSheetSupportsDraft {
                                Toggle("Draft", isOn: Binding(get: { core.view.thread?.pullRequestSheet?.prSheetDraft ?? false }, set: {
                                    core.update(.setPullRequestSheetField(field: "draft", value: $0 ? "true" : "false"))
                                }))
                            }
                            ForEach(sheet.prSheetFiles, id: \.prFilePath) { file in
                                Toggle(file.prFilePath, isOn: Binding(get: { file.prFileSelected }, set: { _ in
                                    core.update(.togglePullRequestFile(path: file.prFilePath))
                                }))
                            }
                        }
                    }
                    HStack {
                        Button("Close") { core.update(.closePullRequestSheet) }
                        Spacer()
                        if let step = sheet.prSheetProgress { Text(step).font(.caption).foregroundStyle(.secondary) }
                        if sheet.prSheetLoading { ProgressView().controlSize(.small) }
                        Button(sheet.prSheetFiles.contains(where: \.prFileSelected) ? "Commit, Push & Create PR" : "Create Pull Request") { core.update(.createPullRequest) }
                            .disabled(!sheet.prSheetCanCreate)
                    }
                }
                .padding()
                #if os(macOS)
                .frame(width: 560, height: 460)
                #endif
            }
        }
    }

    private func field(_ field: String, _ key: KeyPath<PullRequestSheetView, String>) -> Binding<String> {
        Binding(get: { core.view.thread?.pullRequestSheet?[keyPath: key] ?? "" },
                set: { core.update(.setPullRequestSheetField(field: field, value: $0)) })
    }
}

struct LinearProjectSettings: View {
    @ObservedObject var core: Core
    @State private var token = ""

    var body: some View {
        if let linear = core.view.settings.linearSettings {
            Section("Linear issue tracker") {
                if let account = linear.linearAccount { Text("Connected as \(account)") }
                if let notice = linear.linearNotice { Text(notice).foregroundStyle(.secondary) }
                SecureField("Personal API key", text: $token)
                Button(linear.linearConnected ? "Replace API key" : "Connect Linear") {
                    core.update(.connectIssueTracker(token: token))
                    token = ""
                }.disabled(token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                if linear.linearConnected {
                    Button("Disconnect Linear", role: .destructive) {
                        core.update(.connectIssueTracker(token: nil))
                    }
                }
                if !linear.linearTeams.isEmpty {
                    ForEach(core.view.settings.projects.filter { !$0.isScratch }, id: \.id) { project in
                        Picker(project.title, selection: Binding(get: { project.linearScope ?? "" }, set: { value in
                            core.update(.bindProjectIssueTracker(projectId: project.id, scope: value.isEmpty ? nil : value))
                        })) {
                            Text("No Linear team").tag("")
                            ForEach(linear.linearTeams, id: \.linearTeamKey) { team in
                                Text(team.linearTeamName).tag(team.linearTeamKey)
                            }
                        }
                    }
                }
            }
            .onChange(of: core.view.connection.activeEnvironmentId) { _, _ in token = "" }
        }
    }
}
