import App
import Observation
import SwiftUI

/// A step's output or diff, opened to be read in full: beside the chat on the
/// Mac (the side panel), in a sheet on iPhone and iPad. A row only previews
/// them, so nothing inside the transcript scrolls up and down on its own.
@MainActor
@Observable
final class TranscriptDetail {
    static let shared = TranscriptDetail()

    struct Shown: Identifiable, Equatable {
        enum Kind { case output, diff }
        let itemId: String
        let kind: Kind
        let sideChat: Bool
        var id: String { "\(itemId)#\(kind)" }
    }

    var shown: Shown?
}

extension [PreparedTranscriptLine] {
    /// The item with this id, wherever it is drawn.
    func item(_ id: String) -> ItemView? {
        for line in self {
            switch line {
            case .item(let prepared) where prepared.id == id: return prepared.item
            case .group(let group):
                if let found = group.items.first(where: { $0.id == id }) { return found.item }
            case .asked(let asked) where asked.item.id == id: return asked.item.item
            default: continue
            }
        }
        return nil
    }
}

/// The last lines of a command's output, and the way to all of it.
struct OutputPreview: View {
    let output: String
    let open: () -> Void
    static let lines = 12

    var body: some View {
        let all = output.split(separator: "\n", omittingEmptySubsequences: false)
        VStack(alignment: .leading, spacing: Space.s) {
            ScrollView(.horizontal, showsIndicators: false) {
                Text(all.suffix(Self.lines).joined(separator: "\n"))
                    .font(TypeRole.monoSmall)
                    .selectableText()
                    .fixedSize()
            }
            if all.count > Self.lines {
                Button(action: open) { Text("Open Output (\(all.count) lines)").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
            }
        }
        .contextMenu { Button("Copy Output", systemImage: "doc.on.doc") { Platform.copy(output) } }
    }
}

/// The first lines of a file's diff, and the way to all of it.
struct DiffPreview: View {
    let file: DiffFileView
    let open: () -> Void
    static let lines = 20

    /// The file with no more than `limit` lines of it, and how many it has.
    static func head(of file: DiffFileView, limit: Int) -> (file: DiffFileView, total: Int) {
        var head = file
        var left = limit
        var total = 0
        head.hunks = file.hunks.compactMap { hunk in
            total += hunk.lines.count
            guard left > 0 else { return nil }
            var shown = hunk
            shown.lines = Array(hunk.lines.prefix(left))
            left -= shown.lines.count
            return shown
        }
        return (head, total)
    }

    var body: some View {
        let head = Self.head(of: file, limit: Self.lines)
        VStack(alignment: .leading, spacing: Space.s) {
            #if os(macOS)
            DiffFileBody(file: head.file, maxHeight: nil, showStickyHunk: false)
            #else
            DiffFileBody(file: head.file)
            #endif
            if head.total > Self.lines {
                Button(action: open) { Text("Open Diff (\(head.total) lines)").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
            }
        }
    }
}

/// An opened step in full, kept current while its command runs.
struct TranscriptDetailView: View {
    @ObservedObject var core: Core
    let shown: TranscriptDetail.Shown
    let close: () -> Void

    var body: some View {
        let item = (shown.sideChat ? core.view.sideChatLines : core.view.lines).item(shown.itemId)
        let title = item.map { $0.text.isEmpty ? $0.title : $0.text } ?? ""
        VStack(spacing: 0) {
            HStack(spacing: Space.s) {
                Text(shown.kind == .diff ? item?.diff?.path ?? title : title)
                    .font(TypeRole.stepMono)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
                Spacer(minLength: 0)
                if shown.kind == .output, let output = item?.output {
                    Button { Platform.copy(output) } label: { Label("Copy Output", systemImage: "doc.on.doc").tapTarget() }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Copy Output")
                }
                Button(action: close) { Label("Close", systemImage: "xmark").tapTarget() }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .keyboardShortcut(.cancelAction)
                    .help("Close")
            }
            .padding(Space.m)
            Divider()
            if let item, item.truncated {
                Button { core.update(.expandItem(id: item.id)) } label: { Text("Load All of It").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
                    .padding(.top, Space.s)
            }
            if shown.kind == .output, let output = item?.output {
                ScrollView([.horizontal, .vertical]) {
                    Text(output)
                        .font(TypeRole.monoSmall)
                        .textSelection(.enabled)
                        .fixedSize()
                        .padding(Space.m)
                }
                // Opens at the end and stays there as a running command
                // writes; what is short starts at the top.
                .defaultScrollAnchor(.bottomLeading)
                .defaultScrollAnchor(.topLeading, for: .alignment)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else if shown.kind == .diff, let diff = item?.diff {
                #if os(macOS)
                DiffFileBody(file: diff, maxHeight: .infinity)
                    .frame(maxHeight: .infinity, alignment: .top)
                #else
                ScrollView {
                    DiffFileBody(file: diff)
                }
                #endif
            } else {
                Text("This step is no longer here.")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}
