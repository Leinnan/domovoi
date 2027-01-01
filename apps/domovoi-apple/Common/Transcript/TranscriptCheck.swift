#if DEBUG
#if os(macOS)
import AppKit
#else
import UIKit
#endif

struct TranscriptCheckRow {
    let id: String
    /// From the top of the view.
    let top: CGFloat
    /// What the list gives the row, and what its content takes.
    let height: CGFloat
    let needed: CGFloat
}

/// What `TranscriptCheck` reads and does with a platform's list.
@MainActor
protocol CheckedTranscript: AnyObject {
    var following: Bool { get }
    /// How far the view is from the end of the thread.
    var distanceToEnd: CGFloat { get }
    var checkedRows: [TranscriptCheckRow] { get }
    /// Updates that gave every row a new view.
    var reloads: Int { get }
    /// How far below the top of what is visible the person's last message
    /// starts.
    var sentRowTop: CGFloat? { get }
    /// The message kept at the top once it has scrolled off.
    var question: String? { get }
    /// Moves the view as the reader would (down is positive), and says how far
    /// it went.
    @discardableResult func scrollAsReader(by delta: CGFloat) -> CGFloat
}

/// With `DOMOVOI_TRANSCRIPT_CHECK=<folder>` (and the gallery variables that
/// show its first view; `tools/apple/transcript-check.sh`), replays the
/// folder's deltas into the transcript and checks after each that the reader
/// was not moved and that every row in view has the height its content takes.
/// Ends with a line saying `passed` or `failed`, and quits with 1 if anything
/// is off.
@MainActor
enum TranscriptCheck {
    static var folder: URL? {
        ProcessInfo.processInfo.environment["DOMOVOI_TRANSCRIPT_CHECK"].map { URL(fileURLWithPath: $0) }
    }

    /// The thread's list, once it is on screen.
    static weak var list: (any CheckedTranscript)?

    private static var failures = 0
    private static var checked = 0

