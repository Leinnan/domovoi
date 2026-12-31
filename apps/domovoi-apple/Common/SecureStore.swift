import Foundation
import Security
import Shared

/// The core's `Store` effect plus the device's iroh key.
///
/// iOS and macOS release builds keep everything in the Keychain. macOS debug
/// builds are signed ad hoc, so their signature changes with every build and
/// Keychain items would ask for permission each time; there the values live
/// in a file only the user can read
/// (`~/Library/Application Support/Domovoi/store.json`, mode 0600). A release
/// build moves an existing file into the Keychain once.
/// `DOMOVOI_STORE=memory` keeps nothing (smoke runs and snapshots).
final class SecureStore: @unchecked Sendable {
    private let memoryOnly = ProcessInfo.processInfo.environment["DOMOVOI_STORE"] == "memory"
    private var memory: [String: String] = [:]
    private let lock = NSLock()
    /// Separate lock for large `cache:` disk I/O so it never blocks Keychain access.
    private let cacheLock = NSLock()

    /// The login Keychain on the Mac, not the data protection one: that is
    /// where the items earlier builds saved are. Readable after the first
    /// unlock (a reconnect in the background works), and carried over in an
    /// encrypted backup to a new phone.
    private let keychain = KeychainStore(
        service: "com.crayen.domovoi.client",
        accessibility: .afterFirstUnlock,
        useDataProtectionOnMacOS: false,
        logSubsystem: "com.crayen.domovoi"
    )
    private let file = DebugFileSecretStore(
        fileURL: MevPlatformSystem.applicationSupportDirectory(appName: "Domovoi").appendingPathComponent("store.json"))
    /// Where `cache:` values live: files in the caches folder, not the
    /// Keychain (an offline copy of a thread list is large and not secret
    /// enough to need it; the system may clear it).
    private let cache = MevPlatformSystem.cachesDirectory(appName: "Domovoi")
        .map { CacheFileStore(directory: $0, magic: Data("DVLZ".utf8)) }

    #if os(macOS) && DEBUG
    private let useFile = true
    #else
    private let useFile = false
    #endif

    private var secrets: any SecretStore { useFile ? file : keychain }

    /// The cache for `key`, when it is a `cache:` one. A file an earlier
    /// build wrote (`.json`) is renamed to the store's name first.
    private func cache(for key: String) -> CacheFileStore? {
        guard key.hasPrefix("cache:"), let cache else { return nil }
        let url = cache.fileURL(for: key)
        let old = url.deletingPathExtension().appendingPathExtension("json")
        if FileManager.default.fileExists(atPath: old.path) {
            // A newer file wins: the old one is then only in the way.
            if (try? FileManager.default.moveItem(at: old, to: url)) == nil {
                try? FileManager.default.removeItem(at: old)
            }
        }
        return cache
    }

    func load(_ key: String) -> String? {
        if case .found(let value) = lookup(key) { return value }
        return nil
    }

    /// A Keychain that cannot be read (locked before the first unlock) is
    /// `.unavailable`: not the same as "nothing saved".
    func lookup(_ key: String) -> SecretLookup {
        if memoryOnly {
            lock.lock()
            defer { lock.unlock() }
            return memory[key].map(SecretLookup.found) ?? .missing
        }
        if key.hasPrefix("cache:") {
            cacheLock.lock()
            defer { cacheLock.unlock() }
            if let cache = cache(for: key) {
                return cache.load(key).map(SecretLookup.found) ?? .missing
            }
        }
        lock.lock()
        defer { lock.unlock() }
        return secrets.lookup(for: key)
    }

    @discardableResult
    func save(_ key: String, _ value: String) -> Bool {
        if memoryOnly {
            lock.lock()
            defer { lock.unlock() }
            memory[key] = value
            return true
        }
        if key.hasPrefix("cache:") {
            cacheLock.lock()
            defer { cacheLock.unlock() }
            if let cache = cache(for: key) { return cache.save(key, value: value) }
        }
        lock.lock()
        defer { lock.unlock() }
        let saved = secrets.setSecret(value, for: key)
        if !saved { NSLog("Domovoi: %@ could not be saved", key) }
        return saved
    }

    @discardableResult
    func delete(_ key: String) -> Bool {
        if memoryOnly {
            lock.lock()
            defer { lock.unlock() }
            memory[key] = nil
            return true
        }
        if key.hasPrefix("cache:") {
            cacheLock.lock()
            defer { cacheLock.unlock() }
            if let cache = cache(for: key) { return cache.delete(key) }
        }
        lock.lock()
        defer { lock.unlock() }
        return secrets.removeSecret(for: key)
    }

    /// This device's iroh secret key (its identity to remote servers),
    /// created on first use. `nil` when the Keychain cannot be read or a new
    /// key cannot be kept: a key that is not kept would make a new identity
    /// on every start, and every server would ask to pair again.
    func deviceKey() -> String? {
        switch lookup("deviceKey") {
        case .found(let key) where key.count == 64:
            return key
        case .found:
            NSLog("Domovoi: the saved device key is invalid")
            return nil
        case .unavailable(let status):
            NSLog("Domovoi: the device key could not be read (OSStatus %d)", status)
            return nil
        case .missing:
            let key = tunnelGenerateKey()
            if !memoryOnly && !useFile {
                // Another process may have created the device identity since the read.
                let status = keychain.write(key, for: "deviceKey", addOnly: true)
                guard status == errSecSuccess || status == errSecDuplicateItem,
                      let saved = load("deviceKey"), saved.count == 64 else { return nil }
                return saved
            }
            guard save("deviceKey", key), load("deviceKey") == key else {
                NSLog("Domovoi: a new device key could not be saved")
                return nil
            }
            return key
        }
    }

    #if os(macOS)
    var needsKeychainPreparation: Bool { !memoryOnly && !useFile }

    /// Check the existing items before starting the core, which treats a nil
    /// value as missing. Older releases may need approval per item.
    func prepareKeychain() -> Bool {
        lock.lock()
        defer { lock.unlock() }

        // Fast path: every item in a single Keychain IPC call.
        if (try? keychain.allSecrets()) != nil { return migrateFileToKeychain() }

        // Fallback: probe keys individually (handles legacy ACL prompts per item).
        let search: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: keychain.service,
            kSecReturnAttributes as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll,
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(search as CFDictionary, &result)
        switch status {
        case errSecSuccess:
            guard let items = result as? [[String: Any]] else { return false }
            for item in items {
                guard let key = item[kSecAttrAccount as String] as? String else { return false }
                switch keychain.lookup(for: key) {
                case .found: break
                case .missing: return false
                case .unavailable(let status):
                    NSLog("Domovoi: the Keychain is unavailable (OSStatus %d)", status)
                    return false
                }
            }
        case errSecItemNotFound:
            break
        default:
            NSLog("Domovoi: the Keychain is unavailable (OSStatus %d)", status)
            return false
        }

        return migrateFileToKeychain()
    }

    /// Import values saved by the debug app without replacing release values.
    /// A file that cannot be read is left alone and does not stop the launch.
    private func migrateFileToKeychain() -> Bool {
        if case .unavailable = file.lookup(for: "deviceKey") {
            NSLog("Domovoi: the debug store could not be read for import")
            return true
        }
        return file.migrate(to: keychain)
    }
    #endif
}
