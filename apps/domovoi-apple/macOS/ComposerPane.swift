import App
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// What the menu bar asks of the composer: focus it, open one of its
/// popovers, confirm Full access. The composer on screen carries it out.
@MainActor
@Observable
final class ComposerCommands {
    static let shared = ComposerCommands()

    /// Bumped to put the cursor in the message field.
    var focusToken = 0
    /// The chip whose popover is open.
    var open: ComposerOption?
    /// Asking before the agent gets full access.
    var confirmFullAccess = false

    func focus() { focusToken &+= 1 }

    /// Opening the model picker always starts with the whole catalogue. Do
    /// this before it appears: changing it from `onAppear` let a recreated
    /// picker send an event, receive a new list and recreate itself again.
    func openModelPicker(core: Core) {
        let composer = core.view.composer
        if !composer.modelQuery.isEmpty { core.update(.setModelQuery(query: "")) }
        if composer.showHiddenModels { core.update(.setShowHiddenModels(show: false)) }
        open = .model
    }

    /// Full access asks first; the others switch at once.
    func setPermissions(_ mode: String, core: Core) {
        if mode == "full-access" {
            open = nil
            // After the popover has gone, so the dialog has a window.
            DispatchQueue.main.async { self.confirmFullAccess = true }
        } else {
            core.update(.setRuntimeMode(mode: mode))
        }
    }

    func togglePlan(core: Core) {
        core.update(.setInteractionMode(mode: core.view.composer.interactionMode == "plan" ? "default" : "plan"))
    }

    func stepEffort(_ delta: Int, core: Core) {
        if let value = ModeInfo.effort(core.view.composer, step: delta) { core.update(.selectEffort(value: value)) }
    }
}

/// The Mac composer: a floating glass panel in the reading column, with
/// the message field, chips for plan mode, effort, permissions and model
/// (each opening a popover), attachments, @ mentions, and one button that
/// is Send or Stop as the turn needs.
struct ComposerPane: View {
    @ObservedObject var core: Core
    @State private var text = ""
    /// Small pictures of the attached images, by attachment name.
    @State private var thumbnails: [String: NSImage] = [:]
    /// An image that couldn't be attached, shown under the field for a moment.
    @State private var attachError: String?
    @State private var dropTargeted = false
    @StateObject private var dictation = Dictation()
    @State private var showingLimits = false
    /// The text before dictation started: the transcript goes after it.
    @State private var dictationBase = ""
    private let commands = ComposerCommands.shared

