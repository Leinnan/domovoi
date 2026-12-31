import App
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import SwiftUI

enum ImageCompareMode: String, CaseIterable, Identifiable {
    case sideBySide = "Side by Side"
    case swipe = "Swipe"
    case onionSkin = "Onion Skin"
    var id: String { rawValue }
}

/// Before/after preview for modified, added, deleted, and LFS-backed image or SVG diffs.
/// Reuses `ImageStore.shared`, `ImageGallery`, and `ImageActionItems`.
struct DiffImagePreview: View {
    let path: String
    let change: DiffChangeKind
    let images: DiffImagePairView
    var showCompareModes: Bool = false
    var maxImageHeight: CGFloat = 340
    var onFetchLfs: (() -> Void)? = nil
    var onOpenInFiles: (() -> Void)? = nil

    @State private var compareMode: ImageCompareMode = .sideBySide
    @State private var swipeFraction: CGFloat = 0.5
    @State private var onionOpacity: Double = 0.5
    @State private var beforeImage: PlatformImage?
    @State private var afterImage: PlatformImage?
    @State private var beforeFile: ImageFile?
    @State private var afterFile: ImageFile?
    @State private var gallery: ImageGallery?
    @State private var availableWidth: CGFloat = 420
    @Environment(\.colorScheme) private var colorScheme

    private func platformImageView(_ image: PlatformImage) -> Image {
        #if os(macOS)
        Image(nsImage: image)
        #else
        Image(uiImage: image)
        #endif
    }

    private var name: String { (path as NSString).lastPathComponent }
    private var canCompareOverlay: Bool {
        showCompareModes && beforeImage != nil && afterImage != nil
    }
    private var needsLfsFetch: Bool {
        images.before?.lfs?.canFetch == true || images.after?.lfs?.canFetch == true
    }

