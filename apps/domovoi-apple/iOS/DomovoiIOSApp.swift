import App
import Combine
import SwiftUI
import UserNotifications

/// The one core of the process. It outlives any scene: iOS also starts the
/// app in the background, with no scene at all, for a Live Activity's button
/// or a push, and the core must be there for those.
@MainActor
enum AppRuntime {
    static let core = Core()
}

/// Triggers live voice dictation immediately when launched via `domovoi://new?dictate=1`.
@MainActor
enum DictationLaunchTrigger {
    static let start = PassthroughSubject<Void, Never>()
    static var pending = false
}

@main
struct DomovoiIOSApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var core = AppRuntime.core
    @Environment(\.scenePhase) private var scenePhase
    @State private var network = NetworkWatcher()

    var body: some Scene {
        WindowGroup {
            RootView(core: core)
                .environment(\.core, core)
                .modifier(AppAppearanceModifier())
                .modifier(SystemSurfacesSync(core: core))
                .onOpenURL { url in
                    guard url.scheme == "domovoi" else { return }
                    let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
                    // `domovoi://thread?id=…&server=…` from a widget, Control Center, or Live Activity.
                    if url.host == "thread" {
                        if let id = items.first(where: { $0.name == "id" })?.value {
                            core.openNotification(thread: id, server: items.first { $0.name == "server" }?.value)
                        }
                        return
                    }
                    // `domovoi://new?project=…&dictate=1` from Quick Launch or Control Center.
                    if url.host == "new" {
                        let projectId = items.first { $0.name == "project" }?.value
                        let dictate = items.first { $0.name == "dictate" }?.value == "1"
                        core.update(.newThread(projectId: projectId ?? core.view.sidebar.selectedProjectId))
                        IOSSnapshots.navigate.send([.newThread])
                        if dictate {
                            DictationLaunchTrigger.pending = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                                DictationLaunchTrigger.start.send()
                            }
                        }
                        return
                    }
                    // `domovoi://connect?ticket=…&code=…` from Camera scan or a shared link.
                    core.update(.openLink(link: url.absoluteString))
                }
                .linkRequestDialog(core: core)
                .task {
                    core.launch()
                    network.start(online: { core.update(.networkStatus(online: $0)) }) { _ in core.update(.networkChanged) }
                    delegate.attach(core)
                }
                .onReceive(NotificationCenter.default.publisher(for: DeviceNotificationPrefs.didChangeNotification)) { _ in
                    SystemSurfaces.shared.syncPreferences(core)
                    SystemSurfaces.shared.sync(core)
                }
        }
        // A hardware keyboard on iPad: the Thread menu (hold ⌘ to see it).
        .commands {
            CommandMenu("Thread") {
                Button("Command Palette") { core.update(.openPalette) }
                    .keyboardShortcut("k")
                    .disabled(!["connected", "reconnecting"].contains(core.view.connection.state))
                Button("Find in Thread") {
                    if core.view.page?.find != nil { FindFocus.shared.revision += 1 } else { core.update(.findInThread(query: "")) }
                }
                .keyboardShortcut("f")
                .disabled(core.view.page == nil)
                Button("Find Next") { core.update(.findNext(forward: true)) }
                    .keyboardShortcut("g")
                    .disabled((core.view.page?.find?.total ?? 0) == 0)
                Button("Find Previous") { core.update(.findNext(forward: false)) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                    .disabled((core.view.page?.find?.total ?? 0) == 0)
            }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .background:
                // Multi-scene iPad: only suspend when no other scene remains active.
                let hasForegroundScene = UIApplication.shared.connectedScenes.contains { scene in
                    scene.activationState == .foregroundActive || scene.activationState == .foregroundInactive
                }
                if !hasForegroundScene {
                    QuickActions.update(from: core)
                    core.enterBackground()
                }
            case .active:
                network.refresh()
                core.enterForeground()
                SystemSurfaces.shared.openSharedDraft(core)
                SystemSurfaces.shared.syncPreferences(core)
                SystemSurfaces.shared.sync(core)
                // Keep exact pending approval badge count instead of blindly zeroing it.
                core.syncBadgeCount()
            default: break
            }
        }
    }
}

