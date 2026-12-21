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
/// backed by `ImageStore` (memory + `ImageDiskCache`). Uses stable
/// `projicon-<envId>-<projectId>` disk keys and a `file_revision` manifest so cached
/// icons render offline immediately on launch before server URLs exist.
@MainActor
@Observable
final class ProjectIconStore {
    static let shared = ProjectIconStore()

    /// Incremented whenever a new icon finishes downloading/decoding so SwiftUI tiles redraw.
    private(set) var version = 0

    /// Optional AppKit invalidation hook (used by `MacSidebarController`).
    @ObservationIgnored var onIconLoaded: ((String) -> Void)?

    @ObservationIgnored private var activeEnvironmentId = ""
    @ObservationIgnored private var manifest: [String: String] = [:]
    @ObservationIgnored private var manifestLoaded = false
    @ObservationIgnored private var manifestSavePending = false
    @ObservationIgnored private var requestedResolutions: Set<String> = []
    @ObservationIgnored private var inFlightKeys: Set<String> = []
    @ObservationIgnored private var failedURLs: Set<String> = []
    @ObservationIgnored private var images: [String: PlatformImage] = [:]
    @ObservationIgnored private var projectImages: [String: PlatformImage] = [:]

    private init() {
        loadManifest()
    }

    /// Pixel size used for sidebar/header icon thumbnails (covers 2×–3× Retina up to 32 pt).
    private static let thumbnailPixels: CGFloat = 96