    private var sizeChanged: Bool {
        guard let b = images.before, let a = images.after,
              let bw = b.width, let bh = b.height, let aw = a.width, let ah = a.height else {
            return false
        }
        return bw != aw || bh != ah
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if images.loading && beforeImage == nil && afterImage == nil {
                HStack(spacing: Space.s) {
                    ProgressView().controlSize(.small)
                    Text("Loading image preview…")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, Space.s)
            } else if let error = images.error, beforeImage == nil && afterImage == nil {
                Label(error, systemImage: "photo.badge.exclamationmark")
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.danger)
            } else {
                if needsLfsFetch || canCompareOverlay || onOpenInFiles != nil {
                    headerControls
                }
                let stackVertically = availableWidth < 380
                Group {
                    if canCompareOverlay && compareMode == .swipe, let b = beforeImage, let a = afterImage {
                        swipeCompare(before: b, after: a, width: availableWidth)
                    } else if canCompareOverlay && compareMode == .onionSkin, let b = beforeImage, let a = afterImage {
                        onionCompare(before: b, after: a)
                    } else if stackVertically {
                        VStack(alignment: .leading, spacing: Space.s) {
                            sideCard(title: "Before", side: images.before, image: beforeImage, file: beforeFile, isBefore: true)
                            sideCard(title: "After", side: images.after, image: afterImage, file: afterFile, isBefore: false)
                        }
                    } else {
                        HStack(alignment: .top, spacing: Space.m) {
                            sideCard(title: "Before", side: images.before, image: beforeImage, file: beforeFile, isBefore: true)
                            sideCard(title: "After", side: images.after, image: afterImage, file: afterFile, isBefore: false)
                        }
                    }
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { availableWidth = $0 }
            }
        }
        .padding(Space.m)
        .imageGallery($gallery)
        .task(id: "\(images.before?.url ?? "")|\(images.before?.cacheKey ?? "")") {
            let loaded = await loadSide(images.before)
            beforeImage = loaded.0
            beforeFile = loaded.1
        }
        .task(id: "\(images.after?.url ?? "")|\(images.after?.cacheKey ?? "")") {
            let loaded = await loadSide(images.after)
            afterImage = loaded.0
            afterFile = loaded.1
        }
    }

    @ViewBuilder
    private var headerControls: some View {
        HStack(spacing: Space.s) {
            if needsLfsFetch {
                Label("Git LFS", systemImage: "externaldrive.badge.icloud")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.tint)
                    .padding(.horizontal, Space.xs + 2)
                    .padding(.vertical, 2)
                    .background(Color.accentColor.opacity(0.14), in: Capsule())
                if let onFetchLfs {
                    Button("Fetch LFS Object", action: onFetchLfs)
                        .controlSize(.small)
                }
            }
            if sizeChanged {
                Text("Dimensions changed")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(Tint.caution)
                    .padding(.horizontal, Space.xs + 2)
                    .padding(.vertical, 2)
                    .background(Tint.caution.opacity(0.14), in: Capsule())
            }
            Spacer(minLength: Space.xs)
            if canCompareOverlay {
                Picker("Compare", selection: $compareMode) {
                    ForEach(ImageCompareMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.small)
                .fixedSize()
            }
            if let onOpenInFiles {
                Button("Open in Files", systemImage: "doc.text", action: onOpenInFiles)
                    .controlSize(.small)
                    .buttonStyle(.borderless)
            }
        }
    }

    private func sideCard(
        title: String,
        side: DiffImageSideView?,
        image: PlatformImage?,
        file: ImageFile?,
        isBefore: Bool
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous)
        return VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.xs) {
                Text(title)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                Spacer(minLength: 4)
                if let meta = metadataText(for: side) {
                    Text(meta)
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(sizeChanged ? Tint.caution : .secondary)
                        .lineLimit(1)
                }
            }
            if let side, side.status == .ready, let image {
                Button {
                    openGallery(focusBefore: isBefore)
                } label: {
                    platformImageView(image)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .frame(
                            maxWidth: side.isSvg ? .infinity : min(image.size.width, 900),
                            maxHeight: side.isSvg ? min(maxImageHeight, 480) : min(image.size.height, maxImageHeight)
                        )
                        .padding(Space.xs)
                        .frame(maxWidth: .infinity)
                        .background(CheckerboardBackdrop(dark: colorScheme == .dark))
                        .clipShape(shape)
                        .overlay(shape.strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.5))
                }
                .buttonStyle(.plain)
                .help("Click to view full size")
                .contextMenu {
                    if let file {
                        ImageActionItems(file: file, name: name, preview: image)
                    }
                }
            } else if side?.status == .ready {
                ProgressView()
                    .frame(maxWidth: .infinity, minHeight: 80)
                    .background(.fill.quaternary, in: shape)
            } else {
                Text(unavailableText(side: side, isBefore: isBefore))
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .padding(Space.m)
                    .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                    .background(.fill.quaternary, in: shape)
                    .overlay(shape.strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func swipeCompare(before: PlatformImage, after: PlatformImage, width: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous)
        return GeometryReader { geo in
            let w = max(geo.size.width, 1)
            let splitX = w * swipeFraction
            ZStack {
                CheckerboardBackdrop(dark: colorScheme == .dark)
                platformImageView(before)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(Space.s)
                platformImageView(after)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(Space.s)
                    .mask(alignment: .trailing) {
                        Rectangle().frame(width: max(w - splitX, 0))
                    }
                Rectangle()
                    .fill(Color.accentColor)
                    .frame(width: 2)
                    .position(x: splitX, y: geo.size.height * 0.5)
                    .overlay(alignment: .center) {
                        Circle()
                            .fill(Color.accentColor)
                            .frame(width: 18, height: 18)
                            .overlay(Image(systemName: "arrow.left.and.right").font(.system(size: 8, weight: .bold)).foregroundStyle(.white))
                            .position(x: splitX, y: geo.size.height * 0.5)
                    }
                HStack {
                    Text("Before").font(.caption2.weight(.semibold)).padding(.horizontal, 6).padding(.vertical, 2).background(.ultraThinMaterial, in: Capsule())
                    Spacer()
                    Text("After").font(.caption2.weight(.semibold)).padding(.horizontal, 6).padding(.vertical, 2).background(.ultraThinMaterial, in: Capsule())
                }
                .padding(Space.s)
                .frame(maxHeight: .infinity, alignment: .topLeading)
            }
            .clipShape(shape)
            .overlay(shape.strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.5))
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        swipeFraction = min(max(value.location.x / w, 0), 1)
                    }
            )
        }
        .frame(maxWidth: .infinity, maxHeight: maxImageHeight)
    }

    private func onionCompare(before: PlatformImage, after: PlatformImage) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous)
        return VStack(spacing: Space.xs) {
            ZStack {
                CheckerboardBackdrop(dark: colorScheme == .dark)
                platformImageView(before)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(Space.s)
                    .opacity(1.0 - onionOpacity)
                platformImageView(after)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(Space.s)
                    .opacity(onionOpacity)
            }
            .frame(maxWidth: .infinity, maxHeight: maxImageHeight)
            .clipShape(shape)
            .overlay(shape.strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.5))
            HStack(spacing: Space.s) {
                Text("Before").font(.caption2).foregroundStyle(.secondary)
                Slider(value: $onionOpacity, in: 0...1)
                Text("After").font(.caption2).foregroundStyle(.secondary)
            }
        }
    }

    private func loadSide(_ side: DiffImageSideView?) async -> (PlatformImage?, ImageFile?) {
        guard let side, side.status == .ready, let url = side.url,
              let source = ImageSource(address: url, cacheKey: side.cacheKey) else {
            return (nil, nil)
        }
        do {
            let file = try await ImageStore.shared.file(source)
            let pic = try await ImageStore.shared.picture(source)
            return (pic, file)
        } catch {
            return (nil, nil)
        }
    }

    private func openGallery(focusBefore: Bool) {
        var list: [ImageView] = []
        var start = 0
        if let b = images.before, b.status == .ready, let url = b.url {
            list.append(ImageView(name: "Before — \(name)", url: url, thumbUrl: "", cacheKey: b.cacheKey, width: UInt32(b.width ?? 0), height: UInt32(b.height ?? 0)))
        }
        if let a = images.after, a.status == .ready, let url = a.url {
            if !focusBefore { start = list.count }
            list.append(ImageView(name: "After — \(name)", url: url, thumbUrl: "", cacheKey: a.cacheKey, width: UInt32(a.width ?? 0), height: UInt32(a.height ?? 0)))
        }
        guard !list.isEmpty else { return }
        gallery = ImageGallery(images: list, start: min(start, list.count - 1))
    }

    private func metadataText(for side: DiffImageSideView?) -> String? {
        guard let side, side.status == .ready else { return nil }
        var parts: [String] = []
        if let w = side.width, let h = side.height, w > 0, h > 0 {
            parts.append("\(w)×\(h)")
        }
        if let bytes = side.byteLength {
            parts.append(ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func unavailableText(side: DiffImageSideView?, isBefore: Bool) -> String {
        if isBefore && change == .added { return "No previous version" }
        if !isBefore && change == .deleted { return "Image deleted" }
        guard let side else { return isBefore ? "No previous version" : "Image removed" }
        switch side.status {
        case .missing: return isBefore ? "No previous version" : "Image deleted"
        case .lfsMissing: return side.message ?? "Git LFS image is missing locally."
        case .lfsTooLarge: return side.message ?? "Git LFS image exceeds the 20 MiB preview limit."
        case .lfsUnreadable: return side.message ?? "Could not read the cached Git LFS image."
        case .tooLarge: return side.message ?? "Image exceeds the 20 MiB preview limit."
        case .unreadable: return side.message ?? "Could not decode image preview."
        case .notImage: return "Binary file has no image preview."
        case .ready: return "Loading…"
        }
    }
}

/// Subtle transparency grid so alpha PNGs and SVGs stay readable in light and dark modes.
private struct CheckerboardBackdrop: View {
    let dark: Bool

    var body: some View {
        Canvas { context, size in
            let cell: CGFloat = 10
            let lightFill = dark ? Color.white.opacity(0.06) : Color.black.opacity(0.04)
            let darkFill = dark ? Color.white.opacity(0.11) : Color.black.opacity(0.09)
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(lightFill))
            var y: CGFloat = 0
            var row = 0
            while y < size.height {
                var x: CGFloat = row.isMultiple(of: 2) ? 0 : cell
                while x < size.width {
                    context.fill(Path(CGRect(x: x, y: y, width: cell, height: cell)), with: .color(darkFill))
                    x += cell * 2
                }
                y += cell
                row += 1
            }
        }
    }
}
