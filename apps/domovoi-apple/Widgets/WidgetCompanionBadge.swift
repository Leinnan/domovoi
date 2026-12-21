import SwiftUI
import WidgetKit

/// Pure-SwiftUI vector badge rendering a server's Companion inside widgets and
/// Live Activities without linking `App` / Rust FFI.
struct WidgetCompanionBadge: View {
    enum Mood: Sendable {
        case idle
        case working
        case attention
        case sleeping
    }

    let look: WidgetCompanionLook?
    let mood: Mood
    var size: CGFloat = 24

    @Environment(\.colorScheme) private var scheme
    @Environment(\.widgetRenderingMode) private var renderingMode

    private var resolved: WidgetCompanionLook { look ?? .fallback }

    private var bodyColor: Color {
        if mood == .sleeping {
            return Color.secondary.opacity(0.65)
        }
        let hex = scheme == .dark ? resolved.bodyHexDark : resolved.bodyHexLight
        return Color(
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255
        )
    }

    var body: some View {
        ZStack {
            if renderingMode == .accented {
                Circle()
                    .fill(.primary.opacity(0.18))
                    .overlay(Circle().strokeBorder(.primary.opacity(0.55), lineWidth: max(1, size * 0.06)))
            } else {
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [bodyColor.opacity(0.95), bodyColor, bodyColor.opacity(0.75)],
                            center: UnitPoint(x: 0.35, y: 0.3),
                            startRadius: 1,
                            endRadius: size * 0.65
                        )
                    )
                    .overlay(Circle().strokeBorder(.white.opacity(0.32), lineWidth: max(0.75, size * 0.04)))
            }
            HStack(spacing: size * 0.14) {
                eyeView
                eyeView
            }
            .offset(y: mood == .attention ? -size * 0.03 : 0)
            if mood == .attention {
                Circle()
                    .fill(.orange)
                    .frame(width: max(5, size * 0.28), height: max(5, size * 0.28))
                    .overlay(Circle().strokeBorder(.black.opacity(0.2), lineWidth: 0.75))
                    .offset(x: size * 0.34, y: -size * 0.34)
            }
        }
        .frame(width: size, height: size)
        .widgetAccentable()
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var eyeView: some View {
        switch mood {
        case .sleeping:
            Capsule()
                .fill(.black.opacity(0.7))
                .frame(width: size * 0.19, height: max(1.5, size * 0.06))
        default:
            let w: CGFloat = resolved.eyeShape == "pill" ? size * 0.13 : size * 0.18
            let h: CGFloat = resolved.eyeShape == "sleepy" ? size * 0.1 : size * 0.2
            Capsule()
                .fill(.white.opacity(0.96))
                .frame(width: w, height: h)
                .overlay(alignment: mood == .working ? .top : .center) {
                    Circle()
                        .fill(Color(red: 0.06, green: 0.08, blue: 0.15))
                        .frame(
                            width: max(2, w * CGFloat(min(0.8, max(0.42, resolved.pupilScale)))),
                            height: max(2, w * CGFloat(min(0.8, max(0.42, resolved.pupilScale))))
                        )
                        .offset(y: mood == .working ? h * 0.08 : 0)
                }
        }
    }
}
