@preconcurrency import App
import Combine
import Foundation
import Observation
import os
import Serde
import Shared
@preconcurrency import UserNotifications
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Bridges the Rust core: forwards events, runs effects (HTTP, WebSocket,
/// the iroh tunnel, secure storage, notifications) and publishes the view
/// model. The core makes every decision; this class only performs I/O and
/// the timers the core asks for.
///
/// Requests carry a bearer token the core keeps; no cookies are used, so one
/// loopback address can front different remote servers over time.
@MainActor
final class Core: NSObject, ObservableObject, UNUserNotificationCenterDelegate {
    /// The view model, one observed property per part: a view redraws only
    /// when the part it reads changes (a streaming reply redraws the thread,
    /// not the thread list behind it).
    let view: LiveView

    /// The Rust core, on its own queue: nothing of it runs on the main thread.
    private nonisolated let engine: CoreEngine
    /// Debug aid: `DOMOVOI_TRACE_WS=<substring>` prints matching socket frames.
    private let trace = ProcessInfo.processInfo.environment["DOMOVOI_TRACE_WS"]
    private let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60
        return URLSession(configuration: config)
    }()
    /// Active HTTP requests, cancelled on disconnect/switch/suspend so abandoned
    /// calls do not occupy bridge pipes or QUIC stream slots.
    private var activeHttpTasks: [UUID: Task<HttpResult, Never>] = [:]
    private let store: SecureStore
    private let tunnel = TunnelWorker()
    /// The open (or opening) socket. Its frames are read off the main thread,
    /// where `current` says whether a socket is still this one.
    private var socket: URLSessionWebSocketTask? {
        get { current.task }
        set { current.task = newValue }
    }
    private nonisolated let current = CurrentSocket()
    /// Direct iroh QUIC RPC stream generation (non-zero while active or opening).
    private nonisolated let directRpcLock = NSLock()
    private nonisolated(unsafe) var directRpcGen: UInt64 = 0
    /// True once an `openRpc` attempt has started (even before `.success`),
    /// so `closeDirectRpc()` never leaks an in-flight stream.
    private var directRpcStarted = false
    /// Whether the active socket is using direct QUIC RPC instead of WebSocket.
    private var usingDirectRpc = false
    /// Active direct-RPC request id (used for write errors and wake probes).
    private var directRpcRequestId: UInt32?
    /// Wake-probe watchdog for direct RPC streams.
    private var directRpcProbeTask: Task<Void, Never>?
    /// Counts incoming frames on direct RPC so wake probes cancel as soon as traffic flows.
    private nonisolated let directRpcSeenLock = NSLock()
    private nonisolated(unsafe) var directRpcLastSeenNs: UInt64 = 0
    /// Active WebSocket request id (used for wake probes).
    private var socketRequestId: UInt32?
    /// The socket whose handshake is still under way.
    private var opening: URLSessionWebSocketTask?
    private var clock: Timer?
    private var reconnectTask: Task<Void, Never>?
    /// The retry `reconnectTask` waits for.
    private var reconnectGen: UInt64 = 0
    /// When the scheduled retry happens (the banner counts down to it).
    @Published private(set) var retryAt: Date?
    #if os(iOS)
    /// Time iOS gives a backgrounded app; the socket stays open for it.
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var backgroundGrace: Task<Void, Never>?
    private var resumeTask: Task<Void, Never>?
    private var actionTimeouts: [String: Task<Void, Never>] = [:]
    #endif
    private var tunnelPoll: Task<Void, Never>?
    /// The core's request for the running tunnel; a start that finishes
    /// after a stop (or after a newer start) is not this one.
    private var tunnelRequest: UInt32?
    private var keepAlive: Timer?
    #if os(macOS)
    /// Reads the descriptor of the server on this Mac every few seconds, for
    /// the core's `watch` (the one running is the latest asked for).
    private var localWatch: Task<Void, Never>?
    #endif
    private var launched = false
    private var dismissedToast: UInt32?
    #if os(macOS)
    enum KeychainState {
        case notChecked, checking, unavailable, ready
    }
    @Published private(set) var keychainState: KeychainState
    private var pendingEarlyEvents: [(Event, (@MainActor @Sendable () -> Void)?)] = []
    private var threadSwitch: ThreadSwitchTrace?
    private var awaitingThreadSwitch = false
    private var lastTranscriptLayout: (id: String, lines: Int, atTarget: Bool)?
    #endif
    private(set) var hasLaunchSnapshot = false
    #if os(macOS)

    var threadSwitchInProgress: Bool { threadSwitch != nil }

    func isPresentingThread(_ id: String) -> Bool {
        view.route == "thread" && view.threadId == id && (!awaitingThreadSwitch || threadSwitch?.threadID == id)
    }

    func transcriptDidLayout(threadID: String, visibleLines: Int, scrollMoves: Int, atTarget: Bool) {
        guard isPresentingThread(threadID) else { return }
        lastTranscriptLayout = (threadID, visibleLines, atTarget)
        if let trace = threadSwitch, trace.threadID == threadID {
            threadSwitch = nil
            trace.mark("thread first layout", "lines \(visibleLines), scroll moves \(scrollMoves), at target \(atTarget)")
            DispatchQueue.main.async { [weak self] in
                guard let self, self.threadSwitch == nil, self.isPresentingThread(threadID) else { return }
                self.update(.threadTranscriptPresented(threadId: threadID))
            }
        }
    }
    #endif
    /// A notification was tapped: the screen should show this thread even if
    /// it is already the selected one.
    let openedThread = PassthroughSubject<String, Never>()
    #if os(iOS)
    /// An explicit user action asked to open the artifact viewer for this thread.
    let openedArtifact = PassthroughSubject<String, Never>()
    /// Pending continuations for awaited headless `BackgroundAction` intents.
    private var actionWaiters: [String: CheckedContinuation<ActivityActionOutcome, Never>] = [:]
    /// Of those, the ones the core only queued for the connection: their threads, by action.
    private var queuedActions: [String: (thread: String, waitsIn: String)] = [:]
    #endif
    #if os(macOS)
    /// Answers given in a notification and not confirmed yet: their threads, by action.
    private var notificationAnswers: [String: String] = [:]
    #endif

    override init() {
        // Stale generated types and a new library (or the reverse) would
        // decode each other's bytes as garbage: stop with the reason.
        guard SchemaFingerprint.matches(bridge: schemaFingerprint(), generated: AppSchema.fingerprint) else {
            fatalError("Domovoi: the Rust core (\(schemaFingerprint())) and its Swift types (\(AppSchema.fingerprint)) differ. Run `just mac-generate`.")
        }
        let store = SecureStore()
        self.store = store
        #if os(macOS)
        keychainState = store.needsKeychainPreparation ? .notChecked : .ready
        #endif
        engine = CoreEngine(store: store)
        // The core's first view carries every part.
        view = LiveView(engine.first())
        #if DEBUG
        let saved = CoreEngine.gallery == nil ? LaunchSnapshotStore.load() : nil
        #else
        let saved = LaunchSnapshotStore.load()
        #endif
        if let snapshot = saved {
            hasLaunchSnapshot = true
            view.applyLaunchSnapshot(snapshot)
            SidebarTrace.shared.mark("launch snapshot applied", "\(snapshot.sidebar.projects.count) projects")
        }
        super.init()
        engine.attach(
            perform: { [weak self] request in self?.handle(request.value) },
            show: { [weak self] update in
                guard let self else { return }
                #if os(macOS)
                let trace = update.value.threadSwitch
                if let trace, trace === self.threadSwitch { self.awaitingThreadSwitch = false }
                let applyStart = Perf.now()
                #endif
                self.view.apply(update.value)
                if update.value.sidebar != nil || update.value.connection != nil {
                    if !self.view.sidebar.projects.isEmpty || !self.view.sidebar.sections.isEmpty {
                        self.hasLaunchSnapshot = false
                        self.engine.saveLaunchSnapshot(connection: self.view.connection, sidebar: self.view.sidebar)
                    }
                }
                #if os(iOS)
                self.settleQueuedActions()
                if let result = self.view.connection.actionResult, result.status != "queued",
                   let waiter = self.actionWaiters.removeValue(forKey: result.actionId) {
                    let outcome: ActivityActionOutcome = switch result.status {
                    case "succeeded": .succeeded(result.message)
                    case "already_resolved": .alreadyResolved
                    case "needs_app": .needsApp(result.message)
                    default: .failed(result.message)
                    }
                    waiter.resume(returning: outcome)
                }
                #endif
                #if os(macOS)
                self.reportNotificationAnswer()
                trace?.mark("thread view applied", "main actor \(Perf.ms(applyStart, Perf.now())) ms")
                if let layout = self.lastTranscriptLayout {
                    if !self.isPresentingThread(layout.id) {
                        self.lastTranscriptLayout = nil
                    } else if trace != nil {
                        self.transcriptDidLayout(threadID: layout.id, visibleLines: layout.lines, scrollMoves: 0, atTarget: layout.atTarget)
                    }
                }
                if self.view.route != "thread", update.value.route != nil {
                    self.threadSwitch = nil
                    self.awaitingThreadSwitch = false
                }
                #endif
                self.scheduleReconnectIfNeeded()
            },
            relaunch: { [weak self] in self?.relaunch() })
        #if os(macOS)
        notifications?.delegate = self
        #if os(macOS)
        notifications?.setNotificationCategories([
            UNNotificationCategory(identifier: "APPROVAL", actions: [
                UNNotificationAction(identifier: "ALLOW", title: "Allow", options: [.authenticationRequired]),
                UNNotificationAction(identifier: "ALLOW_SESSION", title: "Allow for Session", options: [.authenticationRequired]),
                UNNotificationAction(identifier: "DECLINE", title: "Decline", options: []),
            ], intentIdentifiers: []),
        ])
        #endif
        #endif
        tick()
        // Every few seconds: unanswered sends time out on it. The core only
        // renders when something changed (or every 20 s, for relative times).
        let clock = Timer(timeInterval: 5, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tick() }
        }
        // `.common`: keeps firing while the user scrolls.
        RunLoop.main.add(clock, forMode: .common)
        self.clock = clock
        let center = NotificationCenter.default
        #if os(macOS)
        let active = NSApplication.didBecomeActiveNotification
        let inactive = NSApplication.didResignActiveNotification
        #else
        let active = UIApplication.didBecomeActiveNotification
        let inactive = UIApplication.willResignActiveNotification
        #endif
        center.addObserver(forName: active, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.update(.appFocus(focused: true)) }
        }
        center.addObserver(forName: inactive, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                self?.update(.appFocus(focused: false))
                self?.update(.flushOfflineCache)
            }
        }
        #if os(macOS)
        center.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.update(.flushOfflineCache)
            }
        }
        #endif
        // The user moved or changed the clock's zone: Usage buckets by local day and hour.
        center.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.sendTimeZone() }
        }
    }

    /// The local zone, for Usage's "Today" and its hours.
    private func sendTimeZone() {
        NSTimeZone.resetSystemTimeZone()
        let zone = TimeZone.current
        update(.setTimeZone(iana: zone.identifier, utcOffsetSecs: Int32(zone.secondsFromGMT())))
    }

    /// Restores saved environments and reconnects to the last one (once:
    /// a window that opens again must not start the connection over).
    func launch() {
        guard !launched else { return }
        #if os(macOS)
        guard keychainState != .checking else { return }
        if keychainState != .ready {
            keychainState = .checking
            Task { [weak self, store] in
                let ready = await Task.detached(priority: .userInitiated) { store.prepareKeychain() }.value
                guard let self else { return }
                self.keychainState = ready ? .ready : .unavailable
                if ready { self.launch() }
            }
            return
        }
        SidebarTrace.shared.mark("keychain ready")
        launched = true
        sendTimeZone()
        update(.launch(surface: "desktop", deviceLabel: Host.current().localizedName ?? "Mac", deviceOs: "macOS"))
        let queued = pendingEarlyEvents
        pendingEarlyEvents.removeAll()
        for (event, then) in queued {
            if let then { update(event, then: then) } else { update(event) }
        }
        #else
        SidebarTrace.shared.mark("launch")
        launched = true
        sendTimeZone()
        update(.launch(surface: "mobile", deviceLabel: UIDevice.current.name, deviceOs: "iOS"))
        #endif
    }

    /// The core was replaced after a panic (see `CoreFfi::take_reset`): the
    /// new one starts as at launch, and reconnects to the saved server.
    private func relaunch() {
        #if os(macOS)
        // The replaced core's request is gone with it: the one launched here asks again.
        localWatch?.cancel()
        localWatch = nil
        #endif
        launched = false
        launch()
        #if os(macOS)
        update(.appFocus(focused: NSApplication.shared.isActive))
        #else
        update(.appFocus(focused: UIApplication.shared.applicationState == .active))
        #endif
    }

    /// Dismisses the toast showing, once: a viewer over the window shows
    /// the same toast, and both time out together.
    func dismissToast(_ id: UInt32) {
        guard view.toast?.id == id, dismissedToast != id else { return }
        dismissedToast = id
        update(.dismissToast)
    }

    /// The toast's own button. The core moves on to the next toast with it,
    /// so the capsule's dismissal that follows must not dismiss that one.
    func toastAction(_ id: UInt32) {
        guard view.toast?.id == id, dismissedToast != id else { return }
        dismissedToast = id
        update(.toastAction)
    }

    private func tick() {
        update(.tick(nowMs: Int64(Date().timeIntervalSince1970 * 1000)))
    }

    /// Hands the event to the core. It is taken in order, on the core's
    /// queue; what it changes shows in `view` a moment later.
    func update(_ event: Event) {
        #if os(macOS)
        guard keychainState == .ready else {
            switch event {
            case .connectRemote, .openLink, .networkStatus, .networkChanged, .appFocus, .setTimeZone, .tick:
                if pendingEarlyEvents.count < 32 {
                    pendingEarlyEvents.append((event, nil))
                }
            default: break
            }
            return
        }
        if case .selectThread(let id) = event {
            let inspector = view.panelOpen ? view.panel.tab.wire : "closed"
            let trace = ThreadSwitchTrace(threadID: id)
            trace.mark("thread selected", "inspector \(inspector)")
            threadSwitch = trace
            awaitingThreadSwitch = true
            // Always defer inspector/presence/visit side effects until first layout.
            // swiftlint:disable:next force_try
            let selection = try! Event.selectThreadForPresentation(threadId: id).bincodeSerialize()
            engine.send(selection, selection: trace)
            return
        }
        #endif
        // swiftlint:disable:next force_try
        engine.send(try! event.bincodeSerialize())
        #if os(iOS)
        switch event {
        case .openArtifact(let tid, _, _, _),
             .openArtifactWorkspacePath(let tid, _, _),
             .openArtifactFile(let tid, _):
            openedArtifact.send(tid)
        case .showPanel(let tab) where tab == "artifacts":
            if let tid = view.threadId { openedArtifact.send(tid) }
        default:
            break
        }
        #endif
    }

    #if DEBUG
    /// Shows a recorded delta as a render of the core's would (`TranscriptCheck`).
    func replay(_ bytes: Data) {
        view.apply(engine.replay(bytes))
    }
    #endif

    /// `update`, with `then` run here once the core has taken the event and
    /// the effects it asked for have been carried out.
    func update(_ event: Event, then: @escaping @MainActor @Sendable () -> Void) {
        #if os(macOS)
        guard keychainState == .ready else {
            if pendingEarlyEvents.count < 32 {
                pendingEarlyEvents.append((event, then))
            } else {
                then()
            }
            return
        }
        #endif
        // swiftlint:disable:next force_try
        engine.send(try! event.bincodeSerialize(), then: then)
    }

    private func resolve(_ id: UInt32, _ data: [UInt8]) {
        engine.resolve(id, data)
    }

    /// Carries out an effect that belongs on the main actor.
    private func handle(_ request: Request) {
        switch request.effect {
        case .render, .store:
            // The engine's own: a render is read on its queue, the store is
            // answered there without a detour through the main thread.
            break
        case .http(let http):
            let taskId = UUID()
            let task = Task<HttpResult, Never> { [weak self] in
                guard let self else { return .err(.io("Cancelled")) }
                let result = await self.perform(http)
                self.activeHttpTasks.removeValue(forKey: taskId)
                guard !Task.isCancelled else { return .err(.io("Cancelled")) }
                // swiftlint:disable:next force_try
                self.resolve(request.id, try! result.bincodeSerialize())
                return result
            }
            activeHttpTasks[taskId] = task
        case .socket(let op):
            switch op {
            case .open(let url):
                open(url, requestId: request.id)
            case .send(let text):
                if let trace, text.contains(trace) { print(">> \(text.prefix(300))") }
                if usingDirectRpc, let reqId = directRpcRequestId {
                    let gen = directRpcLock.withLock { directRpcGen }
                    tunnel.sendRpc(text) { [weak self] reason in
                        Task { @MainActor in
                            guard let self, self.isDirectRpcCurrent(gen), self.usingDirectRpc else { return }
                            self.closeDirectRpc()
                            self.emit(.closed(reason: "Send failed: \(reason)"), reqId)
                        }
                    }
                } else if let task = socket, let reqId = socketRequestId {
                    task.send(.string(text)) { [weak self] error in
                        guard let error else { return }
                        Task { @MainActor in
                            guard let self, self.socket === task else { return }
                            self.dropSocket(task, reqId, reason: "Send failed: \(error.localizedDescription)")
                        }
                    }
                }
            case .close:
                cancelActiveHttpTasks()
                closeDirectRpc()
                socket?.cancel(with: .normalClosure, reason: nil)
                socket = nil
                socketRequestId = nil
                opening = nil
                keepAlive?.invalidate()
                keepAlive = nil
            }
        case .notify(let note):
            post(note)
            // swiftlint:disable:next force_try
            resolve(request.id, try! NotifyOutput.posted.bincodeSerialize())
        case .copy(let copy):
            MevPasteboard.copy(copy.text)
            // swiftlint:disable:next force_try
            resolve(request.id, try! CopyOutput.copied.bincodeSerialize())
        case .tunnel(let op):
            runTunnel(op, requestId: request.id)
        case .local(let op):
            runLocal(op, requestId: request.id)
        }
    }

    // MARK: Reconnect

    /// Times the retry the core scheduled. Each retry has its own number: a
    /// new one replaces the timer (an attempt that failed at once must wait
    /// its own backoff), and the core ignores a timer for an older one.
    private func scheduleReconnectIfNeeded() {
        let connection = view.connection
        let delay = connection.reconnectInSeconds
        guard connection.state == "reconnecting", delay > 0, !connection.offline else {
            // Connected, trying now, offline, failed or given up.
            reconnectTask?.cancel()
            reconnectTask = nil
            if retryAt != nil { retryAt = nil }
            return
        }
        guard reconnectTask == nil || reconnectGen != connection.retryGen else { return }
        reconnectTask?.cancel()
        let gen = connection.retryGen
        reconnectGen = gen
        retryAt = Date().addingTimeInterval(Double(delay))
        reconnectTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Int(delay)))
            guard let self, !Task.isCancelled else { return }
            self.update(.retryTimer(retryGen: gen))
        }
    }

    private func cancelActiveHttpTasks() {
        for task in activeHttpTasks.values {
            task.cancel()
        }
        activeHttpTasks.removeAll()
    }

    /// Probes the currently open WebSocket or direct RPC stream immediately
    /// (on wake or return within grace) so dead NAT/half-open connections drop
    /// in seconds instead of waiting for keepalive/idle timeouts.
    func probeActiveSocket() {
        if usingDirectRpc, let reqId = directRpcRequestId {
            let gen = directRpcLock.withLock { directRpcGen }
            directRpcProbeTask?.cancel()
            let probeStartedNs = DispatchTime.now().uptimeNanoseconds
            tunnel.sendRpc(#"{"_tag":"Ping"}"#) { [weak self] reason in
                Task { @MainActor in
                    guard let self, self.isDirectRpcCurrent(gen), self.usingDirectRpc else { return }
                    self.closeDirectRpc()
                    self.emit(.closed(reason: "The connection dropped: \(reason)"), reqId)
                }
            }
            directRpcProbeTask = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .seconds(4))
                guard let self, !Task.isCancelled, self.isDirectRpcCurrent(gen), self.usingDirectRpc else { return }
                let lastSeen = self.directRpcSeenLock.withLock { self.directRpcLastSeenNs }
                if lastSeen < probeStartedNs {
                    self.closeDirectRpc()
                    self.emit(.closed(reason: "The connection stopped answering."), reqId)
                }
            }
            return
        }
        if let task = socket, opening == nil, let reqId = socketRequestId {
            let pong = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .seconds(4))
                guard let self, !Task.isCancelled, self.socket === task else { return }
                self.dropSocket(task, reqId, reason: "The connection stopped answering.")
            }
            task.sendPing { [weak self] error in
                pong.cancel()
                guard let error else { return }
                Task { @MainActor in
                    guard let self, self.socket === task else { return }
                    self.dropSocket(task, reqId, reason: "The connection dropped: \(error.localizedDescription)")
                }
            }
        }
    }

    // MARK: Background

    #if os(iOS)
    /// Leaving the app for a moment (a glance at another app, a lock) keeps
    /// the connection: the socket stays open for the time iOS allows, and is
    /// closed only when that runs out.
    func enterBackground() {
        guard backgroundTask == .invalid else { return }
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Keep the connection") { [weak self] in
            // Out of time: the task must end before this handler returns, or
            // iOS stops the app. The core is told to suspend all the same.
            MainActor.assumeIsolated { self?.endGrace(suspend: true, expired: true) }
        }
        // Within the time iOS actually gives (less when launched in the
        // background), with room for the core to save and close.
        let remaining = UIApplication.shared.backgroundTimeRemaining
        let grace = remaining.isFinite ? max(1, min(25, remaining - 5)) : 25
        backgroundGrace = Task { [weak self] in
            try? await Task.sleep(for: .seconds(grace))
            guard let self, !Task.isCancelled else { return }
            self.endGrace(suspend: true)
        }
        if backgroundTask == .invalid { endGrace(suspend: true) }
    }

    func enterForeground() {
        if backgroundTask != .invalid {
            // Back within the grace period: keep the connection, but probe immediately.
            endGrace(suspend: false)
            update(.networkChanged)
            probeActiveSocket()
            return
        }
        startResumeIfNeeded()
    }

    private func startResumeIfNeeded() {
        guard resumeTask == nil else { return }
        resumeTask = Task { [weak self] in
            defer { self?.resumeTask = nil }
            await self?.resumeSuspended()
        }
    }

    /// iOS takes a suspended app's listening port: the tunnel's is checked
    /// before the core reuses it.
    private func resumeSuspended() async {
        if let request = tunnelRequest, let status = await tunnel.status(), tunnelRequest == request {
            emitTunnel(.status(connected: status.connected, path: status.path ?? "", rttMs: UInt32(min(max(status.rttMs ?? 0, 0), 60_000)), error: status.error ?? "", listening: status.listening ?? true), request)
        }
        update(.resume)
    }

    /// A moment in the background (a push woke the app): acquire the background
    /// task BEFORE awaiting tunnel status so iOS cannot suspend mid-resume.
    func wakeInBackground() {
        guard launched, UIApplication.shared.applicationState != .active, backgroundTask == .invalid else { return }
        enterBackground()
        startResumeIfNeeded()
    }

    private func endGrace(suspend: Bool, expired: Bool = false) {
        backgroundGrace?.cancel()
        backgroundGrace = nil
        let task = backgroundTask
        backgroundTask = .invalid
        if expired {
            if task != .invalid { UIApplication.shared.endBackgroundTask(task) }
            update(.suspend)
            return
        }
        let end: @MainActor @Sendable () -> Void = {
            if task != .invalid { UIApplication.shared.endBackgroundTask(task) }
        }
        // Suspending saves drafts and closes the socket: iOS may stop the app
        // as soon as the task ends, so it ends once the core has done both.
        if suspend { update(.suspend, then: end) } else { end() }
    }
    #endif

    // MARK: Tunnel

    private func runTunnel(_ op: TunnelOperation, requestId: UInt32) {
        switch op {
        case .start(let ticket):
            tunnelPoll?.cancel()
            tunnelPoll = nil
            tunnelRequest = requestId
            Task { [weak self, store] in
                let key = await Task.detached(priority: .userInitiated) { store.deviceKey() }.value
                guard let self, self.tunnelRequest == requestId else { return }
                guard let key else {
                    self.emitTunnel(.failed(reason: "This device's key could not be read from the Keychain. Unlock the device and try again."), requestId)
                    return
                }
                self.tunnel.start(key: key, ticket: ticket) { [weak self] result in
                    Task { @MainActor in
                        // Stopped or replaced while starting: the worker's queue
                        // stops it again; nothing to report.
                        guard let self, self.tunnelRequest == requestId else { return }
                        switch result {
                        case .success(let port):
                            self.emitTunnel(.started(port: port), requestId)
                            self.pollTunnel(requestId)
                        case .failure(let error):
                            self.emitTunnel(.failed(reason: error.message), requestId)
                        }
                    }
                }
            }
        case .networkChanged:
            tunnel.networkChanged()
        case .stop:
            tunnelPoll?.cancel()
            tunnelPoll = nil
            tunnelRequest = nil
            tunnel.stop()
        }
    }

    private func emitTunnel(_ output: TunnelOutput, _ requestId: UInt32) {
        // swiftlint:disable:next force_try
        resolve(requestId, try! output.bincodeSerialize())
    }

    /// Streams the bridge's path and round-trip time while it runs.
    private func pollTunnel(_ requestId: UInt32) {
        tunnelPoll?.cancel()
        tunnelPoll = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, self.tunnelRequest == requestId else { return }
                let status = await self.tunnel.status()
                guard !Task.isCancelled, self.tunnelRequest == requestId else { return }
                if let status {
                    self.emitTunnel(.status(connected: status.connected, path: status.path ?? "", rttMs: UInt32(min(max(status.rttMs ?? 0, 0), 60_000)), error: status.error ?? "", listening: status.listening ?? true), requestId)
                    if status.listening == false { return }
                }
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    // MARK: Local server

    /// The server on this machine: its descriptor file, watched for the
    /// core, and a sign-in request written beside it. Only a Mac has one.
    private func runLocal(_ op: LocalOperation, requestId: UInt32) {
        #if os(macOS)
        switch op {
        case .watch:
            localWatch?.cancel()
            localWatch = Task { [weak self] in
                // What the core was last told; `nil` before the first answer.
                var reported: LocalOutput?
                while !Task.isCancelled {
                    // The file is read off the main thread.
                    let text = await Task.detached(priority: .utility) { localServerDescriptor() }.value
                    // Cancelled while reading: a newer watch (or a new core) took over.
                    guard !Task.isCancelled else { return }
                    let output = LocalOutput.descriptor(text: text.isEmpty ? nil : text)
                    if output != reported {
                        reported = output
                        self?.emitLocal(output, requestId)
                    }
                    try? await Task.sleep(for: .seconds(5))
                }
            }
        case .request:
            Task { [weak self] in
                // `<id> <secret>`, or nothing when no request could be written.
                let made = await Task.detached(priority: .userInitiated) { localServerRequest() }.value
                let parts = made.split(separator: " ", maxSplits: 1, omittingEmptySubsequences: false)
                let output: LocalOutput = parts.count == 2 && !parts[0].isEmpty && !parts[1].isEmpty
                    ? .request(id: String(parts[0]), secret: String(parts[1]))
                    : .unavailable
                self?.emitLocal(output, requestId)
            }
        }
        #else
        // No server runs beside the app here.
        switch op {
        case .watch: emitLocal(.descriptor(text: nil), requestId)
        case .request: emitLocal(.unavailable, requestId)
        }
        #endif
    }

    private func emitLocal(_ output: LocalOutput, _ requestId: UInt32) {
        // swiftlint:disable:next force_try
        resolve(requestId, try! output.bincodeSerialize())
    }

    // MARK: Notifications

    /// Notifications need an app bundle (the CLI smoke tool has none).
    private var notifications: UNUserNotificationCenter? {
        Bundle.main.bundleIdentifier == nil ? nil : UNUserNotificationCenter.current()
    }

    private func post(_ note: NotifyOperation) {
        #if os(iOS)
        let prefs = DeviceNotificationPrefs.load()
        if prefs.isPausedNow || prefs.isMuted(threadId: note.threadId) {
            return
        }
        // In the foreground, a tap of the phone says the same.
        if UIApplication.shared.applicationState == .active {
            UINotificationFeedbackGenerator().notificationOccurred(note.body == "Failed" ? .error : note.body == "Finished" ? .success : .warning)
        }
        #endif
        guard let center = notifications else { return }
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.body = note.body
        content.threadIdentifier = note.threadId
        // Like a push: the server, and for an approval its request and the
        // Allow / Decline buttons.
        var info: [String: String] = ["threadId": note.threadId]
        if !note.environmentId.isEmpty { info["environmentId"] = note.environmentId }
        if let request = note.requestId {
            info["requestId"] = request
            content.categoryIdentifier = "APPROVAL"
        }
        content.userInfo = info
        #if os(iOS)
        let mode: DeviceAlertMode = if note.body == "Needs your answer" {
            prefs.questions
        } else if note.body == "Needs a secret" {
            prefs.secrets
        } else if note.requestId != nil || note.body.hasPrefix("Needs") {
            prefs.approvals
        } else if note.body == "Plan ready" {
            prefs.planReady
        } else if note.body == "Failed" || note.body == "Paused for rate limit" {
            prefs.failures
        } else {
            prefs.completions
        }
        if mode == .off { return }
        switch mode {
        case .timeSensitive:
            content.interruptionLevel = .timeSensitive
            content.sound = .default
        case .active:
            content.interruptionLevel = .active
            content.sound = .default
        case .passive:
            content.interruptionLevel = .passive
        case .off:
            return
        }
        let identifier = "thread:\(note.threadId)"
        #else
        // The core has applied this Mac's preferences; it says how loudly.
        switch note.level {
        case "time-sensitive":
            content.interruptionLevel = .timeSensitive
            content.sound = .default
        case "passive":
            content.interruptionLevel = .passive
        default:
            content.sound = .default
        }
        let identifier = UUID().uuidString
        #endif
        let request = UNNotificationRequest(identifier: identifier, content: content, trigger: nil)
        // Asked once, the first time there is something to say; after that
        // only posted (or not, if the answer was no).
        center.getNotificationSettings { settings in
            switch settings.authorizationStatus {
            case .notDetermined:
                center.requestAuthorization(options: [.alert, .sound, .badge]) { granted, _ in
                    if granted { center.add(request) }
                }
            case .denied: break
            default: center.add(request)
            }
        }
    }

    /// A notification was opened: `server` names the server for pushes;
    /// local notifications come from the current one.
    #if os(iOS)
    /// Executes an approval, question answer, or stop headlessly via
    /// `POST /api/domovoi/push/action` (falling back to WS on older servers)
    /// and awaits the confirmed outcome before returning.
    func performBackgroundAction(_ answer: ActivityAnswer, timeout: Duration = .seconds(12)) async -> ActivityActionOutcome {
        let actionId = answer.id
        let (kind, questionId, text): (String, String?, String?) = switch answer.kind {
        case .decision(let d): (d, nil, nil)
        case .answer(let q, let t): ("answer", q, t)
        case .stop: ("stop", nil, nil)
        }
        let outcome = await withCheckedContinuation { (cont: CheckedContinuation<ActivityActionOutcome, Never>) in
            actionWaiters[actionId] = cont
            queuedActions[actionId] = (answer.thread, kind == "stop" ? "working" : "approval")
            update(.backgroundAction(
                actionId: actionId,
                environmentId: answer.server,
                threadId: answer.thread,
                requestId: answer.request.isEmpty ? nil : answer.request,
                questionId: questionId,
                kind: kind,
                text: text
            ))
            if UIApplication.shared.applicationState != .active { enterBackground() }
            actionTimeouts[actionId]?.cancel()
            actionTimeouts[actionId] = Task { @MainActor [weak self] in
                try? await Task.sleep(for: timeout)
                guard let self, !Task.isCancelled else { return }
                self.actionTimeouts.removeValue(forKey: actionId)
                let queued = self.queuedActions.removeValue(forKey: actionId) != nil
                if let expired = self.actionWaiters.removeValue(forKey: actionId) {
                    expired.resume(returning: queued ? .needsApp("Not sent yet: open Domovoi") : .failed("Timed out"))
                }
            }
        }
        actionTimeouts.removeValue(forKey: actionId)?.cancel()
        if case .succeeded = outcome {
            clearDeliveredNotifications(forThread: answer.thread)
        } else if case .alreadyResolved = outcome {
            clearDeliveredNotifications(forThread: answer.thread)
        }
        return outcome
    }

    /// An action the core queued has arrived once the app is connected and its
    /// thread no longer shows what the action ends.
    private func settleQueuedActions() {
        guard let result = view.connection.actionResult, let action = queuedActions[result.actionId] else { return }
        guard result.status == "queued" else {
            queuedActions[result.actionId] = nil
            return
        }
        guard view.connection.state == "connected",
              let row = view.sidebar.pickableRows.first(where: { $0.id == action.thread }), row.status != action.waitsIn
        else { return }
        queuedActions[result.actionId] = nil
        actionWaiters.removeValue(forKey: result.actionId)?.resume(returning: .succeeded("Sent"))
    }

    /// Removes delivered local and APNs notifications belonging to `threadId`.
    func clearDeliveredNotifications(forThread threadId: String) {
        guard let center = notifications else { return }
        center.getDeliveredNotifications { list in
            let ids = list
                .filter { $0.request.identifier == "thread:\(threadId)" || ($0.request.content.userInfo["threadId"] as? String) == threadId }
                .map(\.request.identifier)
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }

    /// Sets the app icon badge to the exact count of threads waiting on the user.
    func syncBadgeCount() {
        let count = Int(view.sidebar.threadsNeedingAttention)
        notifications?.setBadgeCount(max(0, count))
    }

    /// Stop from a Live Activity: the turn under way in that thread.
    func stopThread(thread: String, server: String?) {
        update(.stopThread(environmentId: server ?? "", threadId: thread))
        if UIApplication.shared.applicationState != .active { enterBackground() }
    }

    #endif

    /// Opens a terminal from the thread list's attention rows: at once while
    /// connected; from the offline copy, by reconnecting to its server first
    /// (the core opens it once the server's terminals are back).
    func openTerminal(_ terminal: TerminalDetailView) {
        if view.connection.state == "connected" {
            update(.openTerminalAttention(threadId: terminal.threadId, terminalId: terminal.terminalId))
        } else {
            update(.openTerminalOnEnvironment(environmentId: view.connection.activeEnvironmentId, threadId: terminal.threadId, terminalId: terminal.terminalId))
        }
    }

    func openNotification(thread: String, server: String?) {
        #if os(macOS)
        NSApp.activate(ignoringOtherApps: true)
        #endif
        // The core holds a tap that arrives before saved servers are loaded.
        update(.openNotification(environmentId: server ?? "", threadId: thread))
        openedThread.send(thread)
    }

    #if os(macOS)
    /// Allow or Decline on an approval's notification, without opening the app.
    private func answerNotification(thread: String, server: String?, request: String, decision: String) {
        let action = UUID().uuidString
        notificationAnswers[action] = thread
        update(.backgroundAction(
            actionId: action, environmentId: server ?? "", threadId: thread, requestId: request,
            questionId: nil, kind: decision, text: nil
        ))
    }

    /// An answer that did not get through says so where it was given.
    private func reportNotificationAnswer() {
        guard !notificationAnswers.isEmpty, let result = view.connection.actionResult, result.status != "queued",
              let thread = notificationAnswers.removeValue(forKey: result.actionId),
              !result.ok, result.status != "already_resolved" else { return }
        let content = UNMutableNotificationContent()
        content.title = "Your answer was not sent"
        content.body = result.message
        content.threadIdentifier = thread
        content.userInfo = ["threadId": thread]
        notifications?.add(UNNotificationRequest(identifier: result.actionId, content: content, trigger: nil))
    }
    #endif

    // The completion-handler forms: with the async ones UIKit finishes the
    // response off the main thread and asserts (iOS). On iOS the app
    // delegate receives these (it must be the delegate before launch ends)
    // and hands taps to `openNotification`.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler completionHandler: @escaping @Sendable () -> Void) {
        let info = response.notification.request.content.userInfo
        let thread = info["threadId"] as? String
        let server = info["environmentId"] as? String
        #if os(macOS)
        let request = info["requestId"] as? String
        let decision: String? = switch response.actionIdentifier {
        case "ALLOW": "accept"
        case "ALLOW_SESSION": "acceptForSession"
        case "DECLINE": "decline"
        default: nil
        }
        if let thread, let request, let decision {
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self.answerNotification(thread: thread, server: server, request: request, decision: decision) }
                completionHandler()
            }
            return
        }
        #endif
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                if let thread { self.openNotification(thread: thread, server: server) }
            }
            completionHandler()
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification, withCompletionHandler completionHandler: @escaping @Sendable (UNNotificationPresentationOptions) -> Void) {
        let thread = notification.request.content.userInfo["threadId"] as? String
        DispatchQueue.main.async {
            MainActor.assumeIsolated { completionHandler(self.presentation(for: thread)) }
        }
    }

    /// In front: no banner for the thread on screen (its own card and the
    /// haptic say it), a banner for any other.
    func presentation(for thread: String?) -> UNNotificationPresentationOptions {
        if let thread, thread == view.thread?.id { return [] }
        return [.banner, .sound]
    }

    // MARK: HTTP

    private func perform(_ request: HttpRequest) async -> HttpResult {
        guard let url = URL(string: request.url) else { return .err(.url("Invalid URL")) }
        var urlRequest = URLRequest(url: url)
        urlRequest.httpMethod = request.method
        urlRequest.timeoutInterval = 30
        for header in request.headers {
            urlRequest.addValue(header.value, forHTTPHeaderField: header.name)
        }
        if !request.body.isEmpty {
            urlRequest.httpBody = Data(request.body)
            if urlRequest.value(forHTTPHeaderField: "Content-Type") == nil {
                urlRequest.setValue("application/json", forHTTPHeaderField: "Content-Type")
            }
        }
        do {
            let (data, response) = try await session.data(for: urlRequest)
            guard let http = response as? HTTPURLResponse else { return .err(.io("Not an HTTP response")) }
            var headers: [HttpHeader] = []
            headers.reserveCapacity(http.allHeaderFields.count)
            for (k, v) in http.allHeaderFields {
                if let name = k as? String, let value = v as? String {
                    headers.append(HttpHeader(name: name, value: value))
                }
            }
            return .ok(HttpResponse(status: UInt16(http.statusCode), headers: headers, body: [UInt8](data)))
        } catch {
            return .err(.io(error.localizedDescription))
        }
    }

    // MARK: WebSocket

    private func emit(_ event: SocketEvent, _ requestId: UInt32) {
        // swiftlint:disable:next force_try
        resolve(requestId, try! event.bincodeSerialize())
    }

    private func closeDirectRpc() {
        directRpcLock.withLock { directRpcGen &+= 1 }
        directRpcProbeTask?.cancel()
        directRpcProbeTask = nil
        directRpcRequestId = nil
        usingDirectRpc = false
        if directRpcStarted {
            directRpcStarted = false
            tunnel.closeRpc()
        }
    }

    private nonisolated func isDirectRpcCurrent(_ gen: UInt64) -> Bool {
        directRpcLock.withLock { directRpcGen == gen }
    }

    private func open(_ urlString: String, requestId: UInt32) {
        guard let url = URL(string: urlString) else {
            emit(.closed(reason: "Invalid server URL"), requestId)
            return
        }
        closeDirectRpc()
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        socketRequestId = nil
        opening = nil
        keepAlive?.invalidate()
        keepAlive = nil

        // For remote iroh tunnels, try the direct QUIC RPC stream first (no HTTP,
        // no loopback TCP, no WebSocket framing), falling back to WebSocket if
        // the server doesn't support `domovoi/rpc/1`.
        if tunnelRequest != nil,
           url.host == "127.0.0.1",
           let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
           let ticket = comps.queryItems?.first(where: { $0.name == "wsTicket" })?.value,
           !ticket.isEmpty,
           let protoStr = comps.queryItems?.first(where: { $0.name == "protocol" })?.value,
           let proto = UInt32(protoStr) {
            let gen = directRpcLock.withLock {
                directRpcGen &+= 1
                return directRpcGen
            }
            directRpcStarted = true
            let traceNeedle = trace.flatMap { $0.data(using: .utf8) }
            tunnel.openRpc(ticket: ticket, protocol: proto) { [weak self] result in
                guard let strongSelf = self else { return }
                Task { @MainActor [weak self = strongSelf] in
                    guard let self, self.isDirectRpcCurrent(gen) else { return }
                    switch result {
                    case .success:
                        self.usingDirectRpc = true
                        self.directRpcRequestId = requestId
                        self.directRpcSeenLock.withLock {
                            self.directRpcLastSeenNs = DispatchTime.now().uptimeNanoseconds
                        }
                        self.emit(.opened, requestId)
                        self.tunnel.readRpcLoop(
                            isActive: { [weak self] in self?.isDirectRpcCurrent(gen) ?? false },
                            onFrame: { [weak self] data, receivedAt, ack in
                                guard let self else { ack(); return }
                                self.directRpcSeenLock.withLock {
                                    self.directRpcLastSeenNs = receivedAt
                                }
                                if let traceNeedle, data.range(of: traceNeedle) != nil {
                                    print("<< \(String(decoding: data.prefix(300), as: UTF8.self))")
                                }
                                self.engine.resolveSocketMessage(requestId, data, socketReceived: receivedAt, then: ack)
                            },
                            onClosed: { [weak self] reason in
                                Task { @MainActor in
                                    guard let self, self.isDirectRpcCurrent(gen) else { return }
                                    self.closeDirectRpc()
                                    self.emit(.closed(reason: reason), requestId)
                                }
                            }
                        )
                    case .failure:
                        // Server doesn't serve direct QUIC RPC (or refused); fall back to WebSocket.
                        self.directRpcStarted = false
                        self.openWebSocket(url, requestId: requestId)
                    }
                }
            }
            return
        }
        openWebSocket(url, requestId: requestId)
    }

    private func openWebSocket(_ url: URL, requestId: UInt32) {
        let task = session.webSocketTask(with: url)
        task.maximumMessageSize = 64 * 1024 * 1024
        socket = task
        socketRequestId = requestId
        opening = task
        task.resume()
        // URLSessionWebSocketTask has no open callback; a ping answered means the
        // handshake (including the ticket check) succeeded.
        task.sendPing { [weak self] error in
            Task { @MainActor in
                guard let self, self.socket === task, self.opening === task else { return }
                self.opening = nil
                if let error {
                    self.socket = nil
                    self.socketRequestId = nil
                    task.cancel(with: .goingAway, reason: nil)
                    self.emit(.closed(reason: "Connection failed: \(error.localizedDescription)"), requestId)
                    return
                }
                self.emit(.opened, requestId)
                self.listen(task, requestId: requestId)
                self.startKeepAlive(task, requestId: requestId)
            }
        }
        // A handshake that never completes (a server that stopped answering).
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard let self, self.socket === task, self.opening === task else { return }
            self.opening = nil
            self.socket = nil
            self.socketRequestId = nil
            task.cancel(with: .goingAway, reason: nil)
            self.emit(.closed(reason: "The server did not answer."), requestId)
        }
    }

    /// Pings an open socket now and then: a connection that died without a
    /// word (Wi-Fi gone, a NAT that forgot it) is noticed in seconds, not
    /// when TCP gives up.
    private func startKeepAlive(_ task: URLSessionWebSocketTask, requestId: UInt32) {
        keepAlive?.invalidate()
        let timer = Timer(timeInterval: 20, repeats: true) { [weak self] timer in
            nonisolated(unsafe) let timer = timer
            MainActor.assumeIsolated {
                guard let self, self.socket === task else {
                    timer.invalidate()
                    return
                }
                let pong = Task { @MainActor [weak self] in
                    try? await Task.sleep(for: .seconds(10))
                    guard let self, self.socket === task, !Task.isCancelled else { return }
                    self.dropSocket(task, requestId, reason: "The connection stopped answering.")
                }
                task.sendPing { [weak self] error in
                    pong.cancel()
                    // A failed ping is a dead connection, not an answer.
                    guard let error else { return }
                    Task { @MainActor in
                        guard let self, self.socket === task else { return }
                        self.dropSocket(task, requestId, reason: "The connection dropped: \(error.localizedDescription)")
                    }
                }
            }
        }
        // `.common`: keeps pinging while the user scrolls.
        RunLoop.main.add(timer, forMode: .common)
        keepAlive = timer
    }

    private func dropSocket(_ task: URLSessionWebSocketTask, _ requestId: UInt32, reason: String) {
        socket = nil
        socketRequestId = nil
        keepAlive?.invalidate()
        keepAlive = nil
        task.cancel(with: .goingAway, reason: nil)
        emit(.closed(reason: reason), requestId)
    }

    /// Reads the socket's frames into the core. A frame goes from
    /// URLSession's queue straight to the core's, never through the main
    /// thread; the next one is read once the core has applied it, so a
    /// server that sends faster than the core applies waits in the socket.
    private func listen(_ task: URLSessionWebSocketTask, requestId: UInt32) {
        Self.read(task, requestId, engine, current, trace) { [weak self] reason in
            guard let self, self.socket === task else { return }
            self.socket = nil
            self.socketRequestId = nil
            self.keepAlive?.invalidate()
            self.keepAlive = nil
            self.emit(.closed(reason: reason), requestId)
        }
    }

    private nonisolated static func read(
        _ task: URLSessionWebSocketTask, _ requestId: UInt32, _ engine: CoreEngine, _ current: CurrentSocket, _ trace: String?,
        failed: @escaping @MainActor @Sendable (String) -> Void
    ) {
        task.receive { result in
            guard current.task === task else { return }
            let next: @Sendable () -> Void = { read(task, requestId, engine, current, trace, failed: failed) }
            let message: @Sendable (Data) -> Void = { utf8 in
                let received = Perf.now()
                if let trace {
                    let preview = String(decoding: utf8.prefix(1000), as: UTF8.self)
                    if preview.contains(trace) { print("<< \(preview)") }
                }
                engine.resolveSocketMessage(requestId, utf8, socketReceived: received, then: next)
            }
            switch result {
            case .success(.string(let text)): message(Data(text.utf8))
            case .success(.data(let data)): message(data)
            case .success: next()
            case .failure(let error):
                let reason = error.localizedDescription
                DispatchQueue.main.async { MainActor.assumeIsolated { failed(reason) } }
            }
        }
    }
}

