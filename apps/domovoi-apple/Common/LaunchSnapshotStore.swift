@preconcurrency import App
import Foundation
import Serde

/// Instant pre-Keychain launch snapshot stored in `Caches/<bundle>/launch-snapshot.bin`.
/// Holds only non-secret UI chrome (active environment label/id and last `SidebarView`)
/// so the window can paint the cached sidebar on frame 1 before Keychain/core startup finishes.
enum LaunchSnapshotStore {
    struct Metadata: Codable, Sendable {
        let schemaVersion: UInt32
        let activeEnvironmentId: String
        let activeEnvironmentLabel: String
        let activeEnvironmentRemote: Bool
        let environments: [EnvironmentEntry]
        let savedAtMs: Int64
    }

    struct EnvironmentEntry: Codable, Sendable {
        let id: String
        let label: String
        let detail: String
        let remote: Bool
        let serverId: String
    }

    struct Snapshot: @unchecked Sendable {
        let metadata: Metadata
        let sidebar: SidebarView
    }

    private static let magic: [UInt8] = [0x44, 0x56, 0x4C, 0x53] // "DVLS"
    /// Bump whenever `SidebarView` bincode layout changes incompatibly.
    private static let schemaVersion: UInt32 = 2
    private static let maxBytes = 8 * 1024 * 1024

    private static var fileURL: URL? {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
            return nil
        }
        let bundleId = Bundle.main.bundleIdentifier ?? "Domovoi"
        return caches
            .appendingPathComponent(bundleId, isDirectory: true)
            .appendingPathComponent("launch-snapshot.bin")
    }

    static func load() -> Snapshot? {
        if ProcessInfo.processInfo.environment["DOMOVOI_STORE"] == "memory" {
            return nil
        }
        guard let url = fileURL,
              let data = try? Data(contentsOf: url, options: .mappedIfSafe),
              data.count >= 12,
              data.count <= maxBytes else {
            return nil
        }
        return data.withUnsafeBytes { raw -> Snapshot? in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return nil }
            for i in 0..<4 where base[i] != magic[i] { return nil }
            let version = UnsafeRawPointer(base.advanced(by: 4)).loadUnaligned(as: UInt32.self).littleEndian
            guard version == schemaVersion else { return nil }
            let metaLen = Int(UnsafeRawPointer(base.advanced(by: 8)).loadUnaligned(as: UInt32.self).littleEndian)
            let metaStart = 12
            let metaEnd = metaStart + metaLen
            guard metaLen >= 0, metaEnd <= data.count else { return nil }
            let metaData = Data(bytesNoCopy: UnsafeMutableRawPointer(mutating: base.advanced(by: metaStart)),
                                count: metaLen,
                                deallocator: .none)
            guard let metadata = try? JSONDecoder().decode(Metadata.self, from: metaData),
                  metadata.schemaVersion == schemaVersion else {
                return nil
            }
            let sidebarCount = data.count - metaEnd
            guard sidebarCount > 0 else { return nil }
            let buffer = UnsafeBufferPointer(start: base.advanced(by: metaEnd), count: sidebarCount)
            let deserializer = BincodeDeserializer(unsafeBuffer: buffer)
            guard let sidebar = try? SidebarView.deserialize(deserializer: deserializer),
                  deserializer.get_buffer_offset() == sidebarCount else {
                return nil
            }
            return Snapshot(metadata: metadata, sidebar: sidebar)
        }
    }

    static func save(connection: ConnectionView, sidebar: SidebarView) {
        if ProcessInfo.processInfo.environment["DOMOVOI_STORE"] == "memory" {
            return
        }
        guard !connection.activeEnvironmentId.isEmpty,
              (!sidebar.projects.isEmpty || !sidebar.sections.isEmpty),
              let url = fileURL else {
            return
        }
        let activeEnv = connection.environments.first { $0.id == connection.activeEnvironmentId }
        let metadata = Metadata(
            schemaVersion: schemaVersion,
            activeEnvironmentId: connection.activeEnvironmentId,
            activeEnvironmentLabel: activeEnv?.label ?? connection.environmentLabel,
            activeEnvironmentRemote: activeEnv?.remote ?? connection.remote,
            environments: connection.environments.map {
                EnvironmentEntry(id: $0.id, label: $0.label, detail: $0.detail, remote: $0.remote, serverId: $0.serverId)
            },
            savedAtMs: Int64(Date().timeIntervalSince1970 * 1000)
        )
        guard let metaData = try? JSONEncoder().encode(metadata) else { return }
        let serializer = BincodeSerializer()
        guard (try? sidebar.serialize(serializer: serializer)) != nil else { return }
        let sidebarBytes = serializer.get_bytes()
        guard 12 + metaData.count + sidebarBytes.count <= maxBytes else { return }

        var out = Data(capacity: 12 + metaData.count + sidebarBytes.count)
        out.append(contentsOf: magic)
        var ver = schemaVersion.littleEndian
        var len = UInt32(metaData.count).littleEndian
        withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
        withUnsafeBytes(of: &len) { out.append(contentsOf: $0) }
        out.append(metaData)
        out.append(contentsOf: sidebarBytes)

        try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? out.write(to: url, options: .atomic)
    }

    static func clear() {
        guard let url = fileURL else { return }
        try? FileManager.default.removeItem(at: url)
    }
}