    private var composer: ComposerView { core.view.composer }
    private var planning: Bool { composer.interactionMode == "plan" }
    private var typed: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if let delegates = core.view.page?.delegates, !delegates.isEmpty {
                DelegatesStrip(delegates: delegates, send: { core.update($0) }, open: { core.update(.selectThread(threadId: $0)) })
                    .padding(.horizontal, Space.s)
            }
            if let mention = composer.mention, !mention.items.isEmpty {
                mentions(mention)
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
            } else if !composer.skills.isEmpty {
                commandList(composer.skills, sigil: "$", pick: { core.update(.pickSkill(name: $0)) })
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
            } else if !composer.slashCommands.isEmpty {
                commandList(composer.slashCommands, sigil: "/", pick: { core.update(.pickSlashCommand(name: $0)) })
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
            }
            if composer.isNewThread, composer.issueChip != nil {
                IssueComposerControls(core: core, showAttachButton: false, showSheet: false)
            }
            panel
            if composer.isNewThread { place }
        }
        .padding(.horizontal, Space.gutter)
        .padding(.top, Space.xs)
        .padding(.bottom, Space.m)
        .frame(maxWidth: Space.column)
        .frame(maxWidth: .infinity)
        .animation(.snappy, value: composer.mention?.items.isEmpty ?? true)
        .animation(.snappy, value: composer.slashCommands.isEmpty)
        .animation(.snappy, value: composer.skills.isEmpty)
        // `/model` asks for the model picker.
        .onChange(of: composer.modelPickerRequested) { old, new in
            if new > old { commands.openModelPicker(core: core) }
        }
        .onChange(of: text) { _, value in
            if value != composer.draft { core.update(.setDraft(text: value)) }
        }
        .onChange(of: composer.draftRevision) { _, _ in reload() }
        .onChange(of: core.view.threadId) { _, newId in
            dictation.stop()
            reload()
            if let newId { ThreadHistory.shared.record(newId) }
            // A mouse click on a row focuses the composer itself; keyboard switches
            // keep focus in the sidebar, where Return or ⌘L moves it to the composer.
            if !SidebarFocus.isSidebarFirstResponder {
                commands.focus()
            }
        }
        .onDisappear { dictation.stop() }
        .background { ProjectWatcher(core: core, changed: reload) }
        .onChange(of: composer.attachments.map(\.name)) { _, names in
            thumbnails = thumbnails.filter { names.contains($0.key) }
        }
        .onAppear { reload() }
        .modifier(IssuePickerSheetHost(core: core))
        .task(id: attachError) {
            guard attachError != nil else { return }
            try? await Task.sleep(for: .seconds(4))
            attachError = nil
        }
        .confirmationDialog(ModeInfo.fullAccessTitle, isPresented: Binding(
            get: { commands.confirmFullAccess },
            set: { commands.confirmFullAccess = $0 }
        )) {
            Button("Allow Full Access", role: .destructive) { core.update(.setRuntimeMode(mode: "full-access")) }
        } message: {
            Text(ModeInfo.fullAccessMessage)
        }
    }

    // MARK: Panel

    @ViewBuilder
    private var promptSuggestion: some View {
        if let suggestion = composer.promptSuggestion, text.isEmpty, composer.mention == nil,
           composer.skills.isEmpty, composer.slashCommands.isEmpty {
            HStack(spacing: Space.xs) {
                Button("Use suggestion") { core.update(.acceptPromptSuggestion) }
                    .buttonStyle(.plain)
                    .font(TypeRole.meta.weight(.semibold))
                Text(suggestion)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                Spacer(minLength: 0)
                Button { core.update(.dismissPromptSuggestion) } label: {
                    Image(systemName: "xmark")
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss prompt suggestion")
            }
            .accessibilityElement(children: .contain)
        }
    }

    private var panel: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.panel, style: .continuous)
        return VStack(alignment: .leading, spacing: Space.s) {
            ProviderNotice(core: core)
            if !composer.attachments.isEmpty { attachments }
            promptSuggestion
            // Sizes itself to its text; starts flush with the + button.
            ComposerTextView(
                text: $text,
                placeholder: dictation.listening ? "Listening…" : (planning ? "Describe what to plan…" : composer.placeholder),
                focusToken: commands.focusToken,
                handleKey: handleKey,
                submit: send,
                takeImages: takeImages
            )
            if let problem = attachError ?? dictation.error {
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    Label(problem, systemImage: "exclamationmark.triangle.fill")
                        .font(TypeRole.meta)
                        .foregroundStyle(Tint.caution)
                    // Access was refused: the way to change that.
                    if dictation.needsSettings, attachError == nil,
                       let settings = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone") {
                        Link("Open System Settings", destination: settings).font(TypeRole.meta.weight(.semibold))
                    }
                }
                .transition(.opacity)
            }
            HStack(alignment: .center, spacing: Space.s) {
                attachButton
                stashMenu
                // A narrow window scrolls the chips instead of squeezing them.
                ScrollView(.horizontal, showsIndicators: false) {
                    chips.padding(.vertical, Space.xxs)
                }
                .scrollBounceBehavior(.basedOnSize)
                .fixedSize(horizontal: false, vertical: true)
                micButton
                actionButtons
            }
        }
        // The chips' own vertical padding (room for their glass) comes off
        // the bottom, so the + button sits as far from the bottom as the left.
        .padding([.horizontal, .top], Space.m)
        .padding(.bottom, Space.m - Space.xxs)
        .glassPanel(in: shape)
        .overlay {
            // A drag over the panel shows in its edge.
            shape
                .strokeBorder(Color.accentColor.opacity(dropTargeted ? 1 : 0), lineWidth: 2)
                .allowsHitTesting(false)
        }
        .onDrop(of: [.fileURL, .image], isTargeted: $dropTargeted, perform: drop)
        .animation(.snappy, value: planning)
        .animation(.snappy, value: composer.canStop)
        .animation(.snappy, value: composer.sending)
        .animation(.snappy, value: attachError)
        .animation(.snappy, value: dictation.error)
        .animation(.snappy, value: dropTargeted)
    }

    /// Dictation: speak instead of typing; the words land after what's typed.
    private var micButton: some View {
        Button {
            if !dictation.listening { dictationBase = text }
            dictation.toggle { transcript in
                let base = dictationBase
                let gap = base.isEmpty || base.hasSuffix(" ") || base.hasSuffix("\n") ? "" : " "
                text = base + gap + transcript
            }
        } label: {
            Image(systemName: dictation.listening ? "waveform" : "mic")
                .font(.callout)
                .foregroundStyle(dictation.listening ? Tint.danger : .secondary)
                .symbolEffect(.variableColor.iterative, isActive: dictation.listening)
                .frame(width: 28, height: 28)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(dictation.listening ? "Stop dictation" : "Dictate")
        .accessibilityLabel(dictation.listening ? "Stop Dictation" : "Dictate")
    }

    private var attachButton: some View {
        Button(action: pickImages) {
            Image(systemName: "plus")
                .font(.callout.weight(.semibold))
                .frame(width: 28, height: 28)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .glassChip(in: Circle())
        .help("Attach images (or paste or drop them)")
        .accessibilityLabel("Attach images")
        .contextMenu {
            Button("Choose Images…", action: pickImages)
            Button("Paste Image") { _ = takeImages(.general) }
                .disabled(!ImagePasteboard.hasImages(.general))
            Divider()
            stashItems
        }
    }

    private var stashItems: some View {
        StashMenuItems(stash: composer.stash, hasDraft: typed, stashDraft: stashDraft, update: { core.update($0) })
    }

    /// Drafts put aside, beside the + button once there are any.
    @ViewBuilder private var stashMenu: some View {
        if !composer.stash.isEmpty {
            Menu { stashItems } label: {
                HStack(spacing: Space.xxs) {
                    Image(systemName: "tray.full")
                    Text("\(composer.stash.count)").monospacedDigit()
                }
                .font(.callout)
                .foregroundStyle(.secondary)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Stashed drafts")
            .accessibilityLabel("Stashed drafts, \(composer.stash.count)")
        }
    }

    // MARK: Chips

    private var chips: some View {
        // One snapshot for the whole row: a chip's label is drawn later, in
        // the chip's own body, and must not read a newer view (another
        // model's shorter effort list) through `core.view`.
        let composer = composer
        let planning = composer.interactionMode == "plan"
        return Group {
            HStack(spacing: Space.xxs) {
                if composer.showsInteractionMode || planning {
                    ComposerChip(tint: planning ? Tint.plan : nil, help: planning ? "Leave plan mode (⇧⇥)" : "Plan first, then act (⇧⇥)", action: { commands.togglePlan(core: core) }) {
                        Image(systemName: "list.bullet.clipboard")
                        Text("Plan").lineLimit(1).fixedSize()
                        if planning { Image(systemName: "xmark").font(.caption2.weight(.semibold)) }
                    }
                    .accessibilityLabel("Plan first")
                    .accessibilityValue(planning ? "On" : "Off")
                    .accessibilityAddTraits(planning ? .isSelected : [])
                }

                let mode = composer.runtimeMode
                let label = composer.runtimeModes.first { $0.value == mode }?.label ?? mode
                ComposerChip(help: "Permissions: \(label)", action: { toggle(.permissions) }) {
                    Image(systemName: ModeInfo.permissionIcon(mode))
                        .foregroundStyle(mode == "full-access" ? AnyShapeStyle(Tint.caution) : AnyShapeStyle(.secondary))
                    Text(ModeInfo.permissionShort(mode, label: label)).lineLimit(1).fixedSize()
                }
                .popover(isPresented: shown(.permissions), arrowEdge: .top) { OptionPopover(core: core, option: .permissions) }
                .accessibilityLabel("Permissions")
                .accessibilityValue(label)

                ComposerChip(help: composer.selectedModel.map { "Model: \($0.label) (⌘⇧M)" } ?? "Model (⌘⇧M)", action: { toggle(.model) }) {
                    Image(systemName: "cpu")
                    Text(composer.selectedModel?.label ?? "Choose a model").lineLimit(1).fixedSize()
                }
                .popover(isPresented: shown(.model), arrowEdge: .top) { OptionPopover(core: core, option: .model) }
                .accessibilityLabel("Model")
                .accessibilityValue(composer.selectedModel?.label ?? "None")

                if !composer.efforts.isEmpty || !composer.traits.isEmpty {
                    // Values only: the label closure runs after this body.
                    let levels = composer.efforts.count
                    let index = composer.efforts.firstIndex { $0.value == composer.selectedEffort } ?? -1
                    let label = index >= 0 ? composer.efforts[index].label : nil
                    let hasEffort = levels > 0
                    ComposerChip(help: hasEffort ? "Reasoning effort and model options (⌘[ and ⌘])" : "Model options", action: { toggle(.effort) }) {
                        if hasEffort {
                            EffortMeter(levels: levels, selected: index)
                            Text(label ?? "Effort").lineLimit(1).fixedSize()
                        } else {
                            Image(systemName: "slider.horizontal.3")
                            Text("Options").lineLimit(1).fixedSize()
                        }
                    }
                    .popover(isPresented: shown(.effort), arrowEdge: .top) { OptionPopover(core: core, option: .effort) }
                    .accessibilityLabel("Effort")
                    .accessibilityValue(label ?? "Default")
                }

                if !composer.limitsChip.isEmpty {
                    // An account window nearly used up: which, and when it refills.
                    ComposerChip(help: "Usage limits", action: { showingLimits.toggle() }) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Tint.caution)
                        Text(composer.limitsChip).lineLimit(1).fixedSize()
                    }
                    .popover(isPresented: $showingLimits, arrowEdge: .top) {
                        ComposerLimitsPopover(windows: composer.limits) {
                            showingLimits = false
                            core.update(.showRoute(route: "limits"))
                        }
                    }
                    .accessibilityLabel("Usage limits")
                    .accessibilityValue(composer.limitsChip)
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Where a new thread works, in a quiet line under the panel: the project,
    /// and its checkout, a worktree or a pull request's.
    private var place: some View {
        HStack(spacing: Space.xs) {
            ProjectChip(core: core)
            if !composer.prWorktree.isEmpty {
                // Checked out from a pull request: the thread works there.
                HStack(spacing: Space.tight) {
                    Image(systemName: "arrow.triangle.pull")
                    Text(composer.prWorktree).lineLimit(1).fixedSize()
                }
                .font(.callout)
                .foregroundStyle(.secondary)
                .padding(.horizontal, Space.s)
                .frame(minHeight: 28)
                .help("The thread works in this pull request's worktree")
            } else {
                ComposerChip(help: "Where the thread works", action: { toggle(.workspace) }) {
                    if composer.workspaceMode == "existing_worktree" {
                        let selected = composer.existingWorktrees.first { $0.path == composer.existingWorktreePath }
                        let label = selected.map { ($0.branch.isEmpty || $0.detached) ? "detached" : $0.branch } ?? "pick"
                        Image(systemName: "square.stack.3d.up")
                        Text("Existing · \(label)").lineLimit(1).fixedSize()
                    } else if composer.workspaceMode == "worktree" {
                        Image(systemName: "arrow.triangle.branch")
                        Text("Worktree · \(composer.baseBranch ?? "HEAD")").lineLimit(1).fixedSize()
                    } else {
                        Image(systemName: "folder")
                        Text(composer.workspaceRequired ? "Choose workspace" : "Current checkout").lineLimit(1).fixedSize()
                    }
                }
                .popover(isPresented: shown(.workspace), arrowEdge: .top) { OptionPopover(core: core, option: .workspace) }
            }
            if composer.issueAvailable, composer.issueChip == nil, composer.prWorktree.isEmpty {
                let disabledReason = composer.issueDisabledReason
                let label = composer.issueReferenceInDraft ? "Attach issue from draft" : "Attach issue"
                ComposerChip(help: disabledReason ?? "Attach an issue to this thread") {
                    core.update(.openIssuePicker(projectId: nil, fromDraft: composer.issueReferenceInDraft))
                } content: {
                    Image(systemName: "number")
                    Text(label).lineLimit(1).fixedSize()
                }
                .disabled(disabledReason != nil)
                .accessibilityLabel(label)
                .accessibilityHint(disabledReason ?? "")
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Space.xs)
    }

    private func toggle(_ option: ComposerOption) {
        if commands.open != option, option == .model {
            commands.openModelPicker(core: core)
        } else {
            commands.open = commands.open == option ? nil : option
        }
    }

    private func shown(_ option: ComposerOption) -> Binding<Bool> {
        Binding(
            get: { commands.open == option },
            set: { if !$0, commands.open == option { commands.open = nil } }
        )
    }

    /// Send, a spinner while it goes out, or Stop while a turn runs; with
    /// text typed during a turn, Send (it queues) beside a small Stop.
    @ViewBuilder private var actionButtons: some View {
        HStack(spacing: Space.s) {
            if composer.canStop {
                Button { core.update(.interrupt) } label: {
                    Image(systemName: "stop.fill")
                        .font(typed ? .caption2 : .callout)
                        .foregroundStyle(.white)
                        .frame(width: typed ? 22 : 28, height: typed ? 22 : 28)
                        .background(Circle().fill(Tint.danger))
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .help("Stop (⌘.)")
                .accessibilityLabel("Stop")
                .transition(.scale.combined(with: .opacity))
            }
            if composer.canForceStop {
                // The agent didn't stop when asked: end the turn anyway.
                Button { core.update(.forceStop) } label: {
                    Text("Force Stop")
                        .font(TypeRole.meta.weight(.semibold))
                        .foregroundStyle(Tint.danger)
                        .padding(.horizontal, Space.s)
                        .frame(height: 24)
                        .background(Capsule().strokeBorder(Tint.danger.opacity(0.6)))
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("End the turn even though the agent hasn't stopped")
                .transition(.scale.combined(with: .opacity))
            }
            if composer.canSteer, typed {
                // Into the turn under way, rather than after it.
                Button(action: steer) {
                    Label("Send Now", systemImage: "arrow.turn.down.right")
                        .font(TypeRole.meta.weight(.semibold))
                        .padding(.horizontal, Space.s)
                        .frame(height: 24)
                        .background(Capsule().strokeBorder(Color.accentColor.opacity(0.6)))
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
                .keyboardShortcut(.return, modifiers: .command)
                .help("Send into the turn under way (⌘↩)")
                .transition(.scale.combined(with: .opacity))
            }
            if !composer.canStop || typed {
                Button(action: send) {
                    Group {
                        if composer.sending {
                            ProgressView().controlSize(.small).tint(.white)
                        } else {
                            Image(systemName: "arrow.up").font(.callout.weight(.bold))
                        }
                    }
                    .foregroundStyle(.white)
                    .frame(width: 28, height: 28)
                    .background(Circle().fill(Color.accentColor))
                    .contentShape(Circle())
                    .opacity(composer.canSend || composer.sending ? 1 : 0.35)
                }
                .buttonStyle(.plain)
                .disabled(!composer.canSend)
                .help(composer.canStop ? "Send after this turn (↩)" : "Send (↩)")
                .accessibilityLabel(composer.sending ? "Sending" : (composer.canStop || composer.queuesOffline) ? "Queue message" : composer.issueChip != nil ? "Start thread" : "Send")
                .transition(.scale.combined(with: .opacity))
            }
        }
    }

    // MARK: Attachments

    private var attachments: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s) {
                ForEach(composer.attachments, id: \.id) { a in
                    HStack(spacing: Space.s) {
                        Group {
                            if let image = thumbnails[a.name] {
                                Image(nsImage: image).resizable().scaledToFill()
                            } else {
                                Image(systemName: "photo").foregroundStyle(.secondary)
                            }
                        }
                        .frame(width: 28, height: 28)
                        .clipShape(RoundedRectangle(cornerRadius: Radius.chip - 2, style: .continuous))
                        VStack(alignment: .leading, spacing: 0) {
                            Text(a.name).lineLimit(1)
                            Text(a.sizeLabel).foregroundStyle(.secondary)
                        }
                        if a.uploading {
                            ProgressView().controlSize(.mini)
                        } else {
                            Button { core.update(.removeAttachment(id: a.id)) } label: { Image(systemName: "xmark.circle.fill") }
                                .buttonStyle(.iconCompact)
                                .help("Remove")
                                .accessibilityLabel("Remove \(a.name)")
                        }
                    }
                    .font(.caption)
                    .padding(Space.xs)
                    .padding(.trailing, Space.xs)
                    .cardSurface(Radius.chip + 2)
                }
            }
        }
    }

    // MARK: Mentions

    private func mentions(_ mention: MentionView) -> some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            ForEach(Array(mention.items.enumerated()), id: \.offset) { index, item in
                Button { core.update(.pickMention(id: item.id)) } label: {
                    HStack(spacing: Space.s) {
                        if let look = item.mentionLook {
                            BotPicture(look: look, size: 16)
                        } else {
                            Image(systemName: item.symbol)
                                .foregroundStyle(item.kind == "model" ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                                .frame(width: 16)
                        }
                        Text(item.label)
                        Text(item.detail).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                        Spacer(minLength: 0)
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(item.spokenLabel)
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.tight)
                    .contentShape(Rectangle())
                    .hoverHighlight(Radius.chip, active: index == Int(mention.highlighted))
                }
                .buttonStyle(.plain)
            }
            Text("↑↓ choose · ↩ or ⇥ insert · esc close")
                .font(.caption2)
                .foregroundStyle(.tertiary)
                .padding(.horizontal, Space.s)
                .padding(.top, Space.xxs)
        }
        .font(.callout)
        .padding(Space.xs)
        .mevGlassCard(cornerRadius: Radius.card)
    }

    /// Commands for a draft that is `/` and a word (or skills for `$` and a
    /// word); ⇥ or ↩ takes the first.
    private func commandList(_ list: [SlashCommandView], sigil: String, pick: @escaping (String) -> Void) -> some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            ForEach(Array(list.enumerated()), id: \.offset) { index, command in
                Button { pick(command.name) } label: {
                    HStack(spacing: Space.s) {
                        Text("\(sigil)\(command.name)").font(.callout.monospaced())
                        if !command.hint.isEmpty {
                            Text(command.hint).font(.callout.monospaced()).foregroundStyle(.tertiary)
                        }
                        if !command.description.isEmpty {
                            Text(command.description).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer(minLength: 0)
                        if command.isBuiltin {
                            Image(systemName: "app.badge")
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                                .help("Domovoi's own command")
                        }
                    }
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.tight)
                    .contentShape(Rectangle())
                    .hoverHighlight(Radius.chip, active: index == 0)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(sigil)\(command.name)\(command.isBuiltin ? ", built in" : "")")
                .accessibilityHint(command.description)
            }
            Text("⇥ or ↩ insert the first · keep typing to narrow")
                .font(.caption2)
                .foregroundStyle(.tertiary)
                .padding(.horizontal, Space.s)
                .padding(.top, Space.xxs)
        }
        .font(.callout)
        .padding(Space.xs)
        .mevGlassCard(cornerRadius: Radius.card)
    }

    // MARK: Actions

    private func reload() {
        text = composer.draft
    }

    private func stashDraft() {
        dictation.stop()
        if text != composer.draft { core.update(.setDraft(text: text)) }
        core.update(.stashDraft)
    }

    private func steer() {
        dictation.stop()
        core.update(.setDraft(text: text))
        core.update(.steer)
    }

    private func send() {
        guard composer.canSend else { return }
        dictation.stop()
        core.update(.setDraft(text: text))
        core.update(.send)
    }

    private func handleKey(_ key: ComposerKey) -> Bool {
        if composer.mention == nil, let first = composer.skills.first, key == .tab || key == .returnKey {
            core.update(.pickSkill(name: first.name))
            return true
        }
        if composer.mention == nil, let first = composer.slashCommands.first, key == .tab || key == .returnKey {
            core.update(.pickSlashCommand(name: first.name))
            return true
        }
        if text.isEmpty, composer.promptSuggestion != nil, key == .tab {
            core.update(.acceptPromptSuggestion)
            return true
        }
        if let mention = composer.mention, !mention.items.isEmpty {
            switch key {
            case .up:
                core.update(.moveMention(delta: -1))
                return true
            case .down:
                core.update(.moveMention(delta: 1))
                return true
            case .tab, .returnKey:
                core.update(.setDraft(text: text))
                core.update(.pickMention(id: ""))
                return true
            case .escape:
                core.update(.dismissMention)
                return true
            case .backtab, .upAtStart, .downAtEnd:
                break
            }
        }
        switch key {
        case .backtab:
            guard composer.showsInteractionMode || planning else { return false }
            commands.togglePlan(core: core)
            return true
        case .escape:
            if commands.open != nil {
                commands.open = nil
                return true
            }
            if text.isEmpty, composer.promptSuggestion != nil {
                core.update(.dismissPromptSuggestion)
                return true
            }
            return false
        case .upAtStart, .downAtEnd:
            // The thread's earlier messages, as a shell's history (no list open).
            guard composer.mention == nil, composer.slashCommands.isEmpty, composer.skills.isEmpty, core.view.threadId != nil else { return false }
            if text != composer.draft { core.update(.setDraft(text: text)) }
            core.update(.recallPrompt(delta: key == .upAtStart ? -1 : 1))
            return true
        default:
            return false
        }
    }

    private func pickImages() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        panel.message = "Choose images to attach"
        if panel.runModal() == .OK {
            for url in panel.urls {
                Task { await attach({ try? Data(contentsOf: url) }, name: url.lastPathComponent) }
            }
        }
    }

    /// Images pasted into or dropped on the field.
    private func takeImages(_ board: NSPasteboard) -> Bool {
        let images = ImagePasteboard.read(board)
        for image in images {
            Task { await attach(image.data, name: image.name) }
        }
        return !images.isEmpty
    }

    private func drop(_ providers: [NSItemProvider]) -> Bool {
        let usable = providers.filter {
            $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) || $0.hasItemConformingToTypeIdentifier(UTType.image.identifier)
        }
        guard !usable.isEmpty else { return false }
        for provider in usable {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                _ = provider.loadObject(ofClass: URL.self) { url, _ in
                    guard let url else { return }
                    Task { @MainActor in await attach({ try? Data(contentsOf: url) }, name: url.lastPathComponent) }
                }
            } else {
                let name = provider.suggestedName ?? "image"
                _ = provider.loadDataRepresentation(for: .image) { data, _ in
                    Task { @MainActor in await attach({ data }, name: name) }
                }
            }
        }
        return true
    }

    /// Reads and scales the image away from the main thread, then adds it.
    private func attach(_ load: @escaping @Sendable () -> Data?, name: String) async {
        let policy = ImageUploadPolicy(composer.uploadPolicy)
        let result = await Task.detached(priority: .userInitiated) {
            guard let data = load() else { return Result<ImageAttachment, ImagePreparationError>.failure(.notAnImage) }
            return ImageAttachment.prepare(data, name: name, policy: policy)
        }.value
        let prepared: ImageAttachment
        switch result {
        case .success(let ready): prepared = ready
        case .failure(let error):
            attachError = "“\(name)” \(error.message)"
            return
        }
        let unique = uniqueName(prepared.name)
        if let thumbnail = prepared.thumbnail {
            thumbnails[unique] = NSImage(cgImage: thumbnail, size: .zero)
        }
        core.update(.addAttachment(name: unique, mimeType: prepared.mimeType, sizeBytes: UInt64(prepared.data.count), bytes: [UInt8](prepared.data)))
    }

    /// The name, numbered when an attachment already has it (thumbnails
    /// are kept by name).
    private func uniqueName(_ name: String) -> String {
        let taken = Set(composer.attachments.map(\.name)).union(thumbnails.keys)
        guard taken.contains(name) else { return name }
        let stem = (name as NSString).deletingPathExtension
        let ext = (name as NSString).pathExtension
        var n = 2
        while taken.contains(ext.isEmpty ? "\(stem) \(n)" : "\(stem) \(n).\(ext)") { n += 1 }
        return ext.isEmpty ? "\(stem) \(n)" : "\(stem) \(n).\(ext)"
    }
}