/// The socket in use, readable from the queue its frames arrive on.
final class CurrentSocket: @unchecked Sendable {
    private let lock = NSLock()
    private var held: URLSessionWebSocketTask?

    var task: URLSessionWebSocketTask? {
        get {
            lock.lock()
            defer { lock.unlock() }
            return held
        }
        set {
            lock.lock()
            held = newValue
            lock.unlock()
        }
    }
}

/// The Rust core on a queue of its own. Every call into it (an event, an
/// effect's answer, reading the view) runs there, one at a time and in the
/// order sent, so the main thread never runs or waits for the core: a long
/// thread's frame is megabytes of JSON to parse and a view to build.
///
/// The core's effects are handed on from here: the store is answered on this
/// queue, a render reads the view here, and the rest go to the main actor in
/// the order the core asked for them.
final class CoreEngine: @unchecked Sendable {
    private let queue = DispatchQueue(label: "domovoi.core", qos: .userInteractive)
    /// Decodes `ViewDelta` bincode, patches `ThreadPageState`, and builds
    /// `PreparedTranscriptLine`s off both the main thread and `domovoi.core`,
    /// pipelining Rust core work with Swift view preparation in strict FIFO order.
    private let prepQueue = DispatchQueue(label: "domovoi.prep", qos: .userInteractive)
    /// Offline copies (`cache:` keys, megabytes) are written here, so the
    /// core's queue doesn't wait on the disk. Reads and deletes of them go
    /// through it too, after any write still pending.
    private let cacheQueue = DispatchQueue(label: "domovoi.cache", qos: .utility)
    private let ffi = CoreFfi()
    private let store: SecureStore
    // Only touched on `prepQueue`.
    private var page = ThreadPageState()
    private var sideChatState = SideChatPageState()
    private var parts = PatchedParts()
    private var activeEnvironmentId = ""
    private var lastSnapshotSaveNs: UInt64 = 0
    private var cachedTraceThreadId = ""
    private var cachedTraceNeedle = Data()
    // Only touched on `queue`.
    private var threadSwitch: ThreadSwitchTrace?
    private var firstSwitchView = false
    private var switchResumesStream = false
    private var lastSocketReceived: UInt64?
    private var viewScheduled = false
    private var scheduledGeneration: UInt64 = 0
    private var pendingImmediate = false
    private var perform: (@MainActor @Sendable (UncheckedSendable<Request>) -> Void)?
    private var show: (@MainActor @Sendable (UncheckedSendable<ViewUpdate>) -> Void)?
    private var relaunch: (@MainActor @Sendable () -> Void)?
    // Under `lock`: the changes the main actor has not shown yet.
    private let lock = NSLock()
    private var waiting: ViewUpdate?

