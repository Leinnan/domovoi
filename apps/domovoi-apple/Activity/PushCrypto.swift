import CryptoKit
import Foundation
import Security

/// End-to-end encryption for APNs `mutable-content` alert pushes, matching
/// `crates/domovoi-sys/src/push_crypto.rs` byte-for-byte.
///
/// The private key lives strictly in its own Keychain access group
/// (`$(AppIdentifierPrefix)com.crayen.domovoi.shared`) so `DomovoiNotificationService`
/// can decrypt alerts without touching `SecureStore`'s existing `deviceKey` or
/// paired server tokens.
struct DecryptedPushPayload: Codable, Sendable {
    var environmentId: String?
    var threadId: String?
    var title: String?
    var subtitle: String?
    var body: String?
    var category: String?
    var requestId: String?
    var questionId: String?
    var urgency: String?
    var relevanceScore: Double?
    var widgetDelta: WidgetDelta?
}

enum PushCryptoError: Error, Sendable {
    case missingKey
    case invalidEnvelope
    case decryptionFailed
}

enum PushCrypto {
    static let info = Data("domovoi-apns-e2ee-v1".utf8)
    private static let keyService = "com.crayen.domovoi.push-e2ee"
    private static let keyAccount = "p256-private-key"

    /// Resolved access group from Info.plist (`AppIdentifierPrefix` + `com.crayen.domovoi.shared`),
    /// or `nil` on unsigned simulator builds.
    static var accessGroup: String? {
        guard let prefix = Bundle.main.object(forInfoDictionaryKey: "AppIdentifierPrefix") as? String,
              !prefix.isEmpty, !prefix.contains("$(") else {
            return nil
        }
        return "\(prefix)com.crayen.domovoi.shared"
    }

    static func publicKeyBase64Url() -> String? {
        guard let key = try? loadOrCreatePrivateKey() else { return nil }
        return base64UrlEncode(key.publicKey.x963Representation)
    }

    static func loadOrCreatePrivateKey() throws -> P256.KeyAgreement.PrivateKey {
        if let existing = loadPrivateKey() { return existing }
        let created = P256.KeyAgreement.PrivateKey()
        savePrivateKey(created)
        return created
    }

    private static func baseQuery() -> [String: Any] {
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: keyService,
            kSecAttrAccount as String: keyAccount,
        ]
        if let group = accessGroup {
            q[kSecAttrAccessGroup as String] = group
        }
        return q
    }

    static func loadPrivateKey() -> P256.KeyAgreement.PrivateKey? {
        var q = baseQuery()
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        var status = SecItemCopyMatching(q as CFDictionary, &out)
        if status == errSecMissingEntitlement, q[kSecAttrAccessGroup as String] != nil {
            q.removeValue(forKey: kSecAttrAccessGroup as String)
            status = SecItemCopyMatching(q as CFDictionary, &out)
        }
        guard status == errSecSuccess, let data = out as? Data else { return nil }
        return try? P256.KeyAgreement.PrivateKey(rawRepresentation: data)
    }

    private static func savePrivateKey(_ key: P256.KeyAgreement.PrivateKey) {
        let data = key.rawRepresentation
        var attrs = baseQuery()
        attrs[kSecValueData as String] = data
        attrs[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        var status = SecItemAdd(attrs as CFDictionary, nil)
        if status == errSecDuplicateItem {
            let update: [String: Any] = [kSecValueData as String: data]
            status = SecItemUpdate(baseQuery() as CFDictionary, update as CFDictionary)
        }
        if status == errSecMissingEntitlement, attrs[kSecAttrAccessGroup as String] != nil {
            // Unsigned simulator build fallback (single-process only).
            attrs.removeValue(forKey: kSecAttrAccessGroup as String)
            let _ = SecItemAdd(attrs as CFDictionary, nil)
        }
    }

    static func decryptEnvelope(_ envelope: [String: Any], using privateKey: P256.KeyAgreement.PrivateKey? = nil) throws -> DecryptedPushPayload {
        guard let key = privateKey ?? loadPrivateKey() else {
            throw PushCryptoError.missingKey
        }
        guard let epkB64 = envelope["epk"] as? String,
              let saltB64 = envelope["salt"] as? String,
              let ctB64 = envelope["ct"] as? String,
              let epkData = base64UrlDecode(epkB64),
              let saltData = base64UrlDecode(saltB64),
              let ctData = base64UrlDecode(ctB64),
              ctData.count >= 16 else {
            throw PushCryptoError.invalidEnvelope
        }
        let epk = try P256.KeyAgreement.PublicKey(x963Representation: epkData)
        let shared = try key.sharedSecretFromKeyAgreement(with: epk)
        let okm = shared.hkdfDerivedSymmetricKey(
            using: SHA256.self,
            salt: saltData,
            sharedInfo: info,
            outputByteCount: 28
        )
        let plaintext: Data = try okm.withUnsafeBytes { raw in
            let aesKey = SymmetricKey(data: Data(raw[0..<16]))
            let nonce = try AES.GCM.Nonce(data: Data(raw[16..<28]))
            let ciphertext = ctData.prefix(ctData.count - 16)
            let tag = ctData.suffix(16)
            let sealed = try AES.GCM.SealedBox(nonce: nonce, ciphertext: ciphertext, tag: tag)
            return try AES.GCM.open(sealed, using: aesKey)
        }
        return try JSONDecoder().decode(DecryptedPushPayload.self, from: plaintext)
    }

    static func base64UrlEncode(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    static func base64UrlDecode(_ string: String) -> Data? {
        var b64 = string
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        let remainder = b64.count % 4
        if remainder > 0 { b64 += String(repeating: "=", count: 4 - remainder) }
        return Data(base64Encoded: b64)
    }
}
