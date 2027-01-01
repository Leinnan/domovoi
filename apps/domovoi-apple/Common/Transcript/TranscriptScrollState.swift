import Observation
import SwiftUI

/// Lightweight observable state for the floating "Jump to End" button only.
/// Kept separate from the list so flipping `following` or
/// `unseen` never triggers an update of the list.
@MainActor
@Observable
final class TranscriptScrollState {
    var following = true
    var unseen = false
    /// Your messages in the thread, for the overview at the right edge, and
    /// the one being read.
    var messages: [Message] = []
    var reading: String?
    /// Your message whose turn is on screen after the message itself has
    /// scrolled off the top.
    var question: Message?

    struct Message: Equatable, Identifiable {
        let id: String
        let text: String
    }
}

/// Which of a thread's transcripts a list shows.
enum TranscriptMode: Equatable {
    case mainThread
    case sideChat
}

/// Separate view observing only `TranscriptScrollState` so scrolling or
/// receiving unseen output never invalidates the parent `MacTranscriptView`.
struct JumpToEndOverlay: View {
    let state: TranscriptScrollState
    let jump: () -> Void

    var body: some View {
        Group {
            if !state.following {
                Button(action: jump) {
                    Image(systemName: "arrow.down")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                        .glassChip(in: Circle())
                        .overlay(alignment: .topTrailing) {
                            if state.unseen {
                                Circle().fill(Color.accentColor).frame(width: 10, height: 10)
                                    .overlay(Circle().stroke(.background, lineWidth: 2))
                            }
                        }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(state.unseen ? "New output, jump to the end" : "Jump to the end")
                .padding(.bottom, Space.m)
                .transition(.scale(scale: 0.6).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: state.following)
        .animation(.snappy, value: state.unseen)
    }
}

/// The message being answered, kept at the top of a long turn; a tap goes to
/// it.
struct PinnedQuestionOverlay: View {
    let state: TranscriptScrollState
    let show: (String) -> Void

    var body: some View {
        if let question = state.question {
            Button { show(question.id) } label: {
                HStack(spacing: Space.s) {
                    Image(systemName: "arrow.up").font(TypeRole.note)
                    Text(question.text).font(TypeRole.note).lineLimit(1)
                }
                .foregroundStyle(.secondary)
                .padding(.horizontal, Space.m)
                .frame(minHeight: Size.chip)
                .contentShape(Capsule())
                // Solid enough to read over the reply behind it.
                .background(.regularMaterial, in: Capsule())
                .overlay(Capsule().strokeBorder(Color.primary.opacity(0.1), lineWidth: 0.5))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Your message: \(question.text). Go to it.")
            .frame(maxWidth: Reading.column)
            .padding(.horizontal, Space.l)
            .padding(.top, Space.xs)
        }
    }
}

extension TranscriptRow {
    /// The person's message this row is, on one line.
    var ownMessage: TranscriptScrollState.Message? {
        guard case .line(.item(let prepared)) = self, prepared.item.kind == "user" else { return nil }
        let line = prepared.item.text.prefix(200).split(whereSeparator: \.isNewline).joined(separator: " ")
        return .init(id: id, text: line.isEmpty ? "Attachment" : line)
    }
}

/// Wraps a hosted SwiftUI row so its measured size flows back to the list's
/// height cache whenever a disclosure toggles or async media finishes loading.
/// The width comes along so the height is filed under the width it was measured at.
struct HeightReportingHost<Content: View>: View {
    let content: Content
    let onSize: (CGSize) -> Void

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
                if size.height > 0 { onSize(size) }
            }
            // Pinned to the top of the row: while the row still has its estimated
            // height the card stays in place instead of floating in the middle.
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// Where each thread was read, scrolled up, while the app runs. Not observed:
/// a list reads it only when a thread opens.
@MainActor
final class ScrollMemory {
    static let shared = ScrollMemory()
    /// The row at the top of the view.
    var anchors: [String: String] = [:]
    #if os(macOS)
    struct SavedPosition {
        var anchorId: String
        var offsetInRow: CGFloat
        var wasAtBottom: Bool
    }
    var positions: [String: SavedPosition] = [:]
    #endif
}
