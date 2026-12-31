import SwiftUI

/// Domovoi's brand badge: on macOS renders the live app icon (the Cat 4
/// matte-ceramic portrait), and elsewhere renders the canonical fluffy cat
/// silhouette from `tools/icons.py` over the Cat 4 muted teal-slate gradient.
struct DomovoiMark: View {
    var size: CGFloat = 44

    var body: some View {
        let corner = size * 0.225
        ZStack {
            #if os(macOS)
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .interpolation(.high)
                .scaledToFill()
                .clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
            #else
            RoundedRectangle(cornerRadius: corner, style: .continuous)
                .fill(LinearGradient(
                    colors: [
                        Color(red: 0.212, green: 0.306, blue: 0.341),
                        Color(red: 0.110, green: 0.169, blue: 0.196),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                ))

            CatGlyphPath(subpaths: [Self.outer, Self.leftEye, Self.rightEye, Self.nose])
                .fill(
                    LinearGradient(
                        colors: [
                            Color(red: 0.980, green: 0.961, blue: 0.929),
                            Color(red: 0.878, green: 0.835, blue: 0.776),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    style: FillStyle(eoFill: true)
                )
                .padding(size * 0.14)
                .shadow(color: .black.opacity(0.28), radius: size * 0.025, y: size * 0.012)
            #endif
        }
        .frame(width: size, height: size)
        .overlay(
            RoundedRectangle(cornerRadius: corner, style: .continuous)
                .strokeBorder(.white.opacity(0.16), lineWidth: 1)
        )
        .accessibilityHidden(true)
    }

    // Canonical 1024-grid fluffy cat silhouette mirrored from `tools/icons.py`.
    private static let outer = Subpath(start: (512.0, 246.0), ops: [
        .curve((456.0, 246.0), (404.0, 258.0), (362.0, 280.0)),
        .line((250.0, 156.0)),
        .curve((234.0, 138.0), (208.0, 150.0), (212.0, 178.0)),
        .line((234.0, 374.0)),
        .curve((194.0, 424.0), (174.0, 486.0), (174.0, 542.0)),
        .curve((150.0, 562.0), (134.0, 588.0), (138.0, 614.0)),
        .curve((162.0, 630.0), (186.0, 638.0), (212.0, 642.0)),
        .curve((188.0, 672.0), (182.0, 704.0), (198.0, 726.0)),
        .curve((226.0, 734.0), (256.0, 734.0), (286.0, 728.0)),
        .curve((334.0, 794.0), (418.0, 846.0), (512.0, 846.0)),
        .curve((606.0, 846.0), (690.0, 794.0), (738.0, 728.0)),
        .curve((768.0, 734.0), (798.0, 734.0), (826.0, 726.0)),
        .curve((842.0, 704.0), (836.0, 672.0), (812.0, 642.0)),
        .curve((838.0, 638.0), (862.0, 630.0), (886.0, 614.0)),
        .curve((890.0, 588.0), (874.0, 562.0), (850.0, 542.0)),
        .curve((850.0, 486.0), (830.0, 424.0), (790.0, 374.0)),
        .line((812.0, 178.0)),
        .curve((816.0, 150.0), (790.0, 138.0), (774.0, 156.0)),
        .line((662.0, 280.0)),
        .curve((620.0, 258.0), (568.0, 246.0), (512.0, 246.0)),
    ])

    private static let leftEye = Subpath(start: (332.0, 512.0), ops: [
        .curve((366.0, 476.0), (424.0, 482.0), (452.0, 520.0)),
        .curve((424.0, 556.0), (366.0, 558.0), (332.0, 512.0)),
    ])

    private static let rightEye = Subpath(start: (692.0, 512.0), ops: [
        .curve((658.0, 476.0), (600.0, 482.0), (572.0, 520.0)),
        .curve((600.0, 556.0), (658.0, 558.0), (692.0, 512.0)),
    ])

    private static let nose = Subpath(start: (476.0, 626.0), ops: [
        .curve((496.0, 616.0), (528.0, 616.0), (548.0, 626.0)),
        .curve((542.0, 648.0), (526.0, 668.0), (512.0, 674.0)),
        .curve((498.0, 668.0), (482.0, 648.0), (476.0, 626.0)),
    ])
}

private typealias Pt = (CGFloat, CGFloat)

private enum PathOp {
    case line(Pt)
    case curve(Pt, Pt, Pt)
}

private struct Subpath {
    let start: Pt
    let ops: [PathOp]
}

/// Closed 1024-grid vector path (supports even-odd multi-subpath fills).
private struct CatGlyphPath: Shape {
    let subpaths: [Subpath]

    func path(in rect: CGRect) -> Path {
        func p(_ pt: Pt) -> CGPoint {
            CGPoint(x: rect.minX + pt.0 * rect.width / 1024, y: rect.minY + pt.1 * rect.height / 1024)
        }
        var path = Path()
        for sub in subpaths {
            path.move(to: p(sub.start))
            for op in sub.ops {
                switch op {
                case .line(let end):
                    path.addLine(to: p(end))
                case .curve(let c1, let c2, let end):
                    path.addCurve(to: p(end), control1: p(c1), control2: p(c2))
                }
            }
            path.closeSubpath()
        }
        return path
    }
}
