import CoreGraphics

/// Whether a transcript follows its end. Only the reader's own movement changes
/// it: any movement up leaves the end, and coming down to it takes it again.
/// Bouncing past the end, or the list being clamped there, does neither.
struct ScrollFollow {
    /// This close to the end, scrolling down to it follows it again.
    static let slack: CGFloat = 8

    private(set) var following = true
    private var offset: CGFloat = 0

    /// The list itself put the view here.
    mutating func placed(at offset: CGFloat) {
        self.offset = offset
    }

    /// Follow, or stop: Jump to End, opening a thread, a jump to a row.
    mutating func set(following: Bool) {
        self.following = following
    }

    /// The reader moved the view, and it is `toEnd` short of the end. Says
    /// whether `following` changed.
    mutating func moved(to offset: CGFloat, toEnd: CGFloat) -> Bool {
        let delta = offset - self.offset
        self.offset = offset
        let was = following
        if delta < -0.5, toEnd > 0.5 {
            following = false
        } else if delta > 0.5, toEnd <= Self.slack {
            following = true
        }
        return following != was
    }
}