    init(store: SecureStore) {
        self.store = store
    }

    #if DEBUG
    /// With `DOMOVOI_GALLERY=<file>`, the recorded view the app shows in place of
    /// the core's own (`tools/chat-gallery.sh`).
    static let gallery: Data? = ProcessInfo.processInfo.environment["DOMOVOI_GALLERY"]
        .flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0)) }
    #endif

    #if DEBUG
    /// A recorded delta, applied as a render of the core's would be.
    func replay(_ bytes: Data) -> ViewUpdate {
        prepQueue.sync { decode(bytes: bytes, start: Perf.now(), built: Perf.now(), trace: nil, firstSwitchView: false, switchResumesStream: false, lastSocketReceived: nil) }
    }
    #endif

    /// The core's first view (every part), read before any event.
    func first() -> ViewUpdate {
        var bytes = queue.sync { ffi.view() }
        #if DEBUG
        if let gallery = Self.gallery { bytes = gallery }
        #endif
        return prepQueue.sync { decode(bytes: bytes, start: Perf.now(), built: Perf.now(), trace: nil, firstSwitchView: false, switchResumesStream: false, lastSocketReceived: nil) }
    }

    /// Who carries out the main actor's effects and shows the view. Set once,
    /// before the first event.
    func attach(
        perform: @escaping @MainActor @Sendable (UncheckedSendable<Request>) -> Void,
        show: @escaping @MainActor @Sendable (UncheckedSendable<ViewUpdate>) -> Void,
        relaunch: @escaping @MainActor @Sendable () -> Void
    ) {
        queue.sync {
            self.perform = perform
            self.show = show
            self.relaunch = relaunch
        }
    }

    /// An event for the core. `then` runs on the main actor after the
    /// effects the event asked of it.
    func send(_ event: [UInt8], selection: ThreadSwitchTrace? = nil, then: (@MainActor @Sendable () -> Void)? = nil) {
        queue.async {
            if let selection {
                self.threadSwitch = selection
                self.firstSwitchView = true
                self.switchResumesStream = false
                self.lastSocketReceived = nil
                self.pendingImmediate = true
                selection.mark("thread core dequeued")
            }
            let effects = self.ffi.update(data: Data(event))
            self.checkReset()
            self.process(effects)
            if let then {
                DispatchQueue.main.async { MainActor.assumeIsolated { then() } }
            }
        }
    }

    /// An effect's answer, from any thread. `then` runs on the core's queue
    /// once the answer has been applied.
    func resolve(_ id: UInt32, _ output: [UInt8], socketReceived: UInt64? = nil, then: (@Sendable () -> Void)? = nil) {
        queue.async {
            if self.threadSwitch != nil, let socketReceived {
                self.lastSocketReceived = socketReceived
                self.pendingImmediate = true
            }
            let effects = self.ffi.resolve(id: id, data: Data(output))
            self.checkReset()
            self.process(effects)
            then?()
        }
    }

    /// Fast path for incoming socket text frames: passes raw UTF-8 bytes directly
    /// to Rust without Swift bincode-serializing the string into a `[UInt8]`.
    func resolveSocketMessage(_ id: UInt32, _ utf8: Data, socketReceived: UInt64? = nil, then: (@Sendable () -> Void)? = nil) {
        queue.async {
            if let trace = self.threadSwitch, self.firstSwitchView, let socketReceived {
                if self.cachedTraceThreadId != trace.threadID {
                    self.cachedTraceThreadId = trace.threadID
                    self.cachedTraceNeedle = Data(trace.threadID.utf8)
                }
                if utf8.range(of: self.cachedTraceNeedle) != nil {
                    self.lastSocketReceived = socketReceived
                    self.pendingImmediate = true
                }
            }
            let effects = self.ffi.resolveSocketMessage(id: id, utf8: utf8)
            self.checkReset()
            self.process(effects)
            then?()
        }
    }

    private func process(_ effects: Data) {
        dispatchPrecondition(condition: .onQueue(queue))
        // swiftlint:disable:next force_try
        let requests = try! [Request].bincodeDeserialize(data: effects)
        for request in requests {
            if firstSwitchView, let trace = threadSwitch,
               case .socket(.send(let frame)) = request.effect,
               frame.contains("\"tag\":\"orchestration.subscribeThread") {
                let mode = frame.contains("\"tag\":\"orchestration.subscribeThreadWindow\"") ? "window" : "full"
                switchResumesStream = frame.contains("\"afterSequence\":")
                trace.mark("thread subscription", "\(mode), \(switchResumesStream ? "resume" : "snapshot")")
            }
            switch request.effect {
            case .render:
                let immediate = pendingImmediate
                pendingImmediate = false
                scheduleView(immediate: immediate)
            case .store(let op):
                if case .load(let key) = op, key.hasPrefix("cache:") {
                    // Read large offline cache files asynchronously so `domovoi.core`
                    // stays responsive for UI, keychain, and socket setup events.
                    let reqId = request.id
                    let start = Perf.now()
                    cacheQueue.async { [weak self, store] in
                        let loaded = store.load(key)
                        SidebarTrace.shared.mark("cache loaded", "\(loaded?.utf8.count ?? 0) bytes, \(Perf.ms(start, Perf.now())) ms")
                        guard let self else { return }
                        // swiftlint:disable:next force_try
                        let payload = try! StoreOutput.value(value: loaded).bincodeSerialize()
                        self.queue.async {
                            let effects = self.ffi.resolve(id: reqId, data: Data(payload))
                            self.checkReset()
                            self.process(effects)
                        }
                    }
                    continue
                }
                let value: String?
                switch op {
                case .load(let key): value = store.load(key)
                case .save(let key, let v) where key.hasPrefix("cache:"):
                    cacheQueue.async { [store] in
                        let start = Perf.now()
                        store.save(key, v)
                        Perf.log("cache save", since: start, detail: "\(v.utf8.count) bytes")
                    }
                    value = nil
                case .save(let key, let v):
                    store.save(key, v)
                    value = nil
                case .delete(let key) where key.hasPrefix("cache:"):
                    // After the saves queued before it: a forgotten server's
                    // copy must not be written back once it is deleted.
                    cacheQueue.async { [store] in _ = store.delete(key) }
                    value = nil
                case .delete(let key):
                    store.delete(key)
                    value = nil
                }
                // swiftlint:disable:next force_try
                let effects = ffi.resolve(id: request.id, data: Data(try! StoreOutput.value(value: value).bincodeSerialize()))
                checkReset()
                process(effects)
            default:
                // One at a time, so the main actor carries them out in the
                // order the core asked, whatever was answered here meanwhile.
                guard let perform else { continue }
                let request = UncheckedSendable(request)
                DispatchQueue.main.async { MainActor.assumeIsolated { perform(request) } }
            }
        }
    }

    /// After a panic the core was replaced: what was built from its deltas
    /// goes (the next delta is the new core's whole view), and the main actor
    /// starts it again.
    private func checkReset() {
        dispatchPrecondition(condition: .onQueue(queue))
        guard ffi.takeReset() else { return }
        prepQueue.async {
            self.page = ThreadPageState()
            self.sideChatState = SideChatPageState()
            self.parts = PatchedParts()
            self.activeEnvironmentId = ""
        }
        threadSwitch = nil
        scheduleView()
        if let relaunch {
            DispatchQueue.main.async { MainActor.assumeIsolated { relaunch() } }
        }
    }

    /// A burst of renders (a streaming reply, a batch of replies) is read
    /// once: after what is already queued, and at most every 8 ms.
    /// User-initiated thread switches and their arriving snapshots bypass the
    /// 8 ms coalescing delay so chat switches feel instant.
    private func scheduleView(immediate: Bool = false) {
        if immediate {
            viewScheduled = true
            scheduledGeneration &+= 1
            let generation = scheduledGeneration
            queue.async {
                guard self.scheduledGeneration == generation, self.viewScheduled else { return }
                self.deliverView()
            }
            return
        }
        guard !viewScheduled else { return }
        viewScheduled = true
        scheduledGeneration &+= 1
        let generation = scheduledGeneration
        queue.asyncAfter(deadline: .now() + .milliseconds(8)) {
            guard self.scheduledGeneration == generation, self.viewScheduled else { return }
            self.deliverView()
        }
    }

    private func deliverView() {
        // Cleared before the view is read: a render asked for while it is
        // being built gets a read of its own.
        viewScheduled = false
        #if DEBUG
        if Self.gallery != nil { return }
        #endif
        let start = Perf.now()
        let bytes = ffi.view()
        let built = Perf.now()
        // A panic while building the view: `bytes` is the new core's whole view.
        checkReset()
        let trace = threadSwitch
        let isFirstSwitch = firstSwitchView
        let resumes = switchResumesStream
        let received = lastSocketReceived
        let bytesData = UncheckedSendable(bytes)
        prepQueue.async {
            let (update, clearSwitch) = self.decodeWithStatus(
                bytes: bytesData.value,
                start: start,
                built: built,
                trace: trace,
                firstSwitchView: isFirstSwitch,
                switchResumesStream: resumes,
                lastSocketReceived: received
            )
            if clearSwitch {
                self.queue.async {
                    if self.threadSwitch === trace {
                        self.threadSwitch = nil
                    }
                }
            }
            if isFirstSwitch && update.threadSwitch != nil {
                self.queue.async {
                    if self.threadSwitch === trace {
                        self.firstSwitchView = false
                    }
                }
            }
            self.lock.lock()
            let posted = self.waiting != nil
            if let existing = self.waiting {
                existing.merge(with: update)
            } else {
                self.waiting = update
            }
            self.lock.unlock()
            // A main thread that is behind shows the changes it missed at once.
            guard !posted, let show = self.show else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.lock.lock()
                    let update = self.waiting
                    self.waiting = nil
                    self.lock.unlock()
                    if let update { show(UncheckedSendable(update)) }
                }
            }
        }
    }

    private func decode(
        bytes: Data,
        start: UInt64,
        built: UInt64,
        trace: ThreadSwitchTrace?,
        firstSwitchView: Bool,
        switchResumesStream: Bool,
        lastSocketReceived: UInt64?
    ) -> ViewUpdate {
        decodeWithStatus(
            bytes: bytes,
            start: start,
            built: built,
            trace: trace,
            firstSwitchView: firstSwitchView,
            switchResumesStream: switchResumesStream,
            lastSocketReceived: lastSocketReceived
        ).update
    }

    /// Decodes the core's delta on `domovoi.prep` and applies the thread page's patch.
    private func decodeWithStatus(
        bytes: Data,
        start: UInt64,
        built: UInt64,
        trace: ThreadSwitchTrace?,
        firstSwitchView: Bool,
        switchResumesStream: Bool,
        lastSocketReceived: UInt64?
    ) -> (update: ViewUpdate, clearSwitch: Bool) {
        dispatchPrecondition(condition: .onQueue(prepQueue))
        let state = Perf.signposter.beginInterval("read view")
        // swiftlint:disable:next force_try
        let delta: ViewDelta = try! .bincodeDeserialize(data: bytes)
        let decoded = Perf.now()
        let sidebar = delta.sidebar.flatMap { parts.apply($0) }
        if let sidebar, (!sidebar.projects.isEmpty || !sidebar.sections.isEmpty) {
            SidebarTrace.shared.mark("sidebar decoded", "bytes \(bytes.count), decode \(Perf.ms(built, decoded)) ms, projects \(sidebar.projects.count), sections \(sidebar.sections.count)")
        }
        if let envId = delta.connection?.activeEnvironmentId, envId != activeEnvironmentId {
            activeEnvironmentId = envId
            page.clearCache()
            sideChatState = SideChatPageState()
        }
        let wasLoading = page.page?.loading ?? false
        var appliedPage: ThreadPageView?? = nil
        var appliedLines: [PreparedTranscriptLine]? = nil
        if let threadChange = delta.thread {
            let (p, l) = self.page.apply(threadChange)
            appliedPage = .some(p)
            appliedLines = l
        }
        var appliedSideChat: SideChatView?? = nil
        var appliedSideChatLines: [PreparedTranscriptLine]? = nil
        var sideChatRowsChanged = false
        if let sideChatChange = delta.sideChat {
            let (sc, l, changed) = self.sideChatState.apply(sideChatChange)
            appliedSideChat = .some(sc)
            appliedSideChatLines = l
            sideChatRowsChanged = changed
        }
        let update = ViewUpdate(delta, thread: appliedPage, lines: appliedLines, sideChat: appliedSideChat)
        update.sideChatLines = appliedSideChatLines
        update.sideChatRowsChanged = sideChatRowsChanged
        update.sidebar = sidebar
        update.composer = delta.composer.map { parts.apply($0) }
        update.settings = delta.settings.flatMap { parts.apply($0) }
        if let panelPatch = delta.panel, let panel = parts.apply(panelPatch) {
            update.panel = panel
            update.panelChromeChanged = panelPatch.chrome != nil
            update.panelDiffChanged = panelPatch.diff != nil
            update.panelTerminalChanged = panelPatch.terminal != nil
            update.panelFilesTreeChanged = panelPatch.files?.tree != nil
            update.panelFilePreviewChanged = panelPatch.files?.preview != nil
            update.panelArtifactPreviewChanged = panelPatch.files?.artifactPreview != nil
            update.panelGitChanged = panelPatch.git != nil
            update.panelArtifactsChanged = panelPatch.artifacts != nil
            if let pv = panelPatch.files?.preview?.preview,
               !pv.loading, pv.error == nil, pv.imageUrl == nil {
                let key = "\(panel.files.root)|\(pv.path)|\(pv.version)"
                let built = CodeHighlight.attributedString(spans: pv.spans, fallback: pv.text)
                update.precomputedPreview = (key, UncheckedSendable(built))
            }
        }
        var clearSwitch = false
        if let trace, let current = self.page.page, current.id == trace.threadID {
            if firstSwitchView || wasLoading && !current.loading {
                update.threadSwitch = trace
                let source = current.loading ? "loading" : switchResumesStream ? "cached" : "ready"
                trace.mark("thread view built", "\(source), rows \(current.items.count), bytes \(bytes.count), core \(Perf.ms(start, built)) ms, decode \(Perf.ms(built, decoded)) ms, patch and grouping \(Perf.ms(decoded, Perf.now())) ms")
                if !current.loading, !switchResumesStream, let received = lastSocketReceived {
                    trace.mark("thread view ready after socket", "latest processed frame \(Perf.ms(received, Perf.now())) ms ago")
                }
            }
            if !current.loading { clearSwitch = true }
        }
        Perf.signposter.endInterval("read view", state, "\(bytes.count) bytes")
        Perf.log("read view", since: start, detail: "\(bytes.count) bytes, core \(Perf.ms(start, built)) ms")
        return (update, clearSwitch)
    }

    func saveLaunchSnapshot(connection: ConnectionView, sidebar: SidebarView, force: Bool = false) {
        let now = Perf.now()
        guard force || now &- lastSnapshotSaveNs > 1_500_000_000 else { return }
        guard !connection.activeEnvironmentId.isEmpty,
              (!sidebar.projects.isEmpty || !sidebar.sections.isEmpty) else { return }
        lastSnapshotSaveNs = now
        let conn = UncheckedSendable(connection)
        let side = UncheckedSendable(sidebar)
        cacheQueue.async {
            LaunchSnapshotStore.save(connection: conn.value, sidebar: side.value)
        }
    }
}