/// Reloads the draft when the new thread's project changes. A view of its
/// own, so the composer doesn't redraw on every sidebar change.
private struct ProjectWatcher: View {
    @ObservedObject var core: Core
    let changed: () -> Void

    var body: some View {
        Color.clear.onChange(of: core.view.sidebar.selectedProjectId) { _, _ in changed() }
    }
}

/// A control in the composer's row: quiet text with an icon, in `tint` when
/// the choice needs noticing. Never filled: the surface stays neutral.
struct ComposerChip<Content: View>: View {
    @Environment(\.isEnabled) private var isEnabled
    var tint: Color?
    let help: String
    let action: () -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.tight) { content() }
                .font(.callout)
                .lineLimit(1)
                .foregroundStyle(tint.map { AnyShapeStyle($0) } ?? AnyShapeStyle(.secondary))
                .opacity(isEnabled ? 1 : 0.45)
                .padding(.horizontal, Space.s)
                .frame(minHeight: 28)
                .contentShape(Capsule())
                .modifier(ChipHover(enabled: isEnabled))
        }
        .buttonStyle(.plain)
        .help(help)
    }
}

private struct ChipHover: ViewModifier {
    let enabled: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        if enabled {
            content.hoverHighlight(14)
        } else {
            content
        }
    }
}

