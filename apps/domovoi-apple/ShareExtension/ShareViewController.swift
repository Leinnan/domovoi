import SwiftUI
import ImageIO
import UIKit
import UniformTypeIdentifiers

/// "Domovoi" in the share sheet: text, a link or images become the draft of a new
/// thread, which the app opens the next time it comes to the front.
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let items = (extensionContext?.inputItems as? [NSExtensionItem]) ?? []
        let host = UIHostingController(rootView: ShareView(items: items, done: { [weak self] in
            self?.extensionContext?.completeRequest(returningItems: nil)
        }, cancel: { [weak self] in
            self?.extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
        }))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }
}

private struct ShareView: View {
    let items: [NSExtensionItem]
    let done: () -> Void
    let cancel: () -> Void
    /// What the agent should do with it.
    @State private var instructions = ""
    /// The text or link that was shared, kept apart from the instructions.
    @State private var shared = ""
    /// Made ready to upload as they came in (`ImagePreparation`), with a
    /// small picture for the sheet.
    @State private var images: [ShareImage] = []
    @State private var loading = true
    @State private var error: String?
    /// The app's last list: the active server and its projects (reads v2 store first).
    private let store = WidgetStore.load()
    private let legacy = WidgetSnapshot.load()
    @State private var projectId = ""

    var body: some View {
        NavigationStack {
            Form {
                Section("Instructions") {
                    TextField("What should the agent do with this?", text: $instructions, axis: .vertical)
                        .lineLimit(2...6)
                }
                if !shared.isEmpty {
                    Section("Shared") {
                        Text(shared).font(.footnote).foregroundStyle(.secondary).lineLimit(8).textSelection(.enabled)
                    }
                }
                if let projects = store.activeServer?.projects ?? legacy?.projects.map({ $0.map { WidgetStore.ProjectItem(id: $0.id, title: $0.title) } }), !projects.isEmpty {
                    Section {
                        Picker("Project", selection: $projectId) {
                            Text("Last used").tag("")
                            ForEach(projects, id: \.id) { Text($0.title).tag($0.id) }
                        }
                    }
                }
                if !images.isEmpty {
                    Section("\(images.count) image\(images.count == 1 ? "" : "s")") {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack {
                                ForEach(images.indices, id: \.self) { i in
                                    Image(uiImage: images[i].preview).resizable().scaledToFill().frame(width: 72, height: 72).clipShape(RoundedRectangle(cornerRadius: 8))
                                }
                            }
                        }
                    }
                }
                Section {
                    if let server = store.activeServer?.label ?? legacy?.server, !server.isEmpty {
                        Text("Domovoi opens a new thread on \(server) with this the next time you open it.").font(.footnote).foregroundStyle(.secondary)
                    } else {
                        Label("Domovoi isn't paired with a server yet. This waits until you pair it.", systemImage: "exclamationmark.triangle")
                            .font(.footnote)
                            .foregroundStyle(.orange)
                    }
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                }
            }
            .navigationTitle("New Thread")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") { save() }
                        .disabled(loading || (message.isEmpty && images.isEmpty))
                }
            }
            .overlay { if loading { ProgressView() } }
        }
        .task { await load() }
    }

    /// The instructions, then what was shared.
    private var message: String {
        [instructions, shared].map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    private func save() {
        do {
            let files = images.prefix(4).map { (data: $0.prepared.data, fileExtension: $0.prepared.fileExtension) }
            try SharedDraft.save(text: message, images: files, projectId: projectId.isEmpty ? nil : projectId)
            done()
        } catch {
            self.error = "Couldn't keep it for Domovoi: \(error.localizedDescription)"
        }
    }

    private func load() async {
        var parts: [String] = []
        var problems: [ImagePreparationError] = []
        for provider in items.flatMap({ $0.attachments ?? [] }) {
            if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                // Four are kept: more decoded photos only use up the
                // extension's small memory limit (iOS stops it past that).
                if images.count < 4 {
                    switch await loadImage(provider) {
                    case .success(let image)?: images.append(image)
                    case .failure(let problem)?: problems.append(problem)
                    case nil: problems.append(.notAnImage)
                    }
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier),
                      let url = try? await provider.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL {
                parts.append(url.absoluteString)
            } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier),
                      let string = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String {
                parts.append(string)
            }
        }
        if shared.isEmpty { shared = parts.joined(separator: "\n\n") }
        if let problem = problems.first {
            error = problems.count == 1 ? "An image was left out: it \(problem.message)" : "\(problems.count) images were left out: one \(problem.message)"
        }
        loading = false
    }

    /// The image made ready to upload (`ImagePreparation`, as the app does)
    /// off the main thread; nil when the provider handed back nothing usable.
    private func loadImage(_ provider: NSItemProvider) async -> Result<ShareImage, ImagePreparationError>? {
        guard let item = try? await provider.loadItem(forTypeIdentifier: UTType.image.identifier) else { return nil }
        let picked: ShareImage.Picked
        if let image = item as? UIImage {
            picked = .picture(image)
        } else if let url = item as? URL {
            picked = .file(url)
        } else if let data = item as? Data {
            picked = .data(data)
        } else {
            return nil
        }
        return await Task.detached(priority: .userInitiated) { ShareImage.make(picked) }.value
    }
}

/// A shared image, ready to upload, and a small picture of it.
private struct ShareImage {
    let prepared: PreparedImage
    let preview: UIImage

    enum Picked {
        case picture(UIImage)
        case file(URL)
        case data(Data)
    }

    /// One at a time: an extension has little memory, and a large photo
    /// decodes to tens of megabytes.
    static func make(_ picked: Picked) -> Result<ShareImage, ImagePreparationError> {
        do {
            let prepared: PreparedImage
            switch picked {
            case .picture(let image): prepared = try ImagePreparation.prepare(image, policy: .standard)
            case .file(let url): prepared = try ImagePreparation.prepare(contentsOf: url, policy: .standard)
            case .data(let data): prepared = try ImagePreparation.prepare(data, policy: .standard)
            }
            guard let preview = ImagePreparation.thumbnail(prepared.data, pixels: 216) else { return .failure(.notAnImage) }
            return .success(ShareImage(prepared: prepared, preview: UIImage(cgImage: preview)))
        } catch let error as ImagePreparationError {
            return .failure(error)
        } catch {
            return .failure(.notAnImage)
        }
    }
}