/// The core's view model, split so SwiftUI observes each part on its own.
/// `apply` assigns only the parts that changed.
@MainActor
@Observable
final class LiveView {
    private(set) var connection: ConnectionView
    private(set) var toast: ToastView?
    private(set) var sidebar: SidebarView
    /// Narrow sidebar properties so views needing only selection, projects, or
    /// waiting rows never redraw on unrelated sidebar row updates.
    private(set) var sidebarSelectedThreadId: String?
    private(set) var sidebarSelectedProjectId: String?
    private(set) var sidebarWaitingRows: [ThreadRowView] = []
    /// The projects without a folder of their own.
    private(set) var sidebarScratchIds: Set<String> = []
    private(set) var sidebarRevision = 0
    private(set) var route: String
    /// The open thread with its rows: a new value for every streamed token.
    /// No view's body reads it (`tools/apple/check-thread-reads.sh`): `page` has the
    /// rest, `lines` the rows.
    private(set) var thread: ThreadPageView?
    /// The open thread without its rows (`items` is empty): assigned when the
    /// core sends its header again, never for a token.
    private(set) var page: ThreadPageView?
    /// The open thread's id, apart from the thread: views that only need
    /// which thread is open don't redraw on every streamed token.
    private(set) var threadId: String?
    /// Retry is off (the provider can't run), apart from the composer:
    /// the transcript doesn't redraw on every keystroke.
    private(set) var retryBlocked: Bool
    /// Counts changes to the thread's rows: the transcript rebuilds its
    /// lines when this moves, instead of comparing every row each pass.
    private(set) var rowsVersion = 0
    /// The thread's rows as the transcript lays them out (steps of a turn
    /// folded into groups, with precomputed markdown/code/timestamps).
    private(set) var lines: [PreparedTranscriptLine]
    private(set) var composer: ComposerView
    private(set) var panel: PanelView
    /// Narrow panel parts so hidden tabs and terminal output do not redraw
    /// unrelated views (e.g. Changes, Files tree, or file preview).
    private(set) var panelChrome: PanelChromeView
    private(set) var panelDiff: DiffPanelView
    private(set) var panelFilesTree: FilesTreeView
    private(set) var panelFilePreview: FilePreviewView?
    private(set) var panelArtifactPreview: FilePreviewView?
    private(set) var panelGit: GitPanelView
    private(set) var panelTerminal: TerminalPanelView
    private(set) var panelArtifacts: ArtifactsPanelView
    /// Off-main-thread precomputed `NSAttributedString` for `panelFilePreview`.
    private(set) var previewAttributedCache: (key: String, attributed: NSAttributedString)?
    /// The side chat beside the open thread, apart from it: its streaming
    /// never redraws the thread. Views observe the narrow properties below
    /// (`sideChatOpen`, `sideChatChrome`, `sideChatLines`, `sideChatRowsVersion`).
    private(set) var sideChat: SideChatView?
    private(set) var sideChatOpen = false
    private(set) var sideChatChrome: SideChatChrome?
    private(set) var sideChatLines: [PreparedTranscriptLine] = []
    private(set) var sideChatRowsVersion = 0
    private(set) var taskInspector: TaskInspectorView?
    /// Replies can be asked about in a side chat, apart from the thread:
    /// rows read it without redrawing on every status change.
    private(set) var canAskSideChat = false
    private(set) var palette: PaletteView?
    private(set) var settings: SettingsView
    private(set) var issues: IssuesView
    private(set) var pullRequests: PullRequestsView
    private(set) var limits: LimitsView
    private(set) var usage: UsageView
    private(set) var bots: BotsView
    private(set) var agentSessions: AgentSessionsView
    private(set) var folderBrowser: FolderBrowserView
    private(set) var cloneSheet: ProjectCloneSheetView
    private(set) var clones: [ProjectCloneRowView]
    /// Mermaid diagrams the server draws (`DiagramPreview`).
    private(set) var diagrams: [DiagramView]
    /// The selected server's Terminals workspace.
    private(set) var workspaceTerminals: WorkspaceTerminalsView