/// The project a new thread starts in, when there is more than one.
private struct ProjectChip: View {
    @ObservedObject var core: Core
    @Environment(\.openSettings) private var openSettings
    @State private var open = false

    private var sidebar: SidebarView { core.view.sidebar }

    var body: some View {
        let all = sidebar.allProjects.filter { !$0.isScratch }
        if all.count > 1 {
            let current = all.first { $0.id == sidebar.selectedProjectId }
            ComposerChip(help: "Project", action: { open.toggle() }) {
                if let current { ProjectIconTile(icon: current.icon, size: 16, core: core) }
                Text(current?.title ?? "Project").lineLimit(1)
            }
            .layoutPriority(-1)
            .popover(isPresented: $open, arrowEdge: .top) {
                // Its own view: its search and focus start fresh on each open.
                ProjectPicker(
                    core: core,
                    visible: sidebar.projects,
                    hidden: sidebar.hiddenProjects,
                    selectedId: sidebar.selectedProjectId,
                    manage: {
                        open = false
                        SettingsTab.shared.selection = SettingsSectionKind.projects.rawValue
                        openSettings()
                    }
                ) { project in
                    core.update(.newThread(projectId: project.id))
                    open = false
                }
            }
        }
    }
}

/// The project chip's popover: a search field over a scrolling list with
/// pinned ordering, hidden-project reveal on search/toggle, and keyboard navigation.
private struct ProjectPicker: View {
    let core: Core
    let visible: [SidebarProjectView]
    let hidden: [SidebarProjectView]
    let selectedId: String?
    let manage: () -> Void
    let pick: (SidebarProjectView) -> Void
    @State private var query = ""
    @State private var showHidden = false
    @State private var highlighted = 0
    @FocusState private var searchFocused: Bool

