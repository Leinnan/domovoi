import CryptoKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
typealias PlatformImage = NSImage
#else
import UIKit
typealias PlatformImage = UIImage
#endif

extension Image {
    init(platformImage: PlatformImage) {
        #if os(macOS)
        self.init(nsImage: platformImage)
        #else
        self.init(uiImage: platformImage)
        #endif
    }
}

/// An image as the server sent it: the bytes Share, Copy and Save hand on
/// untouched, and what kind of image they are.
final class ImageFile: @unchecked Sendable {
    let data: Data
    let type: UTType

    init(data: Data, type: UTType) {
        self.data = data
        self.type = type
    }

    /// `name` with the extension its bytes call for ("shot" → "shot.png").
    func fileName(_ name: String) -> String {
        let base = (name as NSString).deletingPathExtension
        let stem = base.isEmpty ? "Image" : base
        guard let ext = type.preferredFilenameExtension else { return name.isEmpty ? stem : name }
        return "\(stem).\(ext)"
    }
}

/// A decoded picture, handed between the decoding task and the main actor.
private final class Picture: @unchecked Sendable {
    let image: PlatformImage
    init(_ image: PlatformImage) { self.image = image }
}

/// Where an image's bytes come from, and what they are cached under (in
/// memory and on disk): the image's SHA-256 when the server gives one (with
/// `-thumb` for its thumbnail's), so a link that changed or expired still
/// finds them; else a hash of the link itself.
struct ImageSource: Hashable, Sendable {
    let url: URL
    let key: String

    init(url: URL, cacheKey: String = "", thumbnail: Bool = false) {
        self.url = url
        if cacheKey.isEmpty {
            key = "url-" + ImageDiskCache.digest(url.absoluteString)
        } else {
            key = ImageDiskCache.fileName(cacheKey) + (thumbnail ? "-thumb" : "")
        }
    }

    init?(address: String, cacheKey: String = "", thumbnail: Bool = false) {
        guard !address.isEmpty, let url = URL(string: address) else { return nil }
        self.init(url: url, cacheKey: cacheKey, thumbnail: thumbnail)
    }
}

/// Image bytes kept between launches, in Caches/<bundle id>/images, the
/// least recently used let go past `limit`. Called off the main thread.
final class ImageDiskCache: @unchecked Sendable {
    static let shared = ImageDiskCache()

    private let directory: URL?
    private let limit = 500 << 20
    private let lock = NSLock()
    /// The folder's size as last counted plus what was written since; nil
    /// until the first write counts it.
    private var total: Int?
    private var trimming = false

    private init() {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
        // On the Mac (no sandbox) Caches is shared by every app.
        let folder = caches?.appendingPathComponent(Bundle.main.bundleIdentifier ?? "Domovoi", isDirectory: true)
            .appendingPathComponent("images", isDirectory: true)
        if let folder { try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
        directory = folder
    }

    static func digest(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// A key as a file name: as it is when it's plain (a hex digest), else hashed.
    static func fileName(_ key: String) -> String {
        let plain = key.count <= 128 && key.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) && $0.isASCII || $0 == "-" || $0 == "_" }
        return plain ? key : "k-" + digest(key)
    }

    /// The bytes kept under `key`, marked as just used.
    func read(_ key: String) -> Data? {
        guard let file = directory?.appendingPathComponent(key),
              let data = try? Data(contentsOf: file, options: .mappedIfSafe) else { return nil }
        try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: file.path)
        return data
    }

    func write(_ data: Data, key: String) {
        guard let file = directory?.appendingPathComponent(key) else { return }
        do { try data.write(to: file, options: .atomic) } catch { return }
        lock.lock()
        if let size = total { total = size + data.count }
        let over = (total ?? .max) > limit && !trimming
        if over { trimming = true }
        lock.unlock()
        if over { trim() }
    }

    /// Counts the folder and, past the limit, removes the files used
    /// longest ago until it's a fifth under.
    private func trim() {
        defer {
            lock.lock()
            trimming = false
            lock.unlock()
        }
        guard let directory else { return }
        let keys: [URLResourceKey] = [.contentModificationDateKey, .totalFileAllocatedSizeKey, .fileSizeKey]
        guard let files = try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: keys) else { return }
        var entries = files.map { file -> (url: URL, date: Date, size: Int) in
            let values = try? file.resourceValues(forKeys: Set(keys))
            return (file, values?.contentModificationDate ?? .distantPast, values?.totalFileAllocatedSize ?? values?.fileSize ?? 0)
        }
        var size = entries.reduce(0) { $0 + $1.size }
        if size > limit {
            entries.sort { $0.date < $1.date }
            let target = limit / 5 * 4
            for entry in entries where size > target {
                if (try? FileManager.default.removeItem(at: entry.url)) != nil { size -= entry.size }
            }
        }
        lock.lock()
        total = size
        lock.unlock()
    }
}