    // Narrow parts, each assigned only when it changes: views that need only
    // these don't redraw on every streamed token (the thread) or keystroke
    // (the composer).
    /// The open thread's title, toolbar and menu state, without its rows.
    private(set) var header: ThreadHeader?
    /// The open thread's non-row chrome (find bar, links, PR controls, loading/working/live status):
    /// unchanged when a streamed token only grows an existing row's text.
    private(set) var threadChrome: ThreadChrome?
    /// The open thread's approvals and questions waiting for an answer.
    private(set) var pendingRequests: [RequestView] = []
    /// The open thread's secret requests waiting for an answer.
    private(set) var secretRequests: [SecretRequestView] = []
    /// What the menu bar's composer items need.
    private(set) var composerMenu = ComposerMenu()
    private(set) var panelOpen = false
    private(set) var attentionCount = 0

    /// From the core's first view, which carries every part.
    init(_ first: ViewUpdate) {
        guard let connection = first.connection, let toast = first.toast, let sidebar = first.sidebar,
              let route = first.route, let thread = first.thread, let composer = first.composer,
              let panel = first.panel, let palette = first.palette, let settings = first.settings,
              let issues = first.issues, let pullRequests = first.pullRequests, let limits = first.limits, let usage = first.usage,
              let agentSessions = first.agentSessions, let folderBrowser = first.folderBrowser,
              let cloneSheet = first.cloneSheet, let clones = first.clones,
              let workspaceTerminals = first.workspaceTerminals,
              let bots = first.bots
        else { preconditionFailure("the core's first view must carry every part") }
        self.connection = connection
        self.toast = toast
        self.sidebar = sidebar
        self.route = route
        self.thread = thread
        page = thread.map(Self.withoutRows)
        threadId = thread?.id
        lines = first.lines ?? []
        self.composer = composer
        retryBlocked = !composer.blockedReason.isEmpty
        self.panel = panel
        panelChrome = PanelChromeView(open: panel.open, tab: panel.tab, gitTab: panel.gitTab, pullRequestTab: panel.pullRequestTab, tasksTab: panel.tasksTab, filesMode: panel.filesMode)
        panelDiff = panel.diff
        panelFilesTree = FilesTreeView(root: panel.files.root, entries: panel.files.entries, loading: panel.files.loading, refreshing: panel.files.refreshing, query: panel.files.query, results: panel.files.results, modifiedPaths: panel.files.modifiedPaths, showIgnored: panel.files.showIgnored)
        panelFilePreview = panel.files.preview
        panelArtifactPreview = panel.files.artifactPreview
        panelGit = panel.git
        panelTerminal = panel.terminal
        panelArtifacts = panel.artifacts
        previewAttributedCache = first.precomputedPreview.map { ($0.key, $0.attributed.value) }
        sideChat = first.sideChat ?? nil
        sideChatLines = first.sideChatLines ?? []
        sideChatRowsVersion = first.sideChatRowsChanged ? 1 : 0
        taskInspector = first.taskInspector ?? nil
        self.palette = palette
        self.settings = settings
        self.issues = issues
        self.pullRequests = pullRequests
        self.limits = limits
        self.usage = usage
        self.bots = bots
        self.agentSessions = agentSessions
        self.folderBrowser = folderBrowser
        self.cloneSheet = cloneSheet
        self.clones = clones
        diagrams = first.diagrams ?? []
        self.workspaceTerminals = workspaceTerminals
        narrowSidebar(sidebar)
        narrowThread(thread)
        narrowSideChat(sideChat)
        narrowComposer(composer)
        panelOpen = panel.open
        attentionCount = Int(sidebar.threadsNeedingAttention)
    }

