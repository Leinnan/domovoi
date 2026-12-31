import Foundation

/// The conversation's measures. `docs/chat-design.md` lists them for every
/// client, and `just parity` holds these to it.
enum ChatMetrics {
    /// The Mac's value or the iPhone's and iPad's.
    private static func by(mac: CGFloat, iOS: CGFloat) -> CGFloat {
        #if os(iOS)
        iOS
        #else
        mac
        #endif
    }

    /// Widest the column gets: prose, cards, bubble and composer share its edges.
    static let column: CGFloat = 736

    #if os(macOS)
    // A phone's text takes the sizes the system gives its text styles.
    static let body: CGFloat = 14
    static let bodyLine: CGFloat = 22
    static let step: CGFloat = 13
    static let meta: CGFloat = 12
    static let heading1: CGFloat = 20
    static let heading2: CGFloat = 17
    static let heading3: CGFloat = 15
    static let heading4: CGFloat = 14
    static let codeRadius: CGFloat = 5
    #endif

    static let headingAbove: CGFloat = 20
    static let headingBelow: CGFloat = 8
    static let paragraphGap: CGFloat = by(mac: 10, iOS: 12)
    static let listGap: CGFloat = by(mac: 4, iOS: 6)
    static let blockRadius: CGFloat = 8
    static let bubbleShare: CGFloat = by(mac: 0.8, iOS: 0.85)
    static let bubbleRadius: CGFloat = by(mac: 16, iOS: 18)
    static let bubblePadX: CGFloat = 14
    static let bubblePadY: CGFloat = 10
    static let rowGap: CGFloat = by(mac: 8, iOS: 10)
    static let turnGap: CGFloat = 24
    static let stepHeight: CGFloat = by(mac: 26, iOS: 32)
    static let stepIcon: CGFloat = 16
    static let cardRadius: CGFloat = by(mac: 12, iOS: 14)
    static let composerRadius: CGFloat = by(mac: 18, iOS: 24)

    /// A user's bubble, against the text's own colour.
    static let bubbleFill = 0.07
    /// What a turn's first row adds above itself to the gap every row has.
    static let turnLead: CGFloat = turnGap - rowGap
}
