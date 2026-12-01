import AppKit
import ImageIO

/// An image made ready to attach by the core's upload policy
/// (`ImagePreparation`, as on iPhone): at most `maxEdge` pixels on its long
/// side, JPEG, or PNG when it has transparency; an animated GIF as it is.
struct ImageAttachment: Sendable {
    let name: String
    let mimeType: String
    let data: Data
    /// A small picture for the composer's chip.
    let thumbnail: CGImage?

    static func prepare(_ data: Data, name: String, policy: ImageUploadPolicy) -> Result<ImageAttachment, ImagePreparationError> {
        do {
            let prepared = try ImagePreparation.prepare(data, policy: policy)
            return .success(ImageAttachment(
                name: prepared.fileName(name.isEmpty ? "image" : name),
                mimeType: prepared.mimeType,
                data: prepared.data,
                thumbnail: ImagePreparation.thumbnail(prepared.data, pixels: 96)
            ))
        } catch let error as ImagePreparationError {
            return .failure(error)
        } catch {
            return .failure(.notAnImage)
        }
    }
}