    private static func withoutRows(_ thread: ThreadPageView) -> ThreadPageView {
        var page = thread
        page.items = []
        return page
    }

    private func narrowThread(_ thread: ThreadPageView?) {
        let header = thread.map(ThreadHeader.init)
        if self.header != header { self.header = header }
        let chrome = thread.map(ThreadChrome.init)
        if self.threadChrome != chrome { self.threadChrome = chrome }
        let ask = thread?.canAskSideChat ?? false
        if canAskSideChat != ask { canAskSideChat = ask }
        let requests = thread?.pendingRequests ?? []
        if pendingRequests != requests { pendingRequests = requests }
        let secrets = thread?.secretRequests ?? []
        if secretRequests != secrets { secretRequests = secrets }
    }

    private func narrowSidebar(_ sidebar: SidebarView) {
        if sidebarSelectedThreadId != sidebar.selectedThreadId {
            sidebarSelectedThreadId = sidebar.selectedThreadId
        }
        if sidebarSelectedProjectId != sidebar.selectedProjectId {
            sidebarSelectedProjectId = sidebar.selectedProjectId
        }
        let scratch = Set(sidebar.projects.lazy.filter(\.isScratch).map(\.id))
        if sidebarScratchIds != scratch { sidebarScratchIds = scratch }
        let waiting = sidebar.grouping == "status"
            ? []
            : (sidebar.sections.first { $0.kind == "needs-you" }?.rows ?? [])
        if sidebarWaitingRows != waiting {
            sidebarWaitingRows = waiting
        }
    }

    private func narrowSideChat(_ sideChat: SideChatView?) {
        let open = sideChat != nil
        if sideChatOpen != open { sideChatOpen = open }
        let chrome = sideChat.map(SideChatChrome.init)
        if sideChatChrome != chrome { sideChatChrome = chrome }
    }

    private func narrowComposer(_ composer: ComposerView) {
        let menu = ComposerMenu(composer)
        if composerMenu != menu { composerMenu = menu }
    }

    /// Assigns the parts that changed (worked out on the render queue).
    func apply(_ update: ViewUpdate) {
        let state = Perf.signposter.beginInterval("apply view")
        let start = Perf.now()
        defer {
            Perf.signposter.endInterval("apply view", state)
            Perf.log("apply view", since: start)
        }
        if let v = update.connection { connection = v }
        if let v = update.toast { toast = v }
        if let v = update.sidebar {
            sidebar = v
            sidebarRevision &+= 1
            narrowSidebar(v)
            let attention = Int(v.threadsNeedingAttention)
            if attentionCount != attention { attentionCount = attention }
            if !v.projects.isEmpty || !v.sections.isEmpty {
                SidebarTrace.shared.mark("sidebar applied")
            }
        }
        if let v = update.route { route = v }
        if let v = update.thread {
            thread = v
            if threadId != v?.id { threadId = v?.id }
            if update.rowsChanged { rowsVersion &+= 1 }
            // A token leaves the header alone, and all that is made from it.
            if update.headerChanged { page = v.map(Self.withoutRows) }
            if update.headerChanged || header?.hasItems != v.map({ !$0.items.isEmpty }) { narrowThread(v) }
        }
        if let v = update.lines { lines = v }
        if let v = update.composer {
            composer = v
            let blocked = !v.blockedReason.isEmpty
            if retryBlocked != blocked { retryBlocked = blocked }
            narrowComposer(v)
        }
        if let v = update.panel {
            panel = v
            if update.panelChromeChanged {
                panelChrome = PanelChromeView(open: v.open, tab: v.tab, gitTab: v.gitTab, pullRequestTab: v.pullRequestTab, tasksTab: v.tasksTab, filesMode: v.filesMode)
                if panelOpen != v.open { panelOpen = v.open }
            }
            if update.panelDiffChanged { panelDiff = v.diff }
            if update.panelTerminalChanged { panelTerminal = v.terminal }
            if update.panelFilesTreeChanged {
                panelFilesTree = FilesTreeView(root: v.files.root, entries: v.files.entries, loading: v.files.loading, refreshing: v.files.refreshing, query: v.files.query, results: v.files.results, modifiedPaths: v.files.modifiedPaths, showIgnored: v.files.showIgnored)
            }
            if update.panelFilePreviewChanged {
                panelFilePreview = v.files.preview
                if let pre = update.precomputedPreview {
                    previewAttributedCache = (pre.key, pre.attributed.value)
                } else if v.files.preview == nil {
                    previewAttributedCache = nil
                }
            }
            if update.panelArtifactPreviewChanged { panelArtifactPreview = v.files.artifactPreview }
            if update.panelGitChanged { panelGit = v.git }
            if update.panelArtifactsChanged { panelArtifacts = v.artifacts }
        }
        if let v = update.sideChat {
            sideChat = v
            narrowSideChat(v)
        }
        if update.sideChatRowsChanged {
            if let v = update.sideChatLines { sideChatLines = v }
            sideChatRowsVersion &+= 1
        }
        if let v = update.taskInspector { taskInspector = v }
        if let v = update.palette { palette = v }
        if let v = update.settings { settings = v }
        if let v = update.issues { issues = v }
        if let v = update.pullRequests { pullRequests = v }
        if let v = update.limits { limits = v }
        if let v = update.usage { usage = v }
        if let v = update.bots { bots = v }
        if let v = update.agentSessions { agentSessions = v }
        if let v = update.folderBrowser { folderBrowser = v }
        if let v = update.cloneSheet { cloneSheet = v }
        if let v = update.clones { clones = v }
        if let v = update.diagrams { diagrams = v }
        if let v = update.workspaceTerminals { workspaceTerminals = v }
    }
}

/// The open thread without its rows: what titles, toolbars and menus show.
struct ThreadHeader: Equatable {
    let machineHandoff: MachineHandoffView?
    let threadMove: ThreadMoveView?
    let tools: ThreadToolsView?
    let id: String
    let title: String
    let projectId: String
    let projectTitle: String
    let branch: String?
    let worktreeLabel: String?
    let detectedWorkspace: DetectedWorkspaceView?
    let modelLabel: String
    /// Whose chat it is, when a bot's.
    let bot: ThreadBotView?
    /// The bot that handed this work over.
    let fromBot: BotOriginView?
    let cwd: String
    let worktreePath: String?
    /// The context window and the provider's limits, for the header meter.
    let usage: SessionUsageView?
    let canFork: Bool
    let canContinueInClaudeCode: Bool
    let canMergeBack: Bool
    let parentTitle: String?
    let pinned: Bool
    let settled: Bool
    let archived: Bool
    let hasItems: Bool
    let working: Bool
    /// Matches of the open search; `nil` when the find bar is closed.
    let findTotal: UInt32?
    let plan: PlanProgressView?
    let tasks: TaskProgressView?
    let showsWork: Bool
    /// Subagents and side threads waiting on the user.
    let waitingChildren: [ThreadLinkView]
    let bubbledRequests: [BubbledRequestView]
    let artifactCount: UInt32
    /// Scheduled tasks connected to this thread (bound or origin).
    let scheduledTasks: [ThreadScheduledTaskView]
    /// Replies can be asked about in a side chat.
    let canAskSideChat: Bool
    /// Its side chats, newest first, to reopen.
    let sideChats: [ThreadLinkView]

    init(_ thread: ThreadPageView) {
        machineHandoff = thread.machineHandoff
        threadMove = thread.threadMove
        tools = thread.tools
        id = thread.id
        title = thread.title
        projectId = thread.projectId
        projectTitle = thread.projectTitle
        branch = thread.branch
        worktreeLabel = thread.worktreeLabel
        detectedWorkspace = thread.detectedWorkspace
        modelLabel = thread.modelLabel
        bot = thread.bot
        fromBot = thread.fromBot
        cwd = thread.cwd
        worktreePath = thread.worktreePath
        usage = thread.usage
        canFork = thread.canFork
        canContinueInClaudeCode = thread.canContinueInClaudeCode
        canMergeBack = thread.canMergeBack
        parentTitle = thread.parent?.title
        pinned = thread.pinned
        settled = thread.settled
        archived = thread.archived
        hasItems = !thread.items.isEmpty
        working = thread.working
        findTotal = thread.find?.total
        plan = thread.plan
        tasks = thread.tasks
        showsWork = thread.showsWork
        waitingChildren = thread.waitingChildren
        bubbledRequests = thread.bubbledRequests
        artifactCount = thread.artifactCount
        scheduledTasks = thread.scheduledTasks
        canAskSideChat = thread.canAskSideChat
        sideChats = thread.sideChats
    }

