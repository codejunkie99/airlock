import CryptoKit
import Foundation
import Security

struct LicenseRecord: Codable {
    var key: String
    var deviceId: String
    var activationId: String?
    var token: String?
    var signature: String?
    var validUntil: Int?
}

enum LicenseStore {
    /// Override lets --render-previews and dev builds use a scratch item instead of prompting for the installed app's key.
    static let service = ProcessInfo.processInfo.environment["AIRLOCK_LICENSE_SERVICE"] ?? "com.airlock.mac.license"
    static let account = "license"
    static let apiBase = ProcessInfo.processInfo.environment["AIRLOCK_LICENSE_API"] ?? "https://api.tokenmaxx.pro"
    /// Ed25519 public key for license grace tokens. Matches LICENSE_TOKEN_PRIVATE_KEY on Railway.
    /// scripts/gen-keys.sh is for a future rotation only. Running it now would mismatch the secret already set.
    static let tokenPublicKey = "8ByZUC/I6bOW1tHdV1wdB/c5RGrKHGn2xt4Spf+39g0="

    static func read() -> LicenseRecord? {
        guard let data = keychainRead(), let record = try? JSONDecoder().decode(LicenseRecord.self, from: data) else { return nil }
        return record
    }

    static func readKey() -> String? { read()?.key }
    static func readDeviceId() -> String? {
        if let id = read()?.deviceId, !id.isEmpty { return id }
        return nil
    }

    static func deviceId() -> String {
        if let existing = read()?.deviceId, !existing.isEmpty { return existing }
        let created = UUID().uuidString
        var record = read() ?? LicenseRecord(key: "", deviceId: created, activationId: nil, token: nil, signature: nil, validUntil: nil)
        record.deviceId = created
        save(record)
        return created
    }

    static func isUnlocked(now: Date = Date()) -> Bool {
        guard let record = read(), !record.key.isEmpty, let token = record.token, let signature = record.signature else { return false }
        guard verify(token: token, signature: signature) else { return false }
        let parts = token.split(separator: "\n", omittingEmptySubsequences: false)
        guard parts.count == 5, parts[0] == "v1", parts[4] == "granted" else { return false }
        guard parts[1] == Substring(record.deviceId) else { return false }
        guard parts[2] == Substring(sha256Hex(record.key)) else { return false }
        guard let until = TimeInterval(parts[3]) else { return false }
        return until > now.timeIntervalSince1970
    }

    static func save(_ record: LicenseRecord) {
        guard let data = try? JSONEncoder().encode(record) else { return }
        keychainWrite(data)
    }

    static func clearKey() {
        let device = read()?.deviceId ?? UUID().uuidString
        save(LicenseRecord(key: "", deviceId: device, activationId: nil, token: nil, signature: nil, validUntil: nil))
    }

    static func expiry(in token: String) -> TimeInterval? {
        let parts = token.split(separator: "\n", omittingEmptySubsequences: false)
        guard parts.count == 5, parts[0] == "v1", parts[4] == "granted" else { return nil }
        return TimeInterval(parts[3])
    }

    static func sha256Hex(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    static func verify(token: String, signature: String) -> Bool {
        guard let pub = Data(base64Encoded: tokenPublicKey),
              let sig = Data(base64Encoded: signature),
              let key = try? Curve25519.Signing.PublicKey(rawRepresentation: pub) else { return false }
        return key.isValidSignature(sig, for: Data(token.utf8))
    }

    private static func keychainRead() -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else { return nil }
        return data
    }

    private static func keychainWrite(_ data: Data) {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account
        ]
        SecItemDelete(query as CFDictionary)
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(add as CFDictionary, nil)
    }
}