    private var searching: Bool { !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private var hiddenCount: Int { hidden.filter { !$0.isScratch }.count }

    private var matches: [SidebarProjectView] {
        ProjectPickerFilter.items(
            visible: visible,
            hidden: hidden,
            query: query,
            showHidden: showHidden,
            includeScratch: false
        )
    }

    var body: some View {
        let matches = matches
        VStack(alignment: .leading, spacing: Space.xs) {
            OptionHeader("Project", "folder").padding(.horizontal, Space.s)
            TextField("Search projects", text: $query)
                .textFieldStyle(.roundedBorder)
                .focused($searchFocused)
                .onKeyPress(.upArrow) {
                    guard !matches.isEmpty else { return .ignored }
                    highlighted = max(0, highlighted - 1)
                    return .handled
                }
                .onKeyPress(.downArrow) {
                    guard !matches.isEmpty else { return .ignored }
                    highlighted = min(matches.count - 1, highlighted + 1)
                    return .handled
                }
                .onSubmit {
                    let index = min(max(0, highlighted), max(0, matches.count - 1))
                    guard matches.indices.contains(index) else { return }
                    Platform.selectionChanged()
                    pick(matches[index])
                }
                .onChange(of: query) { _, _ in highlighted = 0 }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.xxs) {
                        ForEach(Array(matches.enumerated()), id: \.element.id) { index, project in
                            Button {
                                Platform.selectionChanged()
                                pick(project)
                            } label: {
                                ProjectPickerRow(
                                    core: core,
                                    project: project,
                                    selected: project.id == selectedId,
                                    iconSize: 18,
                                    compact: true
                                )
                                .padding(.horizontal, Space.s)
                                .padding(.vertical, Space.tight)
                                .hoverHighlight(Radius.chip, active: index == highlighted)
                            }
                            .buttonStyle(.plain)
                            .id(project.id)
                            .help(project.workspaceRoot)
                        }
                        if matches.isEmpty {
                            Text(searching ? "No matching projects" : "No visible projects")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, Space.s)
                                .padding(.vertical, Space.tight)
                        }
                    }
                }
                .onChange(of: highlighted) { _, idx in
                    if matches.indices.contains(idx) {
                        proxy.scrollTo(matches[idx].id)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: 300)
            .fixedSize(horizontal: false, vertical: true)
            Divider()
            HStack(spacing: Space.s) {
                if !searching && hiddenCount > 0 {
                    Button(showHidden ? "Hide Hidden" : "Show \(hiddenCount) Hidden") {
                        showHidden.toggle()
                        highlighted = 0
                    }
                    .buttonStyle(.borderless)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
                Spacer()
                Button("Manage…", action: manage)
                    .buttonStyle(.borderless)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, Space.xs)
        }
        .padding(Space.s)
        .frame(width: 290)
        .onAppear {
            if let idx = matches.firstIndex(where: { $0.id == selectedId }) {
                highlighted = idx
            }
            searchFocused = true
        }
    }
}