    /// "Project · worktree/branch · model"; for a bot what it does and when it runs next.
    var subtitle: String {
        if let bot { return bot.headerText }
        return [projectTitle, worktreeLabel ?? branch ?? "", modelLabel].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// The open thread's non-row chrome and live footer state, separated from `items`
/// so streaming tokens into existing rows never force strips, banners, or PR
/// controls to redraw.
struct ThreadChrome: Equatable {
    /// Nothing was said yet, or a new bot is about to say hello.
    var showsHint: Bool {
        bot?.welcome != nil || (itemsEmpty && pendingSends.isEmpty && queued.isEmpty && !working && backgroundTasks.isEmpty)
    }


    let id: String
    let title: String
    let projectId: String
    let projectTitle: String
    let branch: String?
    let worktreeLabel: String?
    let detectedWorkspace: DetectedWorkspaceView?
    let modelLabel: String
    let bot: ThreadBotView?
    let interactionMode: String
    let status: String
    let working: Bool
    let loading: Bool
    let hasEarlier: Bool
    let loadingEarlier: Bool
    let itemsEmpty: Bool
    let find: FindView?
    let parent: ThreadLinkView?
    let canMergeBack: Bool
    /// Replies offer "Ask in Side Chat".
    let canAskSideChat: Bool
    let pendingSends: [PendingSendView]
    let workingSinceMs: Int64
    let workingActivity: WorkingActivityView?
    let queued: [QueuedMessageView]
    let queueHeld: Bool
    let backgroundTasks: [BackgroundTaskView]
    let limitResets: String
    let limitPlan: String
    let subscriptionChoice: SubscriptionChoiceView?
    let untrustedFolder: UntrustedFolderView?
    let links: [WorkLinkView]
    let scheduledTasks: [ThreadScheduledTaskView]
    let canCreatePullRequest: Bool
    let pullRequestSheet: PullRequestSheetView?
    let pullRequestStatus: PullRequestStatusView?

    init(_ thread: ThreadPageView) {
        id = thread.id
        title = thread.title
        projectId = thread.projectId
        projectTitle = thread.projectTitle
        branch = thread.branch
        worktreeLabel = thread.worktreeLabel
        detectedWorkspace = thread.detectedWorkspace
        modelLabel = thread.modelLabel
        bot = thread.bot
        interactionMode = thread.interactionMode
        status = thread.status
        working = thread.working
        loading = thread.loading
        hasEarlier = thread.hasEarlier
        loadingEarlier = thread.loadingEarlier
        itemsEmpty = thread.items.isEmpty
        find = thread.find
        parent = thread.parent
        canMergeBack = thread.canMergeBack
        canAskSideChat = thread.canAskSideChat
        pendingSends = thread.pendingSends
        workingSinceMs = thread.workingSinceMs
        workingActivity = thread.workingActivity
        queued = thread.queued
        queueHeld = thread.queueHeld
        backgroundTasks = thread.backgroundTasks
        limitResets = thread.limitResets
        limitPlan = thread.limitPlan
        subscriptionChoice = thread.subscriptionChoice
        untrustedFolder = thread.untrustedFolder
        links = thread.links
        scheduledTasks = thread.scheduledTasks
        canCreatePullRequest = thread.canCreatePullRequest
        pullRequestSheet = thread.pullRequestSheet
        pullRequestStatus = thread.pullRequestStatus
    }
}

/// The side chat without its rows: what the panel, header and composer read,
/// unchanged when a streamed token only grows an existing reply.
struct SideChatChrome: Equatable {
    let threadId: String?
    let parentThreadId: String
    let parentTitle: String
    let title: String
    let status: String
    let working: Bool
    let loading: Bool
    let hasEarlier: Bool
    let loadingEarlier: Bool
    let workingSinceMs: Int64
    let workingActivity: WorkingActivityView?
    let itemsEmpty: Bool
    let pendingRequests: [RequestView]
    let pendingSends: [PendingSendView]
    let quote: SideChatQuoteView?
    let draft: String
    let draftRevision: UInt32
    let focusRevision: UInt32
    let canSend: Bool
    let canStop: Bool
    let canAddToChat: Bool
    let canDelete: Bool
    let interactionMode: String
    let interactionModes: [ChoiceView]
    let modelLabel: String
    let others: [ThreadLinkView]

    var key: String { threadId ?? "new:\(parentThreadId)" }

    init(_ chat: SideChatView) {
        threadId = chat.threadId
        parentThreadId = chat.parentThreadId
        parentTitle = chat.parentTitle
        title = chat.title
        status = chat.status
        working = chat.working
        loading = chat.loading
        hasEarlier = chat.hasEarlier
        loadingEarlier = chat.loadingEarlier
        workingSinceMs = chat.workingSinceMs
        workingActivity = chat.workingActivity
        itemsEmpty = chat.items.isEmpty
        pendingRequests = chat.pendingRequests
        pendingSends = chat.pendingSends
        quote = chat.quote
        draft = chat.draft
        draftRevision = chat.draftRevision
        focusRevision = chat.focusRevision
        canSend = chat.canSend
        canStop = chat.canStop
        canAddToChat = chat.canAddToChat
        canDelete = chat.canDelete
        interactionMode = chat.interactionMode
        interactionModes = chat.interactionModes
        modelLabel = chat.modelLabel
        others = chat.others
    }
}

/// The side chat as the core's deltas have built it: header, rows, and
/// prepared render lines updated incrementally off the main thread on
/// `CoreEngine.prepQueue`. Split into small helpers so Debug (`-Onone`) builds
/// keep stack frames well within the 512 KB iOS GCD worker stack limit.
struct SideChatPageState {
    private(set) var page: SideChatView?
    private var index: [String: Int] = [:]
    private var preparedItems: [PreparedItem] = []
    private var lines: [PreparedTranscriptLine] = []
    private var itemToLine: [String: Int] = [:]
    private var nextVersion: UInt64 = 1

    private mutating func allocateVersion() -> UInt64 {
        let v = nextVersion
        nextVersion &+= 1
        return v
    }

    mutating func apply(_ change: SideChatChange) -> (page: SideChatView?, lines: [PreparedTranscriptLine]?, rowsChanged: Bool) {
        switch change {
        case .closed:
            return applyClosed()
        case .page(let patch):
            return applyPatch(patch)
        }
    }

    private mutating func applyClosed() -> (page: SideChatView?, lines: [PreparedTranscriptLine]?, rowsChanged: Bool) {
        let wasOpen = page != nil
        page = nil
        index = [:]
        preparedItems = []
        lines = []
        itemToLine = [:]
        return (nil, wasOpen ? [] : nil, wasOpen)
    }

    private mutating func applyPatch(_ patch: SideChatPatch) -> (page: SideChatView?, lines: [PreparedTranscriptLine]?, rowsChanged: Bool) {
        guard var next = patch.header ?? page else {
            return (page, nil, false)
        }
        let sameChat = page.map { $0.parentThreadId == next.parentThreadId && $0.threadId == next.threadId } == true
        var items = sameChat ? (page?.items ?? []) : []
        var prepared = sameChat ? preparedItems : []
        var rowsModified = false

        if let order = patch.order {
            rowsModified = applyOrder(order: order, rows: patch.rows, sameChat: sameChat, items: &items, prepared: &prepared)
        } else if !patch.rows.isEmpty {
            rowsModified = true
            applyRows(rows: patch.rows, items: &items, prepared: &prepared)
        }
        next.items = items
        page = next
        preparedItems = prepared
        return (page, rowsModified ? lines : nil, rowsModified)
    }

    private mutating func applyOrder(
        order: [String],
        rows: [ItemView],
        sameChat: Bool,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool {
        let cachedById: [String: PreparedItem] = sameChat
            ? Dictionary(prepared.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            : [:]
        var rawById = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var patchById: [String: ItemView] = [:]
        patchById.reserveCapacity(rows.count)
        for row in rows {
            rawById[row.id] = row
            patchById[row.id] = row
        }
        var seen = Set<String>()
        seen.reserveCapacity(order.count)
        var nextItems: [ItemView] = []
        nextItems.reserveCapacity(order.count)
        var nextPrepared: [PreparedItem] = []
        nextPrepared.reserveCapacity(order.count)
        for id in order {
            guard seen.insert(id).inserted, let row = rawById[id] else { continue }
            nextItems.append(row)
            if let existing = cachedById[id], patchById[id] == nil || existing.item == row {
                nextPrepared.append(existing)
            } else {
                nextPrepared.append(PreparedItem(item: row, renderVersion: allocateVersion(), previous: cachedById[id]))
            }
        }
        items = nextItems
        prepared = nextPrepared
        index = Dictionary(items.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { first, _ in first })
        let (builtLines, map) = PreparedTranscriptLine.lines(prepared)
        lines = builtLines
        itemToLine = map
        return true
    }

    private mutating func applyRows(
        rows: [ItemView],
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) {
        var rebuildNeeded = false
        for row in rows {
            guard let i = index[row.id] else { continue }
            if updateItem(at: i, with: row, items: &items, prepared: &prepared) {
                rebuildNeeded = true
            }
        }
        if rebuildNeeded {
            let (builtLines, map) = PreparedTranscriptLine.lines(prepared)
            lines = builtLines
            itemToLine = map
        }
    }

    private mutating func updateItem(
        at i: Int,
        with row: ItemView,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool {
        let old = items[i]
        let oldPrepared = prepared[i]
        items[i] = row
        let updated = PreparedItem(item: row, renderVersion: allocateVersion(), previous: oldPrepared)
        prepared[i] = updated
        if row.changesLines(from: old) {
            return true
        }
        guard let lineIdx = itemToLine[row.id], lines.indices.contains(lineIdx) else {
            return true
        }
        switch lines[lineIdx] {
        case .item:
            lines[lineIdx] = .item(updated)
            return false
        case .group(let g):
            var members = g.items
            guard let mi = members.firstIndex(where: { $0.id == row.id }) else {
                return true
            }
            members[mi] = updated
            lines[lineIdx] = .group(PreparedStepGroup(id: g.id, summary: g.summary, items: members, renderVersion: allocateVersion()))
            return false
        case .fold, .turnEnd, .mark, .asked:
            return true
        }
    }
}

/// What the menu bar's composer items need, apart from the draft.
struct ComposerMenu: Equatable {
    var interactionMode = ""
    var canRaiseEffort = false
    var canLowerEffort = false
    var hasModels = false
    var runtimeModes: [ChoiceView] = []
    var runtimeMode = ""
    var canStop = false

    init() {}

    init(_ composer: ComposerView) {
        interactionMode = composer.interactionMode
        // As `ModeInfo.effort` steps: from none chosen, either end is a step.
        let efforts = composer.efforts
        let current = efforts.firstIndex { $0.value == composer.selectedEffort }
        canRaiseEffort = !efforts.isEmpty && current.map { $0 + 1 < efforts.count } ?? !efforts.isEmpty
        canLowerEffort = !efforts.isEmpty && current.map { $0 > 0 } ?? !efforts.isEmpty
        hasModels = !(composer.modelGroups.isEmpty && composer.favoriteModels.isEmpty && composer.modelQuery.isEmpty)
        runtimeModes = composer.runtimeModes
        runtimeMode = composer.runtimeMode
        canStop = composer.canStop
    }
}

/// The parts of the view model that changed since the last frame; `nil`
/// keeps a part as it is. Stored as a reference type so `deliverView()` and
/// `decodeWithStatus(...)` don't copy ~7.7 KB on the `domovoi.prep` stack.
final class ViewUpdate {
    var connection: ConnectionView?
    var toast: ToastView??
    var sidebar: SidebarView?
    var route: String?
    var thread: ThreadPageView??
    var composer: ComposerView?
    var panel: PanelView?
    var panelChromeChanged = false
    var panelDiffChanged = false
    var panelTerminalChanged = false
    var panelFilesTreeChanged = false
    var panelFilePreviewChanged = false
    var panelArtifactPreviewChanged = false
    var panelGitChanged = false
    var panelArtifactsChanged = false
    var precomputedPreview: (key: String, attributed: UncheckedSendable<NSAttributedString>)?
    var sideChat: SideChatView??
    var taskInspector: TaskInspectorView??
    var palette: PaletteView??
    var settings: SettingsView?
    var issues: IssuesView?
    var pullRequests: PullRequestsView?
    var limits: LimitsView?
    var usage: UsageView?
    var bots: BotsView?
    var agentSessions: AgentSessionsView?
    var folderBrowser: FolderBrowserView?
    var cloneSheet: ProjectCloneSheetView?
    var clones: [ProjectCloneRowView]?
    var diagrams: [DiagramView]?
    var workspaceTerminals: WorkspaceTerminalsView?
    /// The thread's rows changed (not only its header).
    var rowsChanged = false
    /// The thread's header came again, or the thread closed.
    var headerChanged = false
    /// The side chat's rows changed (not only its draft, focus or status).
    var sideChatRowsChanged = false
    var threadSwitch: ThreadSwitchTrace? = nil
    /// The transcript's lines, when the rows changed: built with the page,
    /// off the main thread.
    var lines: [PreparedTranscriptLine]?
    /// The side chat's lines, when its rows changed: built off the main thread.
    var sideChatLines: [PreparedTranscriptLine]?

    /// Merges a later update on top of this one in place: each part becomes
    /// the later one's where it changed again. Safe under `CoreEngine.lock`,
    /// which guarantees `waiting` is uniquely owned while pending.
    func merge(with later: ViewUpdate) {
        if let v = later.connection { connection = v }
        if let v = later.toast { toast = v }
        if let v = later.sidebar { sidebar = v }
        if let v = later.route { route = v }
        if let v = later.thread {
            thread = v
            if v?.id != threadSwitch?.threadID { threadSwitch = nil }
        }
        if let trace = later.threadSwitch { threadSwitch = trace }
        if let v = later.composer { composer = v }
        if let v = later.panel { panel = v }
        panelChromeChanged = panelChromeChanged || later.panelChromeChanged
        panelDiffChanged = panelDiffChanged || later.panelDiffChanged
        panelTerminalChanged = panelTerminalChanged || later.panelTerminalChanged
        panelFilesTreeChanged = panelFilesTreeChanged || later.panelFilesTreeChanged
        panelFilePreviewChanged = panelFilePreviewChanged || later.panelFilePreviewChanged
        panelArtifactPreviewChanged = panelArtifactPreviewChanged || later.panelArtifactPreviewChanged
        panelGitChanged = panelGitChanged || later.panelGitChanged
        panelArtifactsChanged = panelArtifactsChanged || later.panelArtifactsChanged
        if let pre = later.precomputedPreview { precomputedPreview = pre }
        if let v = later.sideChat { sideChat = v }
        if let v = later.taskInspector { taskInspector = v }
        if let v = later.palette { palette = v }
        if let v = later.settings { settings = v }
        if let v = later.issues { issues = v }
        if let v = later.pullRequests { pullRequests = v }
        if let v = later.limits { limits = v }
        if let v = later.usage { usage = v }
        if let v = later.bots { bots = v }
        if let v = later.agentSessions { agentSessions = v }
        if let v = later.folderBrowser { folderBrowser = v }
        if let v = later.cloneSheet { cloneSheet = v }
        if let v = later.clones { clones = v }
        if let v = later.diagrams { diagrams = v }
        if let v = later.workspaceTerminals { workspaceTerminals = v }
        if let v = later.lines { lines = v }
        if let v = later.sideChatLines { sideChatLines = v }
        rowsChanged = rowsChanged || later.rowsChanged
        headerChanged = headerChanged || later.headerChanged
        sideChatRowsChanged = sideChatRowsChanged || later.sideChatRowsChanged
    }

    /// The core's delta, with the thread page it brings the transcript to
    /// (`nil`: the page did not change). The parts sent as patches are not in
    /// it: `PatchedParts` gives them.
    init(_ delta: ViewDelta, thread: ThreadPageView??, lines: [PreparedTranscriptLine]?, sideChat: SideChatView??) {
        connection = delta.connection
        toast = delta.toast.map(\.toast)
        route = delta.route
        self.thread = thread
        switch delta.thread {
        case .closed:
            rowsChanged = true
            headerChanged = true
        case .page(let patch):
            rowsChanged = patch.order != nil || !patch.rows.isEmpty
            headerChanged = patch.header != nil
        case nil: break
        }
        self.lines = lines
        self.sideChat = sideChat
        taskInspector = delta.taskInspector.map(\.taskInspector)
        palette = delta.palette.map(\.palette)
        issues = delta.issues
        pullRequests = delta.pullRequests
        limits = delta.limits
        usage = delta.usage
        bots = delta.bots
        agentSessions = delta.agentSessions
        folderBrowser = delta.folderBrowser
        cloneSheet = delta.cloneSheet
        clones = delta.clones
        diagrams = delta.diagrams
        workspaceTerminals = delta.workspaceTerminals
    }
}

/// The thread page as the core's deltas have built it: the header and rows
/// last sent, where each row is, precomputed render lines, and a Swift-side
/// LRU cache of recently viewed threads' `PreparedItem`s so switching back
/// reuses prebuilt `AttributedString`s and `renderVersion`s in O(1).
struct ThreadPageState {
    #if os(iOS)
    private static let maxCachedThreads = 4
    private static let maxCachedRows = 2_000
    #else
    private static let maxCachedThreads = 24
    private static let maxCachedRows = 12_000
    #endif

    private struct CachedThread {
        var preparedById: [String: PreparedItem]
    }

    private(set) var page: ThreadPageView?
    private var index: [String: Int] = [:]
    private var preparedItems: [PreparedItem] = []
    private var lines: [PreparedTranscriptLine] = []
    private var itemToLine: [String: Int] = [:]
    private var nextVersion: UInt64 = 1
    private var recentCache: [String: CachedThread] = [:]
    private var recentOrder: [String] = []

    mutating func clearCache() {
        recentCache.removeAll()
        recentOrder.removeAll()
    }

    private mutating func allocateVersion() -> UInt64 {
        let v = nextVersion
        nextVersion &+= 1
        return v
    }

    private mutating func parkCurrentIfLoaded() {
        guard let current = page else { return }
        recentCache.removeValue(forKey: current.id)
        recentOrder.removeAll { $0 == current.id }
        guard !current.loading, !preparedItems.isEmpty, preparedItems.count <= Self.maxCachedRows else { return }
        let byId = Dictionary(preparedItems.map { ($0.id, $0) }, uniquingKeysWith: { _, latest in latest })
        recentCache[current.id] = CachedThread(preparedById: byId)
        recentOrder.append(current.id)
        var rows = recentCache.values.reduce(0) { $0 + $1.preparedById.count }
        while recentOrder.count > Self.maxCachedThreads || rows > Self.maxCachedRows {
            let evicted = recentOrder.removeFirst()
            rows -= recentCache.removeValue(forKey: evicted)?.preparedById.count ?? 0
        }
    }

    /// Applies a change and returns the resulting page and updated transcript lines
    /// (`lines` is non-nil only when the rows actually changed).
    /// Split into small helpers so Debug (`-Onone`) builds keep stack frames
    /// comfortably within the 512 KB iOS GCD worker stack limit.
    mutating func apply(_ change: ThreadChange) -> (page: ThreadPageView?, lines: [PreparedTranscriptLine]?) {
        switch change {
        case .closed:
            return applyClosed()
        case .page(let patch):
            return applyPatch(patch)
        }
    }

    private mutating func applyClosed() -> (page: ThreadPageView?, lines: [PreparedTranscriptLine]?) {
        parkCurrentIfLoaded()
        page = nil
        index = [:]
        preparedItems = []
        lines = []
        itemToLine = [:]
        return (nil, [])
    }

    private mutating func applyPatch(_ patch: ThreadPatch) -> (page: ThreadPageView?, lines: [PreparedTranscriptLine]?) {
        // The core sends a new page with its header; without one there is
        // nothing to patch, and the page stays as it is.
        guard var next = patch.header ?? page else {
            print("domovoi: a thread patch came without a page to patch; kept the page")
            return (page, nil)
        }
        let sameThread = page?.id == next.id
        if !sameThread {
            parkCurrentIfLoaded()
        }
        var items = sameThread ? (page?.items ?? []) : []
        var prepared = sameThread ? preparedItems : []
        var rowsModified = false

        if let order = patch.order {
            rowsModified = applyOrderChange(
                order: order,
                rows: patch.rows,
                nextId: next.id,
                sameThread: sameThread,
                items: &items,
                prepared: &prepared
            )
        } else if !patch.rows.isEmpty {
            rowsModified = true
            applyRowUpdates(rows: patch.rows, items: &items, prepared: &prepared)
        }
        next.items = items
        page = next
        preparedItems = prepared
        return (page, rowsModified ? lines : nil)
    }

    private mutating func applyOrderChange(
        order: [String],
        rows: [ItemView],
        nextId: String,
        sameThread: Bool,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool {
        if let modified = applyTailAppendIfPossible(order: order, rows: rows, sameThread: sameThread, items: &items, prepared: &prepared) {
            return modified
        }
        applyOrderRebuild(order: order, rows: rows, nextId: nextId, sameThread: sameThread, items: &items, prepared: &prepared)
        return true
    }

    /// O(k) fast path for pure tail appends (streaming messages / new steps).
    /// Returns `nil` when the order is not a pure tail append.
    private mutating func applyTailAppendIfPossible(
        order: [String],
        rows: [ItemView],
        sameThread: Bool,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool? {
        let oldCount = items.count
        guard sameThread && oldCount > 0 && order.count >= oldCount && rows.count <= (order.count - oldCount) + 4 else {
            return nil
        }
        for i in 0..<oldCount {
            if order[i] != items[i].id {
                return nil
            }
        }
        var patchById: [String: ItemView] = [:]
        patchById.reserveCapacity(rows.count)
        for row in rows { patchById[row.id] = row }

        var updatedExisting = false
        for row in rows {
            if let i = index[row.id] {
                if updateItem(at: i, with: row, items: &items, prepared: &prepared) {
                    updatedExisting = true
                }
            }
        }

        var appendedAny = false
        var needGroupRebuild = updatedExisting
        for pos in oldCount..<order.count {
            let id = order[pos]
            guard index[id] == nil, let row = patchById[id] else { continue }
            if appendItem(row, items: &items, prepared: &prepared) {
                needGroupRebuild = true
            }
            appendedAny = true
        }
        if needGroupRebuild {
            let (builtLines, map) = PreparedTranscriptLine.lines(prepared)
            lines = builtLines
            itemToLine = map
        }
        return appendedAny || updatedExisting
    }

    /// Updates one existing row in place and returns `true` if lines must be rebuilt.
    private mutating func updateItem(
        at i: Int,
        with row: ItemView,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool {
        let old = items[i]
        let oldPrepared = prepared[i]
        items[i] = row
        let updatedPrepared = PreparedItem(item: row, renderVersion: allocateVersion(), previous: oldPrepared)
        prepared[i] = updatedPrepared
        if row.changesLines(from: old) {
            return true
        }
        guard let lineIdx = itemToLine[row.id], lines.indices.contains(lineIdx) else {
            return true
        }
        switch lines[lineIdx] {
        case .item:
            lines[lineIdx] = .item(updatedPrepared)
            return false
        case .group(let g):
            var members = g.items
            guard let mi = members.firstIndex(where: { $0.id == row.id }) else {
                return true
            }
            members[mi] = updatedPrepared
            lines[lineIdx] = .group(PreparedStepGroup(id: g.id, summary: g.summary, items: members, renderVersion: allocateVersion()))
            return false
        case .fold, .turnEnd, .mark, .asked:
            return true
        }
    }

    /// Appends one new row and returns `true` if lines must be rebuilt.
    private mutating func appendItem(
        _ row: ItemView,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) -> Bool {
        let p = PreparedItem(item: row, renderVersion: allocateVersion(), previous: nil)
        index[row.id] = items.count
        items.append(row)
        prepared.append(p)
        if !row.fold.isEmpty || row.turnEnd != nil || row.mark != nil {
            return true
        }
        if !row.group.isEmpty {
            let group = row.group
            if case .group(let lastGroup)? = lines.last, lastGroup.id == group {
                var members = lastGroup.items
                members.append(p)
                let nextSummary = row.groupSummary.isEmpty ? lastGroup.summary : row.groupSummary
                lines[lines.count - 1] = .group(PreparedStepGroup(
                    id: lastGroup.id,
                    summary: nextSummary,
                    items: members,
                    renderVersion: allocateVersion()
                ))
                itemToLine[row.id] = lines.count - 1
                return false
            }
            return true
        }
        itemToLine[row.id] = lines.count
        lines.append(.item(p))
        return false
    }

    private mutating func applyOrderRebuild(
        order: [String],
        rows: [ItemView],
        nextId: String,
        sameThread: Bool,
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) {
        let cachedById: [String: PreparedItem]
        if sameThread {
            cachedById = Dictionary(prepared.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        } else {
            cachedById = recentCache.removeValue(forKey: nextId)?.preparedById ?? [:]
            recentOrder.removeAll { $0 == nextId }
        }
        var rawById = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var patchById: [String: ItemView] = [:]
        patchById.reserveCapacity(rows.count)
        for row in rows {
            rawById[row.id] = row
            patchById[row.id] = row
        }
        // Each id once, as the core keeps them: the transcript's lazy
        // stack draws rows with the same id on top of each other.
        var seen = Set<String>()
        seen.reserveCapacity(order.count)
        var nextItems: [ItemView] = []
        nextItems.reserveCapacity(order.count)
        var nextPrepared: [PreparedItem] = []
        nextPrepared.reserveCapacity(order.count)

        for id in order {
            guard seen.insert(id).inserted, let row = rawById[id] else { continue }
            nextItems.append(row)
            if let existing = cachedById[id], patchById[id] == nil || existing.item == row {
                nextPrepared.append(existing)
            } else {
                nextPrepared.append(PreparedItem(item: row, renderVersion: allocateVersion(), previous: cachedById[id]))
            }
        }
        items = nextItems
        prepared = nextPrepared
        index = Dictionary(items.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { first, _ in first })
        let (builtLines, map) = PreparedTranscriptLine.lines(prepared)
        lines = builtLines
        itemToLine = map
    }

    private mutating func applyRowUpdates(
        rows: [ItemView],
        items: inout [ItemView],
        prepared: inout [PreparedItem]
    ) {
        var groupRebuildNeeded = false
        for row in rows {
            guard let i = index[row.id] else { continue }
            if updateItem(at: i, with: row, items: &items, prepared: &prepared) {
                groupRebuildNeeded = true
            }
        }
        if groupRebuildNeeded {
            let (builtLines, map) = PreparedTranscriptLine.lines(prepared)
            lines = builtLines
            itemToLine = map
        }
    }
}

extension ThreadBotView {
    /// Under the bot's name: "Idle · next run Fri 12:00 · Opus 5.6 · Website".
    var hasFailed: Bool { self.liveTone == "failed" }
    var headerText: String { [self.headerLine, self.linkedProject].filter { !$0.isEmpty }.joined(separator: " · ") }
}

extension SidebarView {
    /// The bots' own section, shown above the projects too.
    var botSection: SidebarSectionView? { sections.first { $0.kind == "bots" } }

    /// Every thread row the list holds, whichever its grouping (a collapsed
    /// section holds none).
    var listedRows: [ThreadRowView] { sections.flatMap(\.rows) + projects.flatMap { $0.threads + $0.earlier } + snoozed }

    /// Threads to pick one from (smoke checks, snapshots): those listed,
    /// then the ones most worth a glance.
    var pickableRows: [ThreadRowView] {
        let listed = listedRows
        let ids = Set(listed.map(\.id))
        return listed + surfaceThreads.filter { !ids.contains($0.id) }
    }
}

/// Timing for the paths that can make the app feel slow: intervals in
/// Instruments (os_signpost, subsystem com.crayen.domovoi, category Perf),
/// and in debug builds a console line for any step over a frame.
/// How long the main thread goes without running: a timer on another queue
/// posts to the main queue every 2 ms and records how late each post runs.
/// A frame is 8 to 16 ms, so a stall near that is a dropped frame in the app.
final class MainStallProbe: @unchecked Sendable {
    private let timer: DispatchSourceTimer
    private let lock = NSLock()
    private var pending = false
    private var longest = 0.0

    init() {
        timer = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "domovoi.perf.stall", qos: .userInteractive))
        timer.schedule(deadline: .now(), repeating: .milliseconds(2), leeway: .microseconds(200))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            lock.lock()
            let waiting = pending
            pending = true
            lock.unlock()
            if waiting { return }
            let sent = DispatchTime.now().uptimeNanoseconds
            DispatchQueue.main.async {
                let late = Double(DispatchTime.now().uptimeNanoseconds - sent) / 1e6
                self.lock.lock()
                self.pending = false
                self.longest = max(self.longest, late)
                self.lock.unlock()
            }
        }
        timer.resume()
    }

    /// The longest stall since the last call, in milliseconds.
    func take() -> Double {
        lock.lock()
        defer { lock.unlock() }
        let value = longest
        longest = 0
        return value
    }
}

final class ThreadSwitchTrace: Sendable {
    let threadID: String
    private let id = Perf.signposter.makeSignpostID()
    private let start = Perf.now()
    private static let printsTimings = ProcessInfo.processInfo.environment["DOMOVOI_THREAD_SWITCH_PERF"] == "1"

    init(threadID: String) { self.threadID = threadID }

    func mark(_ name: StaticString, _ detail: String = "") {
        let elapsed = Perf.ms(start, Perf.now())
        Perf.signposter.emitEvent(name, id: id, "+\(elapsed) ms \(detail)")
        if Self.printsTimings { print("thread-switch \(id.rawValue) \(name) +\(elapsed) ms \(detail)") }
    }
}

final class SidebarTrace: @unchecked Sendable {
    static let shared = SidebarTrace()
    private let id = Perf.signposter.makeSignpostID()
    private let start = Perf.now()
    private let lock = NSLock()
    private var seen = Set<String>()
    private static let printsTimings = ProcessInfo.processInfo.environment["DOMOVOI_SIDEBAR_PERF"] == "1"

    func mark(_ name: StaticString, _ detail: String = "", once: Bool = true) {
        let key = "\(name)"
        if once {
            lock.lock()
            let inserted = seen.insert(key).inserted
            lock.unlock()
            if !inserted { return }
        }
        let elapsed = Perf.ms(start, Perf.now())
        Perf.signposter.emitEvent(name, id: id, "+\(elapsed) ms \(detail)")
        if Self.printsTimings { print("sidebar-perf \(name) +\(elapsed) ms \(detail)") }
    }
}

extension LiveView {
    /// Seeds sidebar and environment metadata from `LaunchSnapshotStore` before Keychain completes.
    func applyLaunchSnapshot(_ snapshot: LaunchSnapshotStore.Snapshot) {
        let meta = snapshot.metadata
        let envs = meta.environments.map { entry in
            EnvironmentView(
                id: entry.id,
                label: entry.label,
                detail: entry.detail,
                remote: entry.remote,
                active: entry.id == meta.activeEnvironmentId,
                serverId: entry.serverId,
                companion: connection.companion
            )
        }
        connection = ConnectionView(
            state: "connecting",
            serverUrl: connection.serverUrl,
            error: nil,
            serverVersion: "",
            environmentLabel: meta.activeEnvironmentLabel,
            platform: "",
            reconnectInSeconds: 0,
            environments: envs,
            activeEnvironmentId: meta.activeEnvironmentId,
            showingSaved: true,
            remote: meta.activeEnvironmentRemote,
            path: "",
            rttMs: 0,
            needsPairing: false,
            serverChanged: false,
            hint: "",
            retryGen: 0,
            offline: false,
            attempting: true,
            companion: connection.companion,
            activity: connection.activity,
            sameDevice: false,
            localServer: nil,
            linkRequest: nil,
            machineWarning: nil,
            actionResult: nil
        )
        sidebar = snapshot.sidebar
        sidebarRevision &+= 1
        narrowSidebar(snapshot.sidebar)
        attentionCount = Int(snapshot.sidebar.threadsNeedingAttention)
    }
}

extension ViewDelta {
    static func bincodeDeserialize(data: Data) throws -> ViewDelta {
        try BincodeDeserializer.withData(data) { deserializer in
            let obj = try deserialize(deserializer: deserializer)
            if deserializer.get_buffer_offset() < data.count {
                throw DeserializationError.invalidInput(issue: "Some input bytes were not read")
            }
            return obj
        }
    }
}

/// The app's `PerfSignpost`, reached from every queue.
enum Perf {
    private static let shared = PerfSignpost(subsystem: "com.crayen.domovoi")
    static var signposter: OSSignposter { shared.signposter }

    static func now() -> UInt64 { PerfSignpost.now() }

    static func ms(_ from: UInt64, _ to: UInt64) -> String { PerfSignpost.ms(from, to) }

    /// Logs `what` when it took longer than a frame (16 ms), debug builds only.
    static func log(_ what: String, since start: UInt64, detail: String = "") {
        shared.logSlow(what, since: start, detail: detail)
    }
}

// The core keeps these sets as enums; the shells still name them by the
// strings their own views and menus use. These read the wire spelling back.
extension TranscriptRowKind {
    var wire: String {
        switch self {
        case .empty: ""
        case .user: "user"
        case .assistant: "assistant"
        case .reasoning: "reasoning"
        case .command: "command"
        case .fileChange: "file_change"
        case .tool: "tool"
        case .approval: "approval"
        case .question: "question"
        case .plan: "plan"
        case .error: "error"
        case .notice: "notice"
        case .todo: "todo"
        case .artifact: "artifact"
        case .subagent: "subagent"
        }
    }

    static func == (lhs: TranscriptRowKind, rhs: String) -> Bool { lhs.wire == rhs }
    static func != (lhs: TranscriptRowKind, rhs: String) -> Bool { lhs.wire != rhs }
}

extension PanelTab {
    var wire: String {
        switch self {
        case .empty: ""
        case .diff: "diff"
        case .terminal: "terminal"
        case .files: "files"
        case .git: "git"
        case .artifacts: "artifacts"
        case .sideChat: "side-chat"
        case .bot: "bot"
        case .agents: "agents"
        case .pullRequest: "pr"
        }
    }

    static func == (lhs: PanelTab, rhs: String) -> Bool { lhs.wire == rhs }
    static func != (lhs: PanelTab, rhs: String) -> Bool { lhs.wire != rhs }
}

extension DiffChangeKind {
    var wire: String {
        switch self {
        case .modified: "modified"
        case .added: "added"
        case .deleted: "deleted"
        case .renamed: "renamed"
        case .binary: "binary"
        }
    }

    static func == (lhs: DiffChangeKind, rhs: String) -> Bool { lhs.wire == rhs }
    static func != (lhs: DiffChangeKind, rhs: String) -> Bool { lhs.wire != rhs }
}