    private static var manifestURL: URL? {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
            return nil
        }
        let bundleId = Bundle.main.bundleIdentifier ?? "Domovoi"
        return caches
            .appendingPathComponent(bundleId, isDirectory: true)
            .appendingPathComponent("project-icons-manifest.json")
    }

    private func loadManifest() {
        guard !manifestLoaded else { return }
        manifestLoaded = true
        guard let url = Self.manifestURL,
              let data = try? Data(contentsOf: url),
              let decoded = try? JSONDecoder().decode([String: String].self, from: data) else {
            return
        }
        manifest = decoded
    }

    private func scheduleManifestSave() {
        guard !manifestSavePending else { return }
        manifestSavePending = true
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 0.5) { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.manifestSavePending = false
                guard let url = Self.manifestURL,
                      let data = try? JSONEncoder().encode(self.manifest) else { return }
                try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? data.write(to: url, options: .atomic)
            }
        }
    }

    private func stableKey(projectId: String) -> String {
        guard !activeEnvironmentId.isEmpty, !projectId.isEmpty else { return "" }
        return "projicon-\(activeEnvironmentId)-\(projectId)"
    }

    private func manifestKey(projectId: String) -> String {
        "\(activeEnvironmentId)/\(projectId)"
    }

    func setEnvironment(_ environmentId: String) {
        if activeEnvironmentId != environmentId {
            activeEnvironmentId = environmentId
            reset()
        }
    }

    /// Synchronously returns the decoded image if already cached in memory or on disk.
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

    /// Synchronously returns the cached icon for a `ProjectIconView`, preferring
    /// the stable `projicon-<envId>-<projectId>` cache so icons render offline immediately.
    func cachedImage(for icon: ProjectIconView) -> PlatformImage? {
        if let url = icon.imageUrl, !url.isEmpty, let hit = images[url] {
            return hit
        }
        if !icon.projectId.isEmpty {
            if let hit = projectImages[icon.projectId] { return hit }
            let key = stableKey(projectId: icon.projectId)
            if !key.isEmpty,
               let fallbackURL = URL(string: "https://offline.local/\(key)"),
               let disk = ImageStore.shared.cachedThumbnail(ImageSource(url: fallbackURL, cacheKey: key), pixels: Self.thumbnailPixels) {
                projectImages[icon.projectId] = disk
                return disk
            }
        }
        return cachedImage(for: icon.imageUrl)
    }

    /// Preloads cached icons from disk for offline startup before the server responds.
    func preloadOffline(projects: [SidebarProjectView], rows: [ThreadRowView]) {
        guard !activeEnvironmentId.isEmpty else { return }
        var projectIds = Set<String>()
        for p in projects where !p.icon.projectId.isEmpty { projectIds.insert(p.icon.projectId) }
        for r in rows where !r.projectIcon.projectId.isEmpty { projectIds.insert(r.projectIcon.projectId) }
        for projectId in projectIds where projectImages[projectId] == nil {
            let key = stableKey(projectId: projectId)
            guard !key.isEmpty, !inFlightKeys.contains(key),
                  let data = ImageDiskCache.shared.read(ImageDiskCache.fileName(key)) else { continue }
            inFlightKeys.insert(key)
            Task.detached(priority: .utility) {
                guard let url = URL(string: "https://offline.local/\(key)") else { return }
                let source = ImageSource(url: url, cacheKey: key)
                guard let img = try? await ImageStore.shared.thumbnail(source, pixels: Self.thumbnailPixels) else {
                    _ = await MainActor.run { [weak self] in self?.inFlightKeys.remove(key) }
                    return
                }
                await MainActor.run { [weak self] in
                    guard let self else { return }
                    self.inFlightKeys.remove(key)
                    self.projectImages[projectId] = img
                    self.version &+= 1
                    self.onIconLoaded?(projectId)
                }
                _ = data
            }
        }
    }

    /// Reconciles all icons from the latest `SidebarView`: deduplicates server URL
    /// resolution requests and starts at most one background thumbnail fetch per icon.
    func reconcile(projects: [SidebarProjectView], rows: [ThreadRowView], core: Core) {
        let envId = core.view.connection.activeEnvironmentId
        if !envId.isEmpty && envId != activeEnvironmentId {
            activeEnvironmentId = envId
        }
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
                ensureFetched(url, projectId: icon.projectId, revision: icon.cacheKey)
            }
        }

        for project in projects { consider(project.icon) }
        for row in rows { consider(row.projectIcon) }
        preloadOffline(projects: projects, rows: rows)

        requestedResolutions.formIntersection(activeResolutions)
        // Keep failed set bounded to currently referenced URLs so transient failures can retry later.
        failedURLs.formIntersection(activeURLs)
    }

    /// Ensures a single icon URL is fetched and decoded off the main thread, keyed
    /// stably by `projicon-<envId>-<projectId>` when `projectId` is available.
    func ensureFetched(_ urlString: String?, projectId: String = "", revision: String? = nil) {
        guard let urlString, !urlString.isEmpty else { return }
        let mKey = (!activeEnvironmentId.isEmpty && !projectId.isEmpty) ? manifestKey(projectId: projectId) : ""
        let storedRevision = mKey.isEmpty ? nil : manifest[mKey]
        let revisionChanged = revision != nil && storedRevision != nil && revision != storedRevision
        let key = stableKey(projectId: projectId)
        let fetchId = key.isEmpty ? urlString : key

        if !revisionChanged {
            if let hit = images[urlString] {
                if !projectId.isEmpty { projectImages[projectId] = hit }
                return
            }
            if !projectId.isEmpty, let hit = projectImages[projectId], revision == nil || revision == storedRevision {
                images[urlString] = hit
                return
            }
        }
        if inFlightKeys.contains(fetchId) || (!revisionChanged && failedURLs.contains(urlString)) {
            return
        }
        guard let source = ImageSource(address: urlString, cacheKey: key) else { return }
        if revisionChanged {
            let diskKey = ImageDiskCache.fileName(key)
            // Overwrite stale revision by letting fetch pull fresh bytes from URL.
            images.removeValue(forKey: urlString)
            projectImages.removeValue(forKey: projectId)
            Task.detached(priority: .utility) {
                guard let (data, response) = try? await URLSession.shared.data(from: source.url),
                      (response as? HTTPURLResponse)?.statusCode == 200 else {
                    await MainActor.run { [weak self] in
                        self?.inFlightKeys.remove(fetchId)
                        self?.failedURLs.insert(urlString)
                    }
                    return
                }
                ImageDiskCache.shared.write(data, key: diskKey)
                let img = try? await ImageStore.shared.thumbnail(source, pixels: Self.thumbnailPixels)
                await MainActor.run { [weak self] in
                    guard let self else { return }
                    self.inFlightKeys.remove(fetchId)
                    if let img {
                        self.images[urlString] = img
                        if !projectId.isEmpty { self.projectImages[projectId] = img }
                        if let revision, !mKey.isEmpty {
                            self.manifest[mKey] = revision
                            self.scheduleManifestSave()
                        }
                        self.version &+= 1
                        self.onIconLoaded?(urlString)
                    } else {
                        self.failedURLs.insert(urlString)
                    }
                }
            }
            inFlightKeys.insert(fetchId)
            return
        }
        inFlightKeys.insert(fetchId)
        Task { @MainActor [weak self] in
            defer { self?.inFlightKeys.remove(fetchId) }
            do {
                let img = try await ImageStore.shared.thumbnail(source, pixels: Self.thumbnailPixels)
                guard let self else { return }
                self.images[urlString] = img
                if !projectId.isEmpty { self.projectImages[projectId] = img }
                if let revision, !mKey.isEmpty, self.manifest[mKey] != revision {
                    self.manifest[mKey] = revision
                    self.scheduleManifestSave()
                }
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
        ensureFetched(icon.imageUrl, projectId: icon.projectId, revision: icon.cacheKey)
    }

    func reset() {
        requestedResolutions.removeAll()
        inFlightKeys.removeAll()
        failedURLs.removeAll()
        images.removeAll()
        projectImages.removeAll()
        version &+= 1
    }
}
