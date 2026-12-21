import App
import Foundation
import Observation
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Centralized, deduplicated cache for project icon resolution and decoded thumbnails,
/// backed by `ImageStore` (memory + `ImageDiskCache`). Replaces per-row `AsyncImage`
/// and per-row `.task(id: icon.loadKey)` firing duplicate `loadProjectIcon` events.
@MainActor
@Observable
final class ProjectIconStore {
    static let shared = ProjectIconStore()

    /// Incremented whenever a new icon finishes downloading/decoding so SwiftUI tiles redraw.
    private(set) var version = 0

    /// Optional AppKit invalidation hook (used by `MacSidebarController`).
    @ObservationIgnored var onIconLoaded: ((String) -> Void)?

    @ObservationIgnored private var requestedResolutions: Set<String> = []
    @ObservationIgnored private var inFlightURLs: Set<String> = []
    @ObservationIgnored private var failedURLs: Set<String> = []
    @ObservationIgnored private var images: [String: PlatformImage] = [:]

    private init() {}

    /// Pixel size used for sidebar/header icon thumbnails (covers 2×–3× Retina up to 32 pt).
    private static let thumbnailPixels: CGFloat = 96

    /// Synchronously returns the decoded image if already cached in memory.
    func cachedImage(for urlString: String?) -> PlatformImage? {
        guard let urlString, !urlString.isEmpty else { return nil }
        if let hit = images[urlString] { return hit }
        if let source = ImageSource(address: urlString),
           let disk = ImageStore.shared.cachedThumbnail(source, pixels: Self.thumbnailPixels) {
            images[urlString] = disk
            return disk
        }
        return nil
    }

    /// Reconciles all icons from the latest `SidebarView`: deduplicates server URL
    /// resolution requests and starts at most one background thumbnail fetch per URL.
    func reconcile(projects: [SidebarProjectView], rows: [ThreadRowView], core: Core) {
        var activeResolutions = Set<String>()
        var activeURLs = Set<String>()

        func consider(_ icon: ProjectIconView) {
            if let loadKey = icon.loadKey, !icon.projectId.isEmpty {
                let key = "\(icon.projectId)\0\(loadKey)"
                activeResolutions.insert(key)
                if requestedResolutions.insert(key).inserted {
                    core.update(.loadProjectIcon(projectId: icon.projectId))
                }
            }
            if let url = icon.imageUrl, !url.isEmpty {
                activeURLs.insert(url)
                ensureFetched(url)
            }
        }

        for project in projects { consider(project.icon) }
        for row in rows { consider(row.projectIcon) }

        requestedResolutions.formIntersection(activeResolutions)
        // Keep failed set bounded to currently referenced URLs so transient failures can retry later.
        failedURLs.formIntersection(activeURLs)
    }

    /// Ensures a single icon URL is fetched and decoded off the main thread.
    func ensureFetched(_ urlString: String?) {
        guard let urlString, !urlString.isEmpty else { return }
        if cachedImage(for: urlString) != nil || inFlightURLs.contains(urlString) || failedURLs.contains(urlString) {
            return
        }
        guard let source = ImageSource(address: urlString) else { return }
        inFlightURLs.insert(urlString)
        Task { @MainActor [weak self] in
            defer { self?.inFlightURLs.remove(urlString) }
            do {
                let img = try await ImageStore.shared.thumbnail(source, pixels: Self.thumbnailPixels)
                guard let self else { return }
                self.images[urlString] = img
                self.version &+= 1
                self.onIconLoaded?(urlString)
            } catch {
                self?.failedURLs.insert(urlString)
            }
        }
    }

    /// Requests resolution for a single icon (e.g., picker previews outside the sidebar).
    func ensureResolved(_ icon: ProjectIconView, core: Core?) {
        if let loadKey = icon.loadKey, !icon.projectId.isEmpty, let core {
            let key = "\(icon.projectId)\0\(loadKey)"
            if requestedResolutions.insert(key).inserted {
                core.update(.loadProjectIcon(projectId: icon.projectId))
            }
        }
        ensureFetched(icon.imageUrl)
    }

    func reset() {
        requestedResolutions.removeAll()
        inFlightURLs.removeAll()
        failedURLs.removeAll()
        images.removeAll()
        version &+= 1
    }
}
