import Observation

/// What the reader has opened or closed in a transcript. It lives outside the
/// rows' views: a list gives a row's view to another row and makes a new one
/// when it comes back, and the row must be as tall then as it was before.
/// Keys name the row (ids are unique across threads).
@MainActor
@Observable
final class TranscriptDisclosures {
    static let shared = TranscriptDisclosures()

    private var switches: [String: Bool] = [:]

    /// Nil: the reader has not touched it, so it is as the row starts.
    subscript(key: String) -> Bool? {
        get { switches[key] }
        set { switches[key] = newValue }
    }
}
