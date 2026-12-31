import App
import SwiftUI

struct IssueBrowser: View {
    @ObservedObject var core: Core
    var openThread: (String) -> Void = { _ in }
    var openPullRequest: ((String) -> Void)?
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var showingDetail = false
    @State private var restored = false
    @State private var query = ""
    @State private var integrations = false
    @State private var composing = false
    @State private var draft = NewIssueDraft()
    /// What is typed under each issue, until its comment lands.
    @State private var comments: [String: String] = [:]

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
            if page.issueCompose.available {
                Button("New Issue", systemImage: "plus") {
                    core.update(.newIssue(scope: draft.scope))
                    composing = true
                }
            }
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
        .sheet(isPresented: $composing) {
            NewIssueForm(core: core, draft: $draft) { composing = false }
        }
        .onChange(of: page.issueCompose.filed) { _, _ in
            composing = false
            draft = NewIssueDraft()
        }
        .onChange(of: page.issueWrite.commented) { _, _ in comments[page.issueWrite.commentedIssue] = nil }
        .onChange(of: page.issueProject) { _, _ in draft = NewIssueDraft() }
        .onAppear {
            query = page.issueQuery
            // Once: going back from the detail appears again with the issue
            // still selected, and `true` with nothing pushed would leave
            // later taps doing nothing.
            if !restored {
                restored = true
                showingDetail = page.issueSelected != nil
            }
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
                    if !page.issueWrite.states.isEmpty {
                        Menu("Change State") {
                            ForEach(page.issueWrite.states, id: \.name) { state in
                                Button(state.label) {
                                    core.update(.setIssueState(issueId: selected.issueId, state: state.name))
                                }
                            }
                        }
                        .fixedSize()
                        .disabled(page.issueWrite.sending)
                    }
                    if !page.issueWrite.error.isEmpty { Text(page.issueWrite.error).foregroundStyle(.red) }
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
                        if page.issueWrite.canComment { commentBox(selected.issueId) }
                    }
                }
                .padding(Space.l)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            ContentUnavailableView("Select an Issue", systemImage: "number")
        }
    }

    private func commentBox(_ id: String) -> some View {
        let text = Binding(get: { comments[id] ?? "" }, set: { comments[id] = $0 })
        return VStack(alignment: .leading, spacing: Space.s) {
            TextField("Leave a comment", text: text, axis: .vertical)
                .lineLimit(3...12)
                .textFieldStyle(.roundedBorder)
                .accessibilityLabel("Comment")
            Button("Comment") { core.update(.commentOnIssue(issueId: id, body: text.wrappedValue)) }
                .disabled(page.issueWrite.sending || text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        // Also here: on iPhone the pushed issue covers the page's own observer.
        .onChange(of: page.issueWrite.commented) { _, _ in comments[page.issueWrite.commentedIssue] = nil }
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

struct NewIssueDraft: Equatable {
    var title = ""
    var body = ""
    var template = ""
    var scope = ""
}

private struct NewIssueForm: View {
    @ObservedObject var core: Core
    @Binding var draft: NewIssueDraft
    let close: () -> Void

    private var form: IssueComposeView { core.view.issues.issueCompose }

    var body: some View {
        NavigationStack {
            Form {
                if form.scopes.count > 1 {
                    Picker("Repository", selection: Binding(
                        get: { form.scope },
                        set: { scope in
                            draft.scope = scope
                            draft.template = ""
                            core.update(.newIssue(scope: scope))
                        }
                    )) {
                        ForEach(form.scopes, id: \.self) { Text($0).tag($0) }
                    }
                }
                if form.loadingTemplates { ProgressView("Loading templates…") }
                if !form.templates.isEmpty {
                    Picker("Template", selection: Binding(get: { draft.template }, set: { start(from: $0) })) {
                        Text("None").tag("")
                        ForEach(form.templates, id: \.key) { Text($0.name).tag($0.key) }
                    }
                    if let about = form.templates.first(where: { $0.key == draft.template })?.about, !about.isEmpty {
                        Text(about).font(.footnote).foregroundStyle(.secondary)
                    }
                }
                TextField("Title", text: $draft.title)
                TextField("Description", text: $draft.body, axis: .vertical)
                    .lineLimit(6...16)
                if !form.error.isEmpty { Text(form.error).foregroundStyle(.red) }
            }
            .formStyle(.grouped)
            .navigationTitle("New Issue")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: close) }
                ToolbarItem(placement: .confirmationAction) {
                    Button(form.sending ? "Creating…" : "Create") {
                        core.update(.createIssue(title: draft.title, body: draft.body, scope: form.scope, template: draft.template))
                    }
                    .disabled(form.sending || draft.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 480, minHeight: 380)
        #endif
    }

    private func start(from key: String) {
        draft.template = key
        guard let template = form.templates.first(where: { $0.key == key }) else { return }
        draft.title = template.title
        draft.body = template.body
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
    var showAttachButton = true
    var showSheet = true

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
            } else if showAttachButton, composer.issueAvailable {
                Button {
                    open(fromDraft: composer.issueReferenceInDraft)
                } label: {
                    Label(composer.issueReferenceInDraft ? "Attach issue from draft" : "Attach issue", systemImage: "number")
                }
                .buttonStyle(.bordered)
                .disabled(composer.issueDisabledReason != nil)
                .help(composer.issueDisabledReason ?? "Attach an issue to this thread")
            }
        }
        .modifier(OptionalIssuePickerSheet(core: core, enabled: showSheet))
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

struct IssuePickerSheetHost: ViewModifier {
    @ObservedObject var core: Core

    func body(content: Content) -> some View {
        content.sheet(isPresented: Binding(
            get: { core.view.composer.issuePicker != nil },
            set: { if !$0 { core.update(.closeIssuePicker) } }
        )) {
            IssuePickerSheet(core: core, query: core.view.composer.issuePicker?.issuePickerQuery ?? "")
        }
    }
}

private struct OptionalIssuePickerSheet: ViewModifier {
    @ObservedObject var core: Core
    let enabled: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        if enabled {
            content.modifier(IssuePickerSheetHost(core: core))
        } else {
            content
        }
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
    var onInspectPr: (String) -> Void = { _ in }

    var body: some View {
        Group {
            if showStatus {
                ThreadWorkBar(core: core, onInspectPr: onInspectPr)
            }
            if showSheet {
                CreatePullRequestSheetHost(core: core)
            }
        }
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
