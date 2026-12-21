import AppIntents
import SwiftUI
import WidgetKit

// Four iOS 26 Control Center / Lock Screen / Action Button controls.

struct NewThreadControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.crayen.domovoi.control.new-thread") {
            ControlWidgetButton(action: OpenNewThreadIntent()) {
                Label("New Thread", systemImage: "square.and.pencil")
            }
        }
        .displayName("New Domovoi Thread")
        .description("Open the composer in Domovoi.")
    }
}

struct VoicePromptControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.crayen.domovoi.control.voice-prompt") {
            ControlWidgetButton(action: OpenVoicePromptIntent()) {
                Label("Voice Prompt", systemImage: "mic.fill")
            }
        }
        .displayName("Voice Prompt")
        .description("Start dictating a new Domovoi prompt hands-free.")
    }
}

struct AttentionControlValue: Sendable {
    var waiting: Int
    var working: Int
}

struct AttentionControlProvider: ControlValueProvider {
    var previewValue: AttentionControlValue {
        AttentionControlValue(waiting: 1, working: 2)
    }

    func currentValue() async throws -> AttentionControlValue {
        let store = WidgetStore.load()
        return AttentionControlValue(waiting: store.totalWaitingCount, working: store.totalWorkingCount)
    }
}

struct AttentionControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(
            kind: "com.crayen.domovoi.control.attention",
            provider: AttentionControlProvider()
        ) { value in
            ControlWidgetButton(action: OpenAttentionIntent()) {
                if value.waiting > 0 {
                    Label("\(value.waiting) Waiting", systemImage: "hand.raised.fill")
                } else if value.working > 0 {
                    Label("\(value.working) Working", systemImage: "circle.dotted")
                } else {
                    Label("All Clear", systemImage: "checkmark.circle.fill")
                }
            }
            .tint(value.waiting > 0 ? .orange : value.working > 0 ? .blue : .green)
        }
        .displayName("Agent Attention")
        .description("See waiting/working counts and jump straight to the top thread.")
    }
}

struct MuteAlertsProvider: ControlValueProvider {
    var previewValue: Bool { false }

    func currentValue() async throws -> Bool {
        DeviceNotificationPrefs.load().isPausedNow
    }
}

struct MuteAlertsControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(
            kind: "com.crayen.domovoi.control.mute-alerts",
            provider: MuteAlertsProvider()
        ) { isMuted in
            ControlWidgetToggle(
                "Mute Alerts",
                isOn: isMuted,
                action: ToggleMuteAlertsIntent()
            ) { on in
                Label(on ? "Muted" : "Alerts On", systemImage: on ? "bell.slash.fill" : "bell.fill")
            }
            .tint(.orange)
        }
        .displayName("Mute Domovoi Alerts")
        .description("Pause Domovoi notifications for one hour.")
    }
}