/// Receives the APNs device token and notification taps. It is the
/// notification center's delegate from launch (Apple requires that, or a
/// tap that launches the app is lost).
@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    static weak var shared: AppDelegate?
    private var core: Core?
    private var pendingToken: String?
    private var pendingTaps: [(thread: String, server: String?)] = []
    /// A home-screen quick action that launched the app, for when the core is there.
    var pendingShortcut: UIApplicationShortcutItem?

    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        Self.shared = self
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        ActivityAnswers.bootstrapBackgroundCore = { [weak self] in
            self?.ensureBackgroundCoreStarted()
        }
        let allow = UNNotificationAction(identifier: Self.allowAction, title: "Allow", options: [.authenticationRequired])
        let session = UNNotificationAction(identifier: Self.allowSessionAction, title: "Allow for Session", options: [.authenticationRequired])
        let decline = UNNotificationAction(identifier: Self.declineAction, title: "Decline", options: [.destructive])
        let answer = UNTextInputNotificationAction(identifier: Self.answerAction, title: "Answer", options: [.authenticationRequired], textInputButtonTitle: "Send", textInputPlaceholder: "Your answer")
        center.setNotificationCategories([
            UNNotificationCategory(identifier: "APPROVAL", actions: [allow, session, decline], intentIdentifiers: []),
            UNNotificationCategory(identifier: "QUESTION", actions: [answer], intentIdentifiers: []),
        ])
        if application.applicationState == .background { ensureBackgroundCoreStarted() }
        return true
    }

    private let headlessNetwork = NetworkWatcher()

    /// Starts the Core headlessly when woken by a push or Live Activity intent.
    func ensureBackgroundCoreStarted() {
        guard core == nil else { return }
        let runtime = AppRuntime.core
        runtime.launch()
        headlessNetwork.start(online: { runtime.update(.networkStatus(online: $0)) }) { _ in
            runtime.update(.networkChanged)
        }
        attach(runtime)
        runtime.enterBackground()
        Task { await SystemSurfaces.shared.followInBackground(runtime) }
    }

    /// Handles silent background wakes: immediate retraction, immediate
    /// push-to-start activity token harvesting, or widget/activity catch-up.
    func application(_ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any], fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void) {
        let core = AppRuntime.core
        if let retractThread = userInfo["retractThreadId"] as? String, !retractThread.isEmpty {
            core.clearDeliveredNotifications(forThread: retractThread)
            if let aps = userInfo["aps"] as? [String: Any], let badge = aps["badge"] as? Int {
                UNUserNotificationCenter.current().setBadgeCount(max(0, badge))
            }
            return completionHandler(.newData)
        }
        if (userInfo["wakeReason"] as? String) == "harvestActivityTokens" {
            ensureBackgroundCoreStarted()
            SystemSurfaces.shared.harvestActivityTokens(core)
            nonisolated(unsafe) let done = completionHandler
            Task {
                try? await Task.sleep(for: .seconds(4))
                done(.newData)
            }
            return
        }
        guard application.applicationState != .active else { return completionHandler(.noData) }
        ensureBackgroundCoreStarted()
        core.wakeInBackground()
        nonisolated(unsafe) let done = completionHandler
        Task {
            await SystemSurfaces.shared.followInBackground(core, seconds: 12)
            done(.newData)
        }
    }

    nonisolated static let allowAction = "ALLOW"
    nonisolated static let declineAction = "DECLINE"
    nonisolated static let allowSessionAction = "ALLOW_SESSION"
    nonisolated static let answerAction = "ANSWER"

    func application(_ application: UIApplication, configurationForConnecting connectingSceneSession: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        if let item = options.shortcutItem { pendingShortcut = item }
        let config = UISceneConfiguration(name: nil, sessionRole: connectingSceneSession.role)
        config.delegateClass = SceneDelegate.self
        return config
    }

    func perform(_ item: UIApplicationShortcutItem) {
        guard let core else {
            pendingShortcut = item
            return
        }
        QuickActions.perform(item, core: core)
    }

    nonisolated static let apsEnvironment: String = {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
              let data = try? Data(contentsOf: url),
              let text = String(data: data, encoding: .isoLatin1),
              let range = text.range(of: "<key>aps-environment</key>")
        else { return "sandbox" }
        let rest = text[range.upperBound...]
        guard let open = rest.range(of: "<string>"), let close = rest.range(of: "</string>"), open.upperBound <= close.lowerBound else { return "sandbox" }
        return rest[open.upperBound..<close.lowerBound] == "production" ? "production" : "sandbox"
    }()

    func attach(_ core: Core) {
        self.core = core
        ActivityAnswers.bootstrapBackgroundCore = { [weak self] in
            self?.ensureBackgroundCoreStarted()
        }
        ActivityAnswers.performHandler = { [weak core] answer in
            guard let core else { return .failed("App unavailable") }
            return await SystemSurfaces.shared.deliverAndAwait(answer, core: core)
        }
        SystemSurfaces.shared.syncPreferences(core)
        if let token = pendingToken {
            core.update(.pushToken(token: token, environment: Self.apsEnvironment))
            pendingToken = nil
        }
        for tap in pendingTaps {
            core.openNotification(thread: tap.thread, server: tap.server)
        }
        pendingTaps.removeAll()
        if let item = pendingShortcut {
            pendingShortcut = nil
            QuickActions.perform(item, core: core)
        }
    }

    nonisolated static func registerIfAllowed() {
        UNUserNotificationCenter.current().getNotificationSettings { settings in
            guard settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional else { return }
            DispatchQueue.main.async { UIApplication.shared.registerForRemoteNotifications() }
        }
    }

    nonisolated static func requestPush() {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { granted, _ in
            guard granted else { return }
            DispatchQueue.main.async { UIApplication.shared.registerForRemoteNotifications() }
        }
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        let hex = deviceToken.map { String(format: "%02x", $0) }.joined()
        if let core { core.update(.pushToken(token: hex, environment: Self.apsEnvironment)) } else { pendingToken = hex }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        print("push registration failed: \(error.localizedDescription)")
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler completionHandler: @escaping @Sendable () -> Void) {
        let info = response.notification.request.content.userInfo
        let thread = info["threadId"] as? String
        let server = info["environmentId"] as? String
        let request = info["requestId"] as? String
        let question = info["questionId"] as? String
        let typed = (response as? UNTextInputNotificationResponse)?.userText
        let action = response.actionIdentifier
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                guard let thread else {
                    completionHandler()
                    return
                }
                if let request, let question, let typed, action == Self.answerAction {
                    self.ensureBackgroundCoreStarted()
                    let core = self.core ?? AppRuntime.core
                    Task { @MainActor in
                        _ = await core.performBackgroundAction(
                            ActivityAnswer(thread: thread, server: server ?? "", request: request, kind: .answer(question: question, text: typed)),
                            timeout: .seconds(14)
                        )
                        core.syncBadgeCount()
                        completionHandler()
                    }
                    return
                }
                if let request, [Self.allowAction, Self.allowSessionAction, Self.declineAction].contains(action) {
                    let decision = action == Self.allowAction ? "accept" : action == Self.allowSessionAction ? "acceptForSession" : "decline"
                    self.ensureBackgroundCoreStarted()
                    let core = self.core ?? AppRuntime.core
                    Task { @MainActor in
                        _ = await core.performBackgroundAction(
                            ActivityAnswer(thread: thread, server: server ?? "", request: request, kind: .decision(decision)),
                            timeout: .seconds(14)
                        )
                        core.syncBadgeCount()
                        completionHandler()
                    }
                    return
                }
                if let core = self.core { core.openNotification(thread: thread, server: server) } else { self.pendingTaps.append((thread, server)) }
                completionHandler()
            }
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification, withCompletionHandler completionHandler: @escaping @Sendable (UNNotificationPresentationOptions) -> Void) {
        let thread = notification.request.content.userInfo["threadId"] as? String
        DispatchQueue.main.async {
            MainActor.assumeIsolated { completionHandler(self.core?.presentation(for: thread) ?? [.banner, .sound]) }
        }
    }
}

