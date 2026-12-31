import App
import SwiftUI

/// The server's machine is nearly out of memory or disk.
struct MachineWarningBanner: View {
    @ObservedObject var core: Core

    static func showing(_ core: Core) -> Bool { core.view.connection.machineWarning != nil }

    var body: some View {
        if let warning = core.view.connection.machineWarning {
            HStack(alignment: .center, spacing: Space.s) {
                Image(systemName: "exclamationmark.triangle")
                    .foregroundStyle(Tint.caution)
                    .iconColumn(Size.rowIcon)
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(warning.title).font(.footnote.weight(.semibold))
                    Text(warning.detail).font(TypeRole.meta).lineLimit(4).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
                Button("Hide") { core.update(.hideMachineWarning) }
                    .font(.footnote.weight(.semibold))
                    .glassButton()
                    .accessibilityHint("Until this has passed")
            }
            .padding(.horizontal, Space.l)
            .padding(.vertical, Space.m)
            .glassPanel(tint: Tint.caution)
            .padding(.horizontal, Space.s)
            .transition(.opacity)
        }
    }
}

/// What the connection is doing when it isn't simply connected: no network,
/// waiting to retry (with a countdown and Retry Now), trying, or
/// disconnected by the user (with Connect).
struct ConnectionBanner: View {
    @ObservedObject var core: Core

    private var connection: ConnectionView { core.view.connection }

    private enum Kind { case offline, waiting, trying, disconnected }

    /// Whether the banner shows at all.
    static func showing(_ core: Core) -> Bool { ConnectionBanner(core: core).kind != nil }

    private var kind: Kind? {
        guard !connection.activeEnvironmentId.isEmpty, !connection.needsPairing else { return nil }
        if connection.state == "connected" { return nil }
        if connection.offline { return .offline }
        switch connection.state {
        case "reconnecting": return connection.attempting || core.retryAt == nil ? .trying : .waiting
        case "connecting": return .trying
        case "disconnected": return .disconnected
        default: return nil
        }
    }

    var body: some View {
        if let kind {
            MevConnectionBanner(
                state: state(kind),
                detail: detail(kind),
                actionLabel: kind == .waiting ? "Retry Now" : kind == .disconnected ? "Connect" : nil,
                onAction: { core.update(.reconnect) }
            )
            // The composer panel's own side inset: their edges line up.
            .padding(.horizontal, Space.s)
        }
    }

    private func state(_ kind: Kind) -> MevConnectionBanner.State {
        switch kind {
        case .offline: .offline
        case .disconnected: .disconnected
        case .trying: connection.state == "connecting" ? .connecting : .reconnecting
        case .waiting: core.retryAt.map { .waiting(retryAt: $0) } ?? .reconnecting
        }
    }

    private func detail(_ kind: Kind) -> String? {
        let base = baseDetail(kind)
        guard connection.showingSaved else { return base }
        let saved = "Showing what was saved when last connected."
        return base.map { "\($0) \(saved)" } ?? saved
    }

    private func baseDetail(_ kind: Kind) -> String? {
        // The composer's "goes once it's back" note, said here instead of
        // in a second notice above the field.
        let queued = core.view.composer.queuesOffline ? "What you send goes once it's back." : nil
        switch kind {
        case .offline:
            let waiting = Platform.isPhone ? "Waiting for Wi-Fi or cellular data. It reconnects by itself." : "Waiting for the network. It reconnects by itself."
            return [waiting, queued].compactMap { $0 }.joined(separator: " ")
        case .disconnected: return "You disconnected from \(serverName)."
        case .waiting, .trying:
            let parts = [connection.error, connection.hint.isEmpty ? nil : connection.hint, queued].compactMap { $0 }
            return parts.isEmpty ? nil : parts.joined(separator: " ")
        }
    }

    private var serverName: String {
        connection.environments.first { $0.id == connection.activeEnvironmentId }?.label ?? "the server"
    }
}