/// A chip's popover: the shared option views, sized for a pointer.
private struct OptionPopover: View {
    @ObservedObject var core: Core
    let option: ComposerOption
    private let commands = ComposerCommands.shared

    private var composer: ComposerView { core.view.composer }

    @ViewBuilder var body: some View {
        if option == .model {
            MacModelList(
                composer: composer,
                update: { core.update($0) },
                select: { model in choose(model) },
                focusSearch: true
            )
            .frame(width: 360, height: 480)
        } else {
            scrollList
                .frame(width: 360)
                .frame(maxHeight: 480)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var scrollList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: Space.m) {
                // Its own view: reading the thread here would redraw the whole
                // popover (hundreds of model rows) on every streamed token.
                if option != .workspace { WorkingNote(core: core) }
                switch option {
                case .effort:
                    if !composer.efforts.isEmpty {
                        EffortPicker(composer: composer) { core.update(.selectEffort(value: $0)) }
                    }
                    if !composer.traits.isEmpty {
                        TraitControls(traits: composer.traits) { core.update(.setModelOption(id: $0, value: $1)) }
                    }
                case .permissions:
                    PermissionCards(composer: composer) { commands.setPermissions($0, core: core) }
                case .model:
                    EmptyView()
                case .plan where composer.showsInteractionMode || composer.interactionMode == "plan":
                    PlanCard(on: composer.interactionMode == "plan") { commands.togglePlan(core: core) }
                case .plan:
                    EmptyView()
                case .workspace:
                    workspace
                }
            }
            .padding(Space.l)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private func choose(_ model: ModelOption) {
        if let service = model.modelServiceId, let revision = model.modelServiceRevision {
            core.update(.selectModelService(instanceId: model.instanceId, model: model.model, serviceId: service, serviceRevision: revision))
        } else {
            core.update(.selectModel(instanceId: model.instanceId, model: model.model))
        }
        commands.open = nil
    }

    private var workspace: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            OptionHeader("Workspace", "folder")
            row("Current checkout", detail: "Works in the project's folder as it is.", icon: "folder", chosen: composer.workspaceMode == "local") {
                core.update(.setWorkspaceMode(mode: "local"))
            }
            row("New worktree", detail: "A separate checkout on its own branch, so this one stays untouched.", icon: "arrow.triangle.branch", chosen: composer.workspaceMode == "worktree") {
                core.update(.setWorkspaceMode(mode: "worktree"))
            }
            row("Existing worktree", detail: "Work inside a checkout that already exists.", icon: "square.stack.3d.up", chosen: composer.workspaceMode == "existing_worktree") {
                core.update(.setWorkspaceMode(mode: "existing_worktree"))
            }
            if composer.workspaceMode == "existing_worktree" {
                OptionHeader("Choose worktree", "square.stack.3d.up").padding(.top, Space.s)
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(composer.existingWorktrees, id: \.path) { wt in
                        let name = (wt.branch.isEmpty || wt.detached) ? "detached" : wt.branch
                        Button {
                            core.update(.setExistingWorktree(path: wt.path, branch: (wt.branch.isEmpty || wt.detached) ? nil : wt.branch))
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(name).font(TypeRole.mono).lineLimit(1)
                                    Text(wt.path).font(TypeRole.metaSmall).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                                }
                                Spacer()
                                if wt.path == composer.existingWorktreePath { Image(systemName: "checkmark").foregroundStyle(.tint) }
                            }
                            .padding(.horizontal, Space.m)
                            .padding(.vertical, Space.s)
                            .contentShape(Rectangle())
                            .hoverHighlight(Radius.chip)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            if composer.workspaceMode == "worktree", !composer.branches.isEmpty {
                OptionHeader("Start from", "arrow.triangle.branch").padding(.top, Space.s)
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(composer.branches, id: \.self) { branch in
                        Button { core.update(.setBaseBranch(branch: branch)) } label: {
                            HStack {
                                Text(branch).font(TypeRole.mono).lineLimit(1)
                                Spacer()
                                if branch == composer.baseBranch { Image(systemName: "checkmark").foregroundStyle(.tint) }
                            }
                            .padding(.horizontal, Space.m)
                            .padding(.vertical, Space.s)
                            .contentShape(Rectangle())
                            .hoverHighlight(Radius.chip)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .cardSurface()
            }
        }
    }

    private func row(_ title: String, detail: String, icon: String, chosen: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.m) {
                Image(systemName: icon).foregroundStyle(chosen ? Color.accentColor : .secondary).frame(width: 28)
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(title).font(.body.weight(chosen ? .semibold : .regular))
                    Text(detail).font(TypeRole.meta).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: Space.s)
                if chosen { Image(systemName: "checkmark").foregroundStyle(.tint).fontWeight(.semibold) }
            }
            .padding(Space.m)
            .contentShape(Rectangle())
            .cardSurface(tint: chosen ? .accentColor : nil)
        }
        .buttonStyle(.plain)
    }
}
