import Foundation

/// How one list of rows turns into the next: what a table or collection view
/// removes, inserts and redraws, so the rows that stay keep their views.
struct RowDiff: Equatable {
    /// Positions in the old list.
    var removed = IndexSet()
    /// Positions in the new list.
    var inserted = IndexSet()
    /// Positions in the new list of rows that stayed and look different.
    var updated = IndexSet()

    var isEmpty: Bool { removed.isEmpty && inserted.isEmpty && updated.isEmpty }

    /// Nil when rows that stayed changed places, which removals and insertions
    /// can't say.
    static func between<Token: Equatable>(
        old: [(id: String, token: Token)],
        new: [(id: String, token: Token)]
    ) -> RowDiff? {
        var oldIndex: [String: Int] = [:]
        oldIndex.reserveCapacity(old.count)
        for (i, row) in old.enumerated() { oldIndex[row.id] = i }
        var diff = RowDiff()
        var kept = IndexSet()
        var last = -1
        for (i, row) in new.enumerated() {
            guard let was = oldIndex[row.id] else {
                diff.inserted.insert(i)
                continue
            }
            guard was > last else { return nil }
            last = was
            kept.insert(was)
            if old[was].token != row.token { diff.updated.insert(i) }
        }
        diff.removed = IndexSet(integersIn: 0..<old.count).subtracting(kept)
        return diff
    }
}