/// The transcript's images, fetched once: their bytes (kept for Share, Copy
/// and Save, in memory and on disk), thumbnails made for the size they show
/// at, and the few full pictures the viewer has open. A thumbnail of a large
/// screenshot costs a fraction of the whole picture. Memory, then disk, then
/// the network: an image cached by its digest never waits on a link (the
/// core may still be showing one that expired).
@MainActor
final class ImageStore {
    static let shared = ImageStore()

    private let files = NSCache<NSString, ImageFile>()
    private let thumbnails = NSCache<NSString, Picture>()
    private let pictures = NSCache<NSString, Picture>()
    /// One load per image, however many tiles ask at once.
    private var fetching: [String: Task<ImageFile, Error>] = [:]

    /// The disk cache stands in for URLSession's; cookies stay disabled so
    /// remote servers sharing `127.0.0.1:<port>` never leak cookies across each other.
    nonisolated private static let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60
        return URLSession(configuration: config)
    }()

    private init() {
        files.totalCostLimit = 96 << 20
        thumbnails.totalCostLimit = 64 << 20
        pictures.countLimit = 6
    }

    func cachedFile(_ source: ImageSource) -> ImageFile? { files.object(forKey: source.key as NSString) }

    func cachedThumbnail(_ source: ImageSource, pixels: CGFloat) -> PlatformImage? {
        thumbnails.object(forKey: Self.thumbnailKey(source, pixels))?.image
    }

    func cachedPicture(_ source: ImageSource) -> PlatformImage? { pictures.object(forKey: source.key as NSString)?.image }

    /// The image's bytes: from memory, else from disk, else fetched (and kept on disk).
    func file(_ source: ImageSource) async throws -> ImageFile {
        if let file = cachedFile(source) { return file }
        if let running = fetching[source.key] { return try await running.value }
        let task = Task.detached(priority: .userInitiated) { try await Self.load(source) }
        fetching[source.key] = task
        defer { fetching[source.key] = nil }
        let file = try await task.value
        files.setObject(file, forKey: source.key as NSString, cost: file.data.count)
        return file
    }

    /// A picture whose longer side is at most `pixels`, turned upright.
    func thumbnail(_ source: ImageSource, pixels: CGFloat) async throws -> PlatformImage {
        let key = Self.thumbnailKey(source, pixels)
        if let hit = thumbnails.object(forKey: key) { return hit.image }
        let file = try await file(source)
        let picture = try await Task.detached(priority: .userInitiated) { try Self.downsample(file.data, pixels: pixels) }.value
        thumbnails.setObject(picture, forKey: key, cost: Self.cost(picture.image))
        return picture.image
    }

    /// The whole picture, decoded off the main thread.
    func picture(_ source: ImageSource) async throws -> PlatformImage {
        if let hit = pictures.object(forKey: source.key as NSString) { return hit.image }
        let file = try await file(source)
        let picture = try await Task.detached(priority: .userInitiated) { try await Self.decode(file.data) }.value
        pictures.setObject(picture, forKey: source.key as NSString)
        return picture.image
    }

    private static func thumbnailKey(_ source: ImageSource, _ pixels: CGFloat) -> NSString {
        "\(source.key)\n\(Int(pixels))" as NSString
    }

    private static func cost(_ image: PlatformImage) -> Int {
        #if os(macOS)
        let size = image.representations.first.map { CGSize(width: $0.pixelsWide, height: $0.pixelsHigh) } ?? image.size
        return Int(size.width * size.height * 4)
        #else
        return Int(image.size.width * image.scale * image.size.height * image.scale * 4)
        #endif
    }

    nonisolated private static func load(_ source: ImageSource) async throws -> ImageFile {
        if let data = ImageDiskCache.shared.read(source.key), let file = try? imageFile(data) { return file }
        let (data, response) = try await session.data(from: source.url)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        let file = try imageFile(data)
        ImageDiskCache.shared.write(data, key: source.key)
        return file
    }

    nonisolated private static func imageFile(_ data: Data) throws -> ImageFile {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), CGImageSourceGetCount(source) > 0 else {
            throw URLError(.cannotDecodeContentData)
        }
        let type = (CGImageSourceGetType(source) as String?).flatMap { UTType($0) } ?? .png
        return ImageFile(data: data, type: type)
    }

    nonisolated private static func downsample(_ data: Data, pixels: CGFloat) throws -> Picture {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, Int(pixels)),
        ]
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            throw URLError(.cannotDecodeContentData)
        }
        #if os(macOS)
        return Picture(NSImage(cgImage: cg, size: CGSize(width: cg.width, height: cg.height)))
        #else
        return Picture(UIImage(cgImage: cg))
        #endif
    }

    nonisolated private static func decode(_ data: Data) async throws -> Picture {
        #if os(macOS)
        guard let image = NSImage(data: data) else { throw URLError(.cannotDecodeContentData) }
        return Picture(image)
        #else
        guard let image = UIImage(data: data) else { throw URLError(.cannotDecodeContentData) }
        // Decoded now, not on the first frame that draws it.
        return Picture(await image.byPreparingForDisplay() ?? image)
        #endif
    }
}
