import App
import SwiftUI

struct ApprovalBar: View {
    @ObservedObject var core: Core
    let requests: [RequestView]
    @State private var showing: RequestView?
    @State private var contentHeight: CGFloat?
    #if os(iOS)
    @Environment(\.verticalSizeClass) private var verticalSize
    #endif

    /// Requests already announced, so each buzzes only when it arrives.
    @MainActor private static var announced: Set<String> = []

    /// Tall enough for a question form, never most of a landscape phone
    /// (Show All opens the whole request).
    private var maxHeight: CGFloat {
        #if os(iOS)
        if verticalSize == .compact { return 150 }
        #endif
        return requests.contains { !$0.questions.isEmpty } ? 480 : 320
    }

    var body: some View {
        ScrollView {
            VStack(spacing: Space.m) {
                ForEach(requests, id: \.id) { request in
                    if request.kind == "user_input", !request.questions.isEmpty {
                        QuestionForm(core: core, request: request)
                    } else if request.kind == "user_input" {
                        question(request)
                    } else {
                        // Side by side where there is room; on a phone (or with large
                        // text) the prompt gets the full width and the buttons a row.
                        ViewThatFits(in: .horizontal) {
                            HStack(alignment: .top, spacing: Space.m) {
                                prompt(request)
                                Spacer(minLength: Space.m)
                                buttons(request)
                            }
                            .frame(minWidth: 620)
                            VStack(alignment: .leading, spacing: Space.m) {
                                prompt(request)
                                HStack(spacing: Space.s) { buttons(request, stretch: true) }
                            }
                        }
                    }
                }
            }
            .padding(Space.l)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
        // Fit the rows when they fit, and scroll longer stacks above the composer.
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: min(contentHeight ?? maxHeight, maxHeight))
        // The composer's shape and side inset: the two stack as one.
        .glassPanel(in: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous), tint: Tint.caution.opacity(0.25))
        .padding(.horizontal, Space.s)
        .padding(.top, Space.xs)
        // Once per request: a new one buzzes (and is announced), coming back
        // to a thread whose request was already seen doesn't.
        .onChange(of: requests.map(\.id), initial: true) { _, ids in
            let new = ids.filter { !Self.announced.contains($0) }
            guard !new.isEmpty else { return }
            Self.announced.formUnion(new)
            Platform.needsAttention()
            AccessibilityNotification.Announcement("The agent needs your answer").post()
        }
        .sheet(item: Binding(get: { showing.map(IdentifiedRequest.init) }, set: { showing = $0?.request })) { shown in
            NavigationStack {
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.m) {
                        Text(shown.request.prompt).font(shown.request.kind == "command" ? .system(.body, design: .monospaced) : .body).textSelection(.enabled)
                        if let detail = shown.request.detail { Text(detail).font(.callout).foregroundStyle(.secondary).textSelection(.enabled) }
                        ForEach(shown.request.files, id: \.path) { file in
                            approvalFileRow(file)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.l)
                }
                .navigationTitle(kindLabel(shown.request.kind))
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showing = nil } } }
            }
            #if os(macOS)
            .frame(minWidth: 520, idealWidth: 640, minHeight: 320, idealHeight: 480)
            #endif
            .presentationDetents([.medium, .large])
        }
    }

    private func approvalFileRow(_ file: DiffFileView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text(file.path).font(TypeRole.monoSmall.weight(.semibold))
            Group {
                #if os(macOS)
                DiffFileBody(file: file, maxHeight: 280, showStickyHunk: false)
                #else
                DiffFileBody(file: file)
                #endif
            }
            .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        }
    }

    /// A question the agent asked: answered by the next message.
    private func question(_ request: RequestView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Image(systemName: "questionmark.bubble.fill").font(IconRole.row).foregroundStyle(Tint.question).iconColumn().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.tight) {
                Text("Question").font(TypeRole.note.bold()).foregroundStyle(.secondary)
                Text(request.prompt).font(.callout).textSelection(.enabled)
                if let detail = request.detail { Text(detail).font(TypeRole.note).foregroundStyle(.secondary) }
                Text("Answer in the message box below.").font(TypeRole.note).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            Button("Skip") { core.update(.respond(requestId: request.id, decision: "decline")) }
                .glassButton()
        }
        .accessibilityElement(children: .contain)
    }

    private func prompt(_ request: RequestView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Image(systemName: "hand.raised.fill").font(IconRole.row).foregroundStyle(Tint.caution).iconColumn().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(kindLabel(request.kind)).font(TypeRole.note.bold()).foregroundStyle(.secondary)
                Text(request.prompt)
                    .font(request.kind == "command" ? TypeRole.stepMono : .callout)
                    .lineLimit(6)
                    .selectable(limited: true)
                if let detail = request.detail {
                    Text(detail).font(TypeRole.note).foregroundStyle(.secondary).lineLimit(3)
                }
                if !request.files.isEmpty {
                    // An edit: what it would change, before saying yes.
                    Button { showing = request } label: { Text("Review Changes (^[\(request.files.count) file](inflect: true))").tapTarget() }
                        .font(TypeRole.note.weight(.semibold))
                        .buttonStyle(.borderless)
                } else if request.prompt.count > 240 || request.prompt.filter({ $0 == "\n" }).count > 5 || (request.detail?.count ?? 0) > 160 {
                    Button { showing = request } label: { Text("Show All").tapTarget() }.font(TypeRole.note).buttonStyle(.borderless)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func buttons(_ request: RequestView, stretch: Bool = false) -> some View {
        let width: CGFloat? = stretch ? .infinity : nil
        Button {
            Platform.answered(false)
            core.update(.respond(requestId: request.id, decision: "decline"))
        } label: { Text("Decline").frame(maxWidth: width) }
            .glassButton()
        Button {
            Platform.answered(true)
            core.update(.respond(requestId: request.id, decision: "acceptForSession"))
        } label: { Text(stretch ? (request.sessionLabel.hasSuffix("Thread") ? "Thread" : "Session") : request.sessionLabel).frame(maxWidth: width) }
            .glassButton()
            .accessibilityLabel(request.sessionLabel)
        // ⌘↩, not plain Return: a Return meant for somewhere else (focus
        // in the transcript, say) must never approve a command.
        Button {
            Platform.answered(true)
            core.update(.respond(requestId: request.id, decision: "accept"))
        } label: { Text("Allow").fontWeight(.semibold).frame(maxWidth: width) }
            .glassButton(prominent: true)
            .keyboardShortcut(.return, modifiers: .command)
            .help("Allow (⌘↩)")
    }

    private func kindLabel(_ kind: String) -> String {
        switch kind {
        case "user_input": return "Question"
        case "command": return "Run command"
        case "file-change": return "Edit files"
        case "file-read": return "Read files"
        default: return "Permission"
        }
    }
}

/// A question the agent asked with options: one choice (or several) per
/// question, or an answer of your own; Submit sends them, Skip leaves it.
/// Answers picked or typed but not sent yet, by request: leaving the
/// thread (or the bar being rebuilt) doesn't lose them.
@MainActor
private enum QuestionDrafts {
    static var chosen: [String: [String: Set<String>]] = [:]
    static var other: [String: [String: String]] = [:]
}

struct QuestionForm: View {
    @ObservedObject var core: Core
    let request: RequestView
    @State private var chosen: [String: Set<String>] = [:]
    @State private var other: [String: String] = [:]
    /// The question shown when there are several (one at a time).
    @State private var page = 0
    /// The form itself has focus (digits pick options), or an Other… field.
    @FocusState private var focus: Field?

    private enum Field: Hashable {
        case form
        case other(String)
    }

    private func values(_ q: QuestionView) -> [String] {
        let picked = q.options.map(\.value).filter { chosen[q.id]?.contains($0) == true }
        let typed = q.allowCustomAnswer ? (other[q.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines) : ""
        return typed.isEmpty ? picked : picked + [typed]
    }

    private var answered: Bool { request.questions.allSatisfy { !$0.required || !values($0).isEmpty } }
    private var paged: Bool { request.questions.count > 1 }
    private var current: Int { min(page, max(request.questions.count - 1, 0)) }
    private var shown: [QuestionView] {
        paged ? [request.questions[current]] : request.questions
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.l) {
            ForEach(shown, id: \.id) { q in
                VStack(alignment: .leading, spacing: Space.s) {
                    HStack(spacing: Space.xs) {
                        Image(systemName: "questionmark.bubble.fill").foregroundStyle(Tint.question).accessibilityHidden(true)
                        Text(q.header.isEmpty ? "Question" : q.header).font(TypeRole.note.bold()).foregroundStyle(.secondary)
                        if q.multiSelect { Text("· choose any").font(TypeRole.note).foregroundStyle(.secondary) }
                        Spacer(minLength: 0)
                        if paged {
                            Text("\(current + 1)/\(request.questions.count)")
                                .font(TypeRole.note.monospacedDigit().weight(.semibold))
                                .foregroundStyle(.secondary)
                                .accessibilityLabel("Question \(current + 1) of \(request.questions.count)")
                        }
                    }
                    Text(q.question).font(.callout.weight(.medium)).textSelection(.enabled)
                    if !q.link.isEmpty, let url = URL(string: q.link) {
                        Link(destination: url) { Label("Open Sign-In Page", systemImage: "safari") }.font(.callout)
                    }
                    // By position: an agent can repeat a label.
                    ForEach(Array(q.options.enumerated()), id: \.offset) { index, option in
                        optionRow(q, option, number: index < 9 ? index + 1 : nil)
                    }
                    if q.allowCustomAnswer {
                        TextField("Other…", text: Binding(get: { other[q.id] ?? "" }, set: { other[q.id] = $0 }), axis: .vertical)
                            .font(.callout)
                            .lineLimit(1...3)
                            .focused($focus, equals: .other(q.id))
                            .padding(.horizontal, Space.m)
                            .padding(.vertical, Space.s)
                            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: Radius.chip))
                            .onChange(of: other[q.id] ?? "") { _, text in
                                // Typing an answer of your own replaces a single choice.
                                if !q.multiSelect, !text.isEmpty { chosen[q.id] = [] }
                            }
                    }
                }
                .accessibilityElement(children: .contain)
            }
            HStack(spacing: Space.s) {
                if paged {
                    Button { page = current - 1 } label: { Label("Previous", systemImage: "chevron.left") }
                        .glassButton()
                        .disabled(current == 0)
                }
                Spacer(minLength: 0)
                Button("Skip") { core.update(.dismissUserInput(requestId: request.id)) }
                    .glassButton()
                if paged, current < request.questions.count - 1 {
                    Button { page = current + 1 } label: { Label("Next", systemImage: "chevron.right").labelStyle(.titleAndIcon) }
                        .glassButton(prominent: true)
                        .keyboardShortcut(.return, modifiers: .command)
                        .help("Next question (⌘↩)")
                } else {
                    Button {
                        Platform.answered(true)
                        core.update(.respondUserInput(requestId: request.id, answers: request.questions.map { QuestionAnswer(questionId: $0.id, values: values($0)) }))
                    } label: { Text("Submit").fontWeight(.semibold) }
                        .glassButton(prominent: true)
                        .disabled(!answered)
                        .keyboardShortcut(.return, modifiers: .command)
                        .help(answered ? "Submit (⌘↩)" : "Answer every required question first")
                }
            }
        }
        // A hardware keyboard: 1–9 pick the shown question's options.
        .focusable()
        .focusEffectDisabled()
        .focused($focus, equals: .form)
        .onKeyPress(characters: .decimalDigits) { press in
            guard focus == .form, let digit = Int(press.characters), digit >= 1, let q = shown.first,
                  digit <= min(q.options.count, 9) else { return .ignored }
            toggle(q, q.options[digit - 1])
            return .handled
        }
        .onAppear {
            chosen = QuestionDrafts.chosen[request.id] ?? [:]
            other = QuestionDrafts.other[request.id] ?? [:]
            // Ready for the keys, unless a message is being written.
            if !Platform.isPhone, core.view.composer.draft.isEmpty { focus = .form }
        }
        .onChange(of: chosen) { _, value in QuestionDrafts.chosen[request.id] = value }
        .onChange(of: other) { _, value in QuestionDrafts.other[request.id] = value }
    }

    private func toggle(_ q: QuestionView, _ option: QuestionOptionView) {
        let on = chosen[q.id]?.contains(option.value) == true
        var set = chosen[q.id] ?? []
        if q.multiSelect {
            if on { set.remove(option.value) } else { set.insert(option.value) }
        } else {
            set = on ? [] : [option.value]
            other[q.id] = ""
        }
        chosen[q.id] = set
        Platform.selectionChanged()
    }

    private func optionRow(_ q: QuestionView, _ option: QuestionOptionView, number: Int?) -> some View {
        let on = chosen[q.id]?.contains(option.value) == true
        return Button {
            toggle(q, option)
            if !Platform.isPhone { focus = .form }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.m) {
                Image(systemName: q.multiSelect ? (on ? "checkmark.square.fill" : "square") : (on ? "largecircle.fill.circle" : "circle"))
                    .foregroundStyle(on ? Tint.question : .secondary)
                    .font(.body)
                    .iconColumn()
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(option.label).font(.callout).foregroundStyle(.primary)
                    if !option.description.isEmpty, option.description != option.label {
                        Text(option.description).font(TypeRole.note).foregroundStyle(.secondary).multilineTextAlignment(.leading)
                    }
                }
                Spacer(minLength: 0)
                if let number, !Platform.isPhone {
                    Text("\(number)").font(TypeRole.note.monospacedDigit()).foregroundStyle(.tertiary).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
            .contentShape(Rectangle())
            .background(on ? Tint.question.opacity(0.12) : Color.clear, in: RoundedRectangle(cornerRadius: Radius.chip))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityHint(q.multiSelect ? "Toggles this choice" : "Chooses this answer")
    }
}

/// `sheet(item:)` needs Identifiable.
private struct IdentifiedRequest: Identifiable {
    let request: RequestView
    var id: String { request.id }
}
