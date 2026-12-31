import App
import AppKit
import Foundation
import Quartz

/// Local Finder, Quick Look, default-app, and Terminal actions when the client
/// is connected to a server running on the same Mac.
@MainActor
enum LocalFileActions {
    static func resolvedPath(root: String, relativePath: String) -> String {
        guard !relativePath.isEmpty else { return root }
        if relativePath.hasPrefix("/") { return relativePath }
        return (root as NSString).appendingPathComponent(relativePath)
    }

    static func canReveal(connection: ConnectionView, root: String, relativePath: String = "") -> Bool {
        guard connection.isOnThisMac, !root.isEmpty else { return false }
        return FileManager.default.fileExists(atPath: resolvedPath(root: root, relativePath: relativePath))
    }

    static func canRevealAbsolute(connection: ConnectionView, path: String) -> Bool {
        guard connection.isOnThisMac, !path.isEmpty else { return false }
        return FileManager.default.fileExists(atPath: path)
    }

    static func revealInFinder(_ path: String) {
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isDir) else { return }
        if isDir.boolValue {
            NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: path)
        } else {
            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
        }
    }

    static func openInDefaultApp(_ path: String) {
        let url = URL(fileURLWithPath: path)
        NSWorkspace.shared.open(url)
    }

    static func openInTerminal(_ path: String) {
        var isDir: ObjCBool = false
        let target: String
        if FileManager.default.fileExists(atPath: path, isDirectory: &isDir), isDir.boolValue {
            target = path
        } else {
            target = (path as NSString).deletingLastPathComponent
        }
        let dirURL = URL(fileURLWithPath: target)
        let terminalURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Terminal")
            ?? URL(fileURLWithPath: "/System/Applications/Utilities/Terminal.app")
        NSWorkspace.shared.open([dirURL], withApplicationAt: terminalURL, configuration: NSWorkspace.OpenConfiguration())
    }

    static func quickLook(_ path: String) {
        guard FileManager.default.fileExists(atPath: path) else { return }
        QuickLookCoordinator.shared.show(url: URL(fileURLWithPath: path))
    }
}

@MainActor
private final class QuickLookCoordinator: NSObject, @preconcurrency QLPreviewPanelDataSource, QLPreviewPanelDelegate {
    static let shared = QuickLookCoordinator()
    private var previewURL: URL?

    func show(url: URL) {
        previewURL = url
        guard let panel = QLPreviewPanel.shared() else { return }
        panel.dataSource = self
        panel.delegate = self
        panel.reloadData()
        if panel.isVisible {
            panel.orderFront(nil)
        } else {
            panel.makeKeyAndOrderFront(nil)
        }
    }

    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int {
        previewURL == nil ? 0 : 1
    }

    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> (any QLPreviewItem)! {
        previewURL as NSURL?
    }
}
