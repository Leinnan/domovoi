import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
#if os(iOS)
import UIKit
#endif
// The share extension has no core; the app's types aren't there.
#if !DOMOVOI_SHARE_EXTENSION
import App
#endif

/// How images are made ready before they're attached (the core's
/// `UploadPolicyView`; the share extension, which has no core, uses
/// `standard`, the same numbers).
struct ImageUploadPolicy: Sendable {
    /// The longest side, in pixels; larger images are scaled down.
    var maxEdge: Int
    /// JPEG quality, 0...1.
    var jpegQuality: Double
    /// Larger than this after preparing, an image isn't sent.
    var maxBytes: Int

    static let standard = ImageUploadPolicy(maxEdge: 4096, jpegQuality: 0.92, maxBytes: 20 << 20)
}

/// An image ready to upload, as it goes: its bytes and what kind they are.
struct PreparedImage: Sendable {
    let data: Data
    /// `image/jpeg`, `image/png` or `image/gif`.
    let mimeType: String
    /// `jpg`, `png` or `gif`, for the attachment's name.
    let fileExtension: String
    let width: Int
    let height: Int

    /// `base` with this image's extension ("IMG_1234.HEIC" → "IMG_1234.jpg").
    func fileName(_ base: String) -> String {
        // Only an image's extension goes ("Shot at 10.15.30" keeps its ".30").
        let ext = (base as NSString).pathExtension
        let isImage = UTType(filenameExtension: ext)?.conforms(to: .image) ?? false
        let stem = isImage ? (base as NSString).deletingPathExtension : base
        return "\(stem.isEmpty ? "Image" : stem).\(fileExtension)"
    }
}

enum ImagePreparationError: Error {
    case notAnImage
    /// Over the policy's `maxBytes` even after preparing.
    case tooLarge(bytes: Int, limit: Int)

    var message: String {
        switch self {
        case .notAnImage:
            "isn't an image that can be attached."
        case .tooLarge(_, let limit):
            "is too large to attach (over \(ByteCountFormatter.string(fromByteCount: Int64(limit), countStyle: .file)))."
        }
    }
}

