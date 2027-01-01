import App
import Foundation

/// The transcript's row model over a turn that happens a step at a time
/// (`transcript_replay` in the core's tests): what stays keeps its id and
/// version, so a list redraws only what changed.
func checkTranscriptModel(at path: String) throws -> Int32 {
    var failures = 0
    func expect(_ ok: Bool, _ what: @autoclosure () -> String) {
        if !ok {
            failures += 1
            print("FAIL \(what())")
        }
    }

    // Following the end: only the reader's movement changes it.
    var follow = ScrollFollow()
    follow.placed(at: 500)
    _ = follow.moved(to: 498, toEnd: 2)
    expect(!follow.following, "a small scroll up leaves the end")
    _ = follow.moved(to: 499, toEnd: 1)
    expect(follow.following, "coming down to the end takes it again")
    _ = follow.moved(to: 520, toEnd: -20)
    _ = follow.moved(to: 500, toEnd: 0)
    expect(follow.following, "bouncing past the end keeps it")
    follow.set(following: false)
    follow.placed(at: 100)
    _ = follow.moved(to: 100, toEnd: 0)
    expect(!follow.following, "content shrinking under a still reader doesn't take the end")

    let diff = RowDiff.between(old: [("a", 1), ("b", 1), ("c", 1)], new: [("a", 1), ("d", 1), ("c", 2)])
    expect(diff?.removed == [1] && diff?.inserted == [1] && diff?.updated == [2], "a diff of one row replaced and one changed: \(String(describing: diff))")
    expect(RowDiff.between(old: [("a", 1), ("b", 1)], new: [("b", 1), ("a", 1)]) == nil, "moved rows are not a diff")

    let dir = URL(fileURLWithPath: path, isDirectory: true)
    let files = try FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)
        .filter { $0.pathExtension == "bin" }
        .sorted { $0.lastPathComponent < $1.lastPathComponent }
    expect(!files.isEmpty, "a replay to read at \(path)")

    var state = ThreadPageState()
    var lines: [PreparedTranscriptLine] = []
    var previous: [TranscriptRow] = []
    var previousItems: [String: ItemView] = [:]
    for (step, file) in files.enumerated() {
        let delta: ViewDelta = try .bincodeDeserialize(data: Data(contentsOf: file))
        if let change = delta.thread {
            let (_, changed) = state.apply(change)
            if let changed { lines = changed }
        }
        guard let page = state.page else {
            expect(false, "step \(step): no thread")
            continue
        }
        let shown = PreparedTranscriptLine.shown(lines, folds: FoldState())
        let rows = TranscriptRow.rows(TranscriptChrome(ThreadChrome(page)), lines: shown, retryBlocked: false)
        expect(Set(rows.map(\.id)).count == rows.count, "step \(step): a row id used twice")

        // A row of items the core sent again unchanged keeps its version.
        let items = Dictionary(page.items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let before = Dictionary(previous.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        for row in rows {
            guard let was = before[row.id] else { continue }
            let same: Bool
            switch row {
            case .line(.item(let prepared)): same = previousItems[prepared.id] == items[prepared.id]
            case .line(.group(let group)): same = group.items.allSatisfy { previousItems[$0.id] == items[$0.id] }
            case .part(let part):
                // A part of a reply being written stays as it is once more follows it.
                // A turn ending offers "Fork from Here" on its reply, once.
                guard case .part(let old) = was, !old.isLast, !part.isLast,
                      old.prepared.item.canForkHere == part.prepared.item.canForkHere else { continue }
                same = old.blocks.elementsEqual(part.blocks)
            default: continue
            }
            if same { expect(was.cacheToken == row.cacheToken, "step \(step): \(row.id) is drawn again though nothing in it changed") }
        }
        if !previous.isEmpty {
            expect(RowDiff.between(old: previous.map { ($0.id, $0.cacheToken) }, new: rows.map { ($0.id, $0.cacheToken) }) != nil, "step \(step): rows changed places")
        }
        previous = rows
        previousItems = items
    }
    let parts = previous.filter { if case .part = $0 { true } else { false } }
    expect(parts.count > 4, "the replies are drawn in parts (\(parts.count))")

    print(failures == 0 ? "ok   transcript model, \(files.count) steps" : "FAIL transcript model: \(failures)")
    return failures == 0 ? 0 : 1
}
