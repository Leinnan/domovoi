import Foundation
import UserNotifications
import WidgetKit

/// Decrypts end-to-end encrypted Domovoi APNs alerts locally before iOS shows
/// them, merges compact `widgetDelta` updates into the multi-server
/// `WidgetStore`, and reloads WidgetKit timelines immediately — even while the
/// main app is force-quit.
final class NotificationService: UNNotificationServiceExtension {
    private var contentHandler: ((UNNotificationContent) -> Void)?
    private var bestAttemptContent: UNMutableNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        self.contentHandler = contentHandler
        guard let mutable = request.content.mutableCopy() as? UNMutableNotificationContent else {
            contentHandler(request.content)
            return
        }
        self.bestAttemptContent = mutable

        guard let envelope = request.content.userInfo["enc"] as? [String: Any] else {
            contentHandler(mutable)
            return
        }

        do {
            let decrypted = try PushCrypto.decryptEnvelope(envelope)
            if let title = decrypted.title, !title.isEmpty {
                mutable.title = title
            }
            if let subtitle = decrypted.subtitle, !subtitle.isEmpty {
                mutable.subtitle = subtitle
            }
            if let body = decrypted.body, !body.isEmpty {
                mutable.body = body
            }
            if let category = decrypted.category, !category.isEmpty {
                mutable.categoryIdentifier = category
            }
            if let threadId = decrypted.threadId, !threadId.isEmpty {
                mutable.threadIdentifier = threadId
            }
            var info = mutable.userInfo
            if let threadId = decrypted.threadId { info["threadId"] = threadId }
            if let envId = decrypted.environmentId { info["environmentId"] = envId }
            if let reqId = decrypted.requestId { info["requestId"] = reqId }
            if let qId = decrypted.questionId { info["questionId"] = qId }
            mutable.userInfo = info

            if let urgency = decrypted.urgency {
                switch urgency {
                case "time-sensitive": mutable.interruptionLevel = .timeSensitive
                case "passive": mutable.interruptionLevel = .passive
                default: mutable.interruptionLevel = .active
                }
            }
            if let score = decrypted.relevanceScore {
                mutable.relevanceScore = score
            }
            if let delta = decrypted.widgetDelta {
                WidgetStore.applyDelta(delta)
                WidgetCenter.shared.reloadAllTimelines()
            }
        } catch {
            // Keep generic outer placeholder if decryption fails (e.g., key rotated).
        }

        contentHandler(mutable)
    }

    override func serviceExtensionTimeWillExpire() {
        if let contentHandler, let bestAttemptContent {
            contentHandler(bestAttemptContent)
        }
    }
}