    static func run(_ core: Core, folder: URL) async {
        #if os(macOS)
        NSApp.windows.first { $0.isVisible }?.setFrame(NSRect(x: 60, y: 60, width: 1200, height: 800), display: true)
        #endif
        await settle(2)
        let all = ((try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [])
            .filter { $0.pathExtension == "bin" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
            .dropFirst()
            .compactMap { try? Data(contentsOf: $0) }
        // The turns that happen by themselves, then those of a message sent
        // (`gallery::REPLAY_SEND`).
        let steps = Array(all.prefix(12))
        let sending = Array(all.dropFirst(12))
        guard let table = list, !steps.isEmpty, sending.count == 5 else {
            print("transcript check: no transcript or no steps")
            exit(1)
        }

        // At the end, and staying there.
        check(table, "opened", anchor: nil)

        // Up into rows not yet measured and back: the content moves by what was
        // scrolled, no more.
        for n in 0..<16 { await scroll(table, by: -230, "up \(n)") }
        for n in 0..<24 { await scroll(table, by: 230, "down \(n)") }
        if !table.following { fail("scrolled down to the end, but not following") }
        for (n, step) in steps.enumerated() {
            core.replay(step)
            await settle(0.4)
            check(table, "following, step \(n + 1)", anchor: nil)
        }

        #if os(macOS)
        // The scrolling keys move by a page, and End returns to following.
        await press(119, NSEndFunctionKey)
        await press(116, NSPageUpFunctionKey)
        let page = table.distanceToEnd
        if page < 300 { fail("Page Up moved \(page)") }
        if table.following { fail("Page Up left the view following") }
        await press(121, NSPageDownFunctionKey)
        if table.distanceToEnd >= page { fail("Page Down did not move back") }
        await press(116, NSPageUpFunctionKey)
        await press(119, NSEndFunctionKey)
        if !table.following || table.distanceToEnd > 1 { fail("End did not go to the end: \(table.distanceToEnd) from it") }
        #endif

        // Back to the start, then scrolled up: nothing moves what is being read.
        core.replay(first(in: folder))
        await settle(1)
        for _ in 0..<6 {
            table.scrollAsReader(by: -260)
            await settle(0.1)
        }
        await settle(0.5)
        if table.following { fail("scrolled up, but still following") }
        for (n, step) in steps.enumerated() {
            let anchor = table.checkedRows.first { $0.top >= 0 }
            core.replay(step)
            await settle(0.4)
            check(table, "reading, step \(n + 1)", anchor: anchor)
        }

        // Rows met on the way up and down have their heights too.
        for n in 0..<24 {
            table.scrollAsReader(by: n < 12 ? -420 : 420)
            await settle(0.25)
            check(table, "scrolling \(n)", anchor: nil, atRest: false)
        }

        // What the reader opens stays open, and as tall, after scrolling away.
        core.replay(first(in: folder))
        // As far as the turn's group of commands.
        for step in steps.prefix(6) {
            core.replay(step)
            await settle(0.2)
        }
        await settle(1)
        // From the end upwards: wherever the group is, it is found.
        table.scrollAsReader(by: 1_000_000)
        await settle(0.5)
        var found: TranscriptCheckRow?
        for _ in 0..<20 where found == nil {
            found = table.checkedRows.first { $0.id.hasPrefix("group-") && $0.top >= 0 }
            if found == nil {
                table.scrollAsReader(by: -200)
                await settle(0.2)
            }
        }
        if let group = found {
            let key = "group:" + group.id.dropFirst("group-".count)
            TranscriptDisclosures.shared[key] = true
            await settle(0.6)
            let open = table.checkedRows.first { $0.id == group.id }?.height ?? 0
            if open <= group.height + 20 { fail("opening \(group.id) left it \(open) tall") }
            check(table, "opened a group", anchor: nil, atRest: false)
            for _ in 0..<8 { table.scrollAsReader(by: -400); await settle(0.15) }
            for _ in 0..<8 { table.scrollAsReader(by: 400); await settle(0.15) }
            await settle(0.5)
            let back = table.checkedRows.first { $0.id == group.id }?.height ?? 0
            if abs(back - open) > 1 { fail("\(group.id) was \(open) tall open, \(back) after scrolling away") }
            check(table, "back at the open group", anchor: nil, atRest: false)
        } else {
            fail("no group of steps in view to open")
        }

        // A message sent stands at the top, and stays there while the reply to
        // it grows past the end of the view.
        core.replay(first(in: folder))
        await settle(1)
        table.scrollAsReader(by: 1_000_000)
        await settle(0.5)
        for step in steps + sending.prefix(1) {
            core.replay(step)
            await settle(0.2)
        }
        await settle(0.5)
        check(table, "before sending", anchor: nil)
        for (n, step) in sending.dropFirst().enumerated() {
            core.replay(step)
            await settle(0.8)
            check(table, "sent, step \(n)", anchor: nil, atRest: false)
            if let top = table.sentRowTop {
                if abs(top) > 1 { fail("sent, step \(n): the message sent is \(top) below the top") }
            } else {
                fail("sent, step \(n): no message of the person's")
            }
        }
        if table.distanceToEnd < 100 { fail("the long reply did not run past the view") }
        if table.following { fail("the view chased the reply to the message sent") }

        // Read on into the reply: the message asked stays named at the top.
        table.scrollAsReader(by: 600)
        await settle(0.5)
        if table.question != "Once more, please." { fail("reading the reply, the question pinned is \(table.question ?? "none")") }
        await hold("pinned")
        table.scrollAsReader(by: -600)
        await settle(0.5)
        if table.question == "Once more, please." { fail("the question is pinned while it is on screen") }

        let passed = failures == 0 && checked > 0 && table.reloads == 0
        print("transcript check \(passed ? "passed" : "failed"): \(all.count) steps, \(checked) rows checked, \(failures) failures, \(table.reloads) full reloads")
        exit(passed ? 0 : 1)
    }

    #if os(macOS)
    /// A key, sent the way the keyboard's are.
    private static func press(_ code: UInt16, _ function: Int) async {
        guard let window = NSApp.windows.first(where: { $0.isVisible }), let scalar = UnicodeScalar(function) else { return }
        let characters = String(scalar)
        if let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: .function, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: characters,
            charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code
        ) {
            NSApp.postEvent(event, atStart: false)
        }
        await settle(0.6)
    }
    #endif

    /// With `DOMOVOI_TRANSCRIPT_CHECK_HOLD=<seconds>`, waits where it is for a
    /// screenshot, saying so.
    private static func hold(_ what: String) async {
        guard let seconds = ProcessInfo.processInfo.environment["DOMOVOI_TRANSCRIPT_CHECK_HOLD"].flatMap(Double.init) else { return }
        print("transcript check: holding \(what)")
        fflush(stdout)
        await settle(seconds)
    }

    private static func scroll(_ table: any CheckedTranscript, by delta: CGFloat, _ when: String) async {
        let rows = table.checkedRows
        // A row that stays in view through the scroll.
        let held = delta < 0 ? rows.first { $0.top >= 0 } : rows.last { $0.top - delta >= 0 }
        let moved = table.scrollAsReader(by: delta)
        await settle(0.25)
        check(table, when, anchor: nil, atRest: false)
        guard let held, let now = table.checkedRows.first(where: { $0.id == held.id }) else { return }
        if abs(now.top - (held.top - moved)) > 1 {
            fail("\(when): scrolled \(moved), but \(held.id) moved \(held.top - now.top)")
        }
    }

    private static func first(in folder: URL) -> Data {
        (try? Data(contentsOf: folder.appendingPathComponent("000.bin"))) ?? Data()
    }

    private static func check(_ table: any CheckedTranscript, _ when: String, anchor: TranscriptCheckRow?, atRest: Bool = true) {
        let rows = table.checkedRows
        checked += rows.count
        if ProcessInfo.processInfo.environment["DOMOVOI_TRANSCRIPT_CHECK_VERBOSE"]?.isEmpty == false {
            let shown = rows.map { "\($0.id) \(Int($0.top)) \(Int($0.height))/\(Int($0.needed))" }.joined(separator: " | ")
            print("transcript check: \(when): following \(table.following), \(Int(table.distanceToEnd)) from the end: \(shown)")
        }
        for row in rows where abs(row.height - row.needed) > 1 {
            fail("\(when): row \(row.id) is \(row.height) tall, its content \(row.needed)")
        }
        if let (above, below) = zip(rows, rows.dropFirst()).first(where: { $0.1.top < $0.0.top + $0.0.height - 0.5 }) {
            fail("\(when): row \(below.id) is drawn over \(above.id)")
        }
        if atRest, table.following, table.distanceToEnd > 1 {
            fail("\(when): following, \(table.distanceToEnd) from the end")
        }
        if let anchor {
            if let now = rows.first(where: { $0.id == anchor.id }) {
                if abs(now.top - anchor.top) > 0.5 { fail("\(when): the row read moved \(now.top - anchor.top) (\(anchor.id))") }
            } else {
                fail("\(when): the row read (\(anchor.id)) left the view")
            }
        }
    }

    private static func fail(_ text: String) {
        failures += 1
        print("transcript check: \(text)")
    }

    private static func settle(_ seconds: Double) async {
        try? await Task.sleep(for: .seconds(seconds))
    }
}
#endif