/// The one rule every shell applies before an image is attached: scaled so
/// its long side is at most `maxEdge` (never up), turned upright, and sent as
/// JPEG at `jpegQuality` — unless it has transparency, then PNG. An animated
/// GIF goes untouched. HEIC, TIFF, WebP and the rest become JPEG (or PNG)
/// the same way. Metadata (location included) is not carried over.
enum ImagePreparation {
    static func prepare(_ data: Data, policy: ImageUploadPolicy) throws -> PreparedImage {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), CGImageSourceGetCount(source) > 0 else {
            throw ImagePreparationError.notAnImage
        }
        let type = (CGImageSourceGetType(source) as String?).flatMap(UTType.init)
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any] ?? [:]
        let width = properties[kCGImagePropertyPixelWidth] as? Int ?? 0
        let height = properties[kCGImagePropertyPixelHeight] as? Int ?? 0
        if let type, type.conforms(to: .gif), CGImageSourceGetCount(source) > 1 {
            guard data.count <= policy.maxBytes else { throw ImagePreparationError.tooLarge(bytes: data.count, limit: policy.maxBytes) }
            return PreparedImage(data: data, mimeType: "image/gif", fileExtension: "gif", width: width, height: height)
        }
        let longest = max(width, height)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, longest > 0 ? min(policy.maxEdge, longest) : policy.maxEdge),
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
            throw ImagePreparationError.notAnImage
        }
        let mayHaveAlpha = properties[kCGImagePropertyHasAlpha] as? Bool ?? true
        return try encode(image, policy: policy, checkAlpha: mayHaveAlpha)
    }

    static func prepare(contentsOf url: URL, policy: ImageUploadPolicy) throws -> PreparedImage {
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else { throw ImagePreparationError.notAnImage }
        return try prepare(data, policy: policy)
    }

    /// An upright picture already in memory (scaled down here if it's larger).
    static func prepare(_ image: CGImage, policy: ImageUploadPolicy) throws -> PreparedImage {
        try encode(scaled(image, maxEdge: policy.maxEdge), policy: policy, checkAlpha: true)
    }

    #if os(iOS)
    /// A picture from the camera or the clipboard: drawn upright at its
    /// pixel size (`scale = 1`, not the screen's), scaled down if needed.
    static func prepare(_ image: UIImage, policy: ImageUploadPolicy) throws -> PreparedImage {
        let pixels = CGSize(width: image.size.width * image.scale, height: image.size.height * image.scale)
        let longest = max(pixels.width, pixels.height)
        guard longest > 0 else { throw ImagePreparationError.notAnImage }
        let ratio = min(1, CGFloat(policy.maxEdge) / longest)
        let size = CGSize(width: max(1, (pixels.width * ratio).rounded()), height: max(1, (pixels.height * ratio).rounded()))
        let format = UIGraphicsImageRendererFormat.default()
        format.scale = 1
        format.preferredRange = .standard
        format.opaque = image.cgImage.map { !hasAlphaChannel($0) } ?? false
        let rendered = UIGraphicsImageRenderer(size: size, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: size))
        }
        guard let cg = rendered.cgImage else { throw ImagePreparationError.notAnImage }
        return try encode(cg, policy: policy, checkAlpha: !format.opaque)
    }
    #endif

    /// A small picture of encoded image bytes, for a composer chip.
    static func thumbnail(_ data: Data, pixels: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, pixels),
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    // MARK: Steps

    private static func encode(_ image: CGImage, policy: ImageUploadPolicy, checkAlpha: Bool) throws -> PreparedImage {
        let png = checkAlpha && hasTransparency(image)
        let type: UTType = png ? .png : .jpeg
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data as CFMutableData, type.identifier as CFString, 1, nil) else {
            throw ImagePreparationError.notAnImage
        }
        let options: [CFString: Any] = png ? [:] : [kCGImageDestinationLossyCompressionQuality: min(1, max(0, policy.jpegQuality))]
        CGImageDestinationAddImage(destination, image, options as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw ImagePreparationError.notAnImage }
        guard data.length <= policy.maxBytes else { throw ImagePreparationError.tooLarge(bytes: data.length, limit: policy.maxBytes) }
        return PreparedImage(
            data: data as Data,
            mimeType: png ? "image/png" : "image/jpeg",
            fileExtension: png ? "png" : "jpg",
            width: image.width,
            height: image.height
        )
    }

    private static func scaled(_ image: CGImage, maxEdge: Int) -> CGImage {
        let longest = max(image.width, image.height)
        guard longest > maxEdge, maxEdge > 0 else { return image }
        let ratio = Double(maxEdge) / Double(longest)
        let width = max(1, Int((Double(image.width) * ratio).rounded()))
        let height = max(1, Int((Double(image.height) * ratio).rounded()))
        let space = image.colorSpace.flatMap { $0.model == .rgb ? $0 : nil } ?? CGColorSpace(name: CGColorSpace.sRGB)!
        guard let context = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return image }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage() ?? image
    }

    /// Whether the pixels have an alpha channel at all.
    private static func hasAlphaChannel(_ image: CGImage) -> Bool {
        switch image.alphaInfo {
        case .none, .noneSkipFirst, .noneSkipLast: false
        default: true
        }
    }

    /// Whether any pixel is less than opaque: an alpha channel alone isn't
    /// enough (screenshots and many PNGs carry one, all opaque).
    static func hasTransparency(_ image: CGImage) -> Bool {
        guard hasAlphaChannel(image) else { return false }
        let width = image.width, height = image.height
        guard width > 0, height > 0,
              let context = CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(),
                bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue
              ) else { return true }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        guard let base = context.data else { return true }
        let count = context.bytesPerRow * height
        let rowBytes = context.bytesPerRow
        // Eight pixels at a time; padding past each row's width is never
        // drawn, so rows with padding are checked a pixel at a time.
        if rowBytes == width {
            let words = count / 8
            let wide = base.bindMemory(to: UInt64.self, capacity: words)
            for i in 0..<words where wide[i] != .max { return true }
            let bytes = base.bindMemory(to: UInt8.self, capacity: count)
            for i in (words * 8)..<count where bytes[i] != .max { return true }
            return false
        }
        let bytes = base.bindMemory(to: UInt8.self, capacity: count)
        for y in 0..<height {
            let row = y * rowBytes
            for x in 0..<width where bytes[row + x] != .max { return true }
        }
        return false
    }
}

#if !DOMOVOI_SHARE_EXTENSION
extension ImageUploadPolicy {
    /// The core's numbers (`ComposerView.uploadPolicy`).
    init(_ view: UploadPolicyView) {
        self.init(maxEdge: Int(view.maxEdge), jpegQuality: Double(view.jpegQuality) / 100, maxBytes: Int(view.maxBytes))
    }
}
#endif