final class SceneDelegate: NSObject, UIWindowSceneDelegate {
    func windowScene(_ windowScene: UIWindowScene, performActionFor shortcutItem: UIApplicationShortcutItem, completionHandler: @escaping (Bool) -> Void) {
        MainActor.assumeIsolated {
            (UIApplication.shared.delegate as? AppDelegate)?.perform(shortcutItem)
        }
        completionHandler(true)
    }
}

@MainActor
enum QuickActions {
    static func update(from core: Core) {
        let sidebar = core.view.sidebar
        let recent = sidebar.surfaceThreads.prefix(3)
        var items = [UIApplicationShortcutItem(type: "new", localizedTitle: "New Thread", localizedSubtitle: nil, icon: UIApplicationShortcutIcon(systemImageName: "square.and.pencil"), userInfo: nil)]
        for thread in recent {
            let project = thread.projectTitle.isEmpty ? nil : thread.projectTitle
            items.append(UIApplicationShortcutItem(
                type: "thread", localizedTitle: thread.title, localizedSubtitle: project,
                icon: UIApplicationShortcutIcon(systemImageName: "bubble.left.and.text.bubble.right"),
                userInfo: ["threadId": thread.id as NSString, "server": (SystemSurfaces.serverId(core) ?? "") as NSString]
            ))
        }
        UIApplication.shared.shortcutItems = items
    }

    static func perform(_ item: UIApplicationShortcutItem, core: Core) {
        switch item.type {
        case "thread":
            guard let thread = item.userInfo?["threadId"] as? String else { return }
            let server = (item.userInfo?["server"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            core.openNotification(thread: thread, server: server)
        default:
            core.update(.newThread(projectId: core.view.sidebar.selectedProjectId))
            IOSSnapshots.navigate.send([.newThread])
        }
    }
}
