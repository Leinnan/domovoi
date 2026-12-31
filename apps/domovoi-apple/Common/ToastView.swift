import App
import SwiftUI

/// The core's toasts in `MevToastCapsule`: the toast's button ("Undo"), how
/// many wait behind it, and dismissal after long enough to read. The core
/// owns the queue; the capsule only shows its head.
struct ToastCapsule: View {
    @ObservedObject var core: Core
    /// The edge it slides in from.
    var edge: Edge = .top

    var body: some View {
        if let toast = core.view.toast {
            MevToastCapsule(toast: capsule(toast), queuedCount: Int(toast.queued), edge: edge) {
                core.dismissToast(toast.id)
            }
            .task(id: toast.id) {
                AccessibilityNotification.Announcement(toast.message).post()
            }
            .id(toast.id)
        }
    }

    private func capsule(_ toast: ToastView) -> MevToast {
        let style: MevToast.Style = switch toast.kind {
        case "error": .error
        case "success": .success
        default: .info
        }
        // The capsule keys its timer on the id: the same toast, the same UUID.
        let id = UUID(uuidString: String(format: "00000000-0000-0000-0000-%012X", toast.id)) ?? UUID()
        let hasAction = !toast.actionLabel.isEmpty
        var action: (@MainActor @Sendable () -> Void)?
        if hasAction {
            let core = core
            let toastId = toast.id
            action = { core.toastAction(toastId) }
        }
        return MevToast(
            id: id,
            message: toast.message,
            style: style,
            actionLabel: hasAction ? toast.actionLabel : nil,
            action: action
        )
    }
}
