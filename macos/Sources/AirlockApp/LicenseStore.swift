import CryptoKit
import Darwin
import Foundation
import IOKit
import Security

struct LicenseRecord: Codable {
    var key: String
    var deviceId: String
    var activationId: String?
    var token: String?
    var signature: String?
    var validUntil: Int?
    /// The hardware id this license was activated with. Records written by older
    /// versions have none, which is why it is optional.
    var hardwareId: String?
    /// The server's signed statement that this grant belongs to one Mac's hardware, and its
    /// signature. The engine requires both, so a copied token file is refused on another Mac.
    var binding: String?
    var bindingSignature: String?

    /// False when the record was activated on different hardware, in other words
    /// copied from another Mac. Records written before hardware binding carry no
    /// hardware id and pass.
    var isFromThisMac: Bool {
        guard let hardwareId else { return true }
        guard let local = HardwareId.current() else { return true }
        return hardwareId == local
    }
}

/// Identifies this Mac to the license server. The value is SHA-256 of a fixed prefix
/// and the platform UUID, so nothing about the hardware itself leaves the Mac. It
/// survives reinstalls and updates and changes only with the logic board.
enum HardwareId {
    static let prefix = "tokenmaxx-device-v1:"

    static func current() -> String? {
        guard let uuid = platformUUID() else { return nil }
        return from(platformUUID: uuid)
    }

    static func from(platformUUID: String) -> String {
        LicenseStore.sha256Hex(prefix + platformUUID)
    }

    private static func platformUUID() -> String? {
        let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPlatformExpertDevice"))
        guard service != 0 else { return nil }
        defer { IOObjectRelease(service) }
        guard let property = IORegistryEntryCreateCFProperty(service, "IOPlatformUUID" as CFString, kCFAllocatorDefault, 0) else { return nil }
        let uuid = property.takeRetainedValue() as? String
        guard let uuid, !uuid.isEmpty else { return nil }
        return uuid
    }
}

enum LicenseStore {
    /// Override lets --render-previews and dev builds use a scratch item instead of prompting for the installed app's key.
    static let service = ProcessInfo.processInfo.environment["AIRLOCK_LICENSE_SERVICE"] ?? "com.airlock.mac.license"
    static let account = "license"
    static let apiBase = ProcessInfo.processInfo.environment["AIRLOCK_LICENSE_API"] ?? "https://api.tokenmaxx.pro"
    /// Ed25519 public key for license grace tokens. Matches LICENSE_TOKEN_PRIVATE_KEY on Railway.
    /// scripts/gen-keys.sh is for a future rotation only. Running it now would mismatch the secret already set.
    static let tokenPublicKey = "8ByZUC/I6bOW1tHdV1wdB/c5RGrKHGn2xt4Spf+39g0="
    /// The engine cannot read the Keychain, so the signed token is also left beside the
    /// global policy for it. The engine verifies it before it runs an agent's commands.
    static let engineTokenFileName = "license.token"

    static var engineTokenFileURL: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Airlock", isDirectory: true)
            .appendingPathComponent(engineTokenFileName)
    }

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
        // A record copied from another Mac may hold a valid token; it is not this Mac's license.
        guard record.isFromThisMac else { return false }
        guard verify(token: token, signature: signature) else { return false }
        let parts = token.split(separator: "\n", omittingEmptySubsequences: false)
        guard parts.count == 5, parts[0] == "v1", parts[4] == "granted" else { return false }
        guard parts[1] == Substring(record.deviceId) else { return false }
        guard parts[2] == Substring(sha256Hex(record.key)) else { return false }
        guard let until = TimeInterval(parts[3]) else { return false }
        return until > now.timeIntervalSince1970
    }

    static func save(_ record: LicenseRecord, engineTokenURL: URL = engineTokenFileURL) {
        guard let data = try? JSONEncoder().encode(record) else { return }
        keychainWrite(data)
        syncEngineToken(record, to: engineTokenURL)
    }

    static func clearKey() {
        removeEngineToken()
        let device = read()?.deviceId ?? UUID().uuidString
        save(LicenseRecord(key: "", deviceId: device, activationId: nil, token: nil, signature: nil, validUntil: nil))
    }

    /// Keeps the engine's token file in step with the Keychain record: the signed
    /// token while this Mac holds a license, and no file otherwise.
    static func syncEngineToken(_ record: LicenseRecord, to url: URL) {
        // A license that predates hardware binding has no binding yet. It gets one at the
        // next validation, and the engine does not run until then.
        guard !record.key.isEmpty,
              let token = record.token, let signature = record.signature,
              let binding = record.binding, let bindingSignature = record.bindingSignature,
              record.isFromThisMac else {
            try? FileManager.default.removeItem(at: url)
            return
        }
        writeEngineToken(
            token: token, signature: signature, deviceId: record.deviceId,
            binding: binding, bindingSignature: bindingSignature, to: url
        )
    }

    static func removeEngineToken() {
        try? FileManager.default.removeItem(at: engineTokenFileURL)
    }

    /// Writes the token with mode 0600 and swaps it in with a single rename, so the
    /// engine never reads a half-written file.
    private static func writeEngineToken(
        token: String, signature: String, deviceId: String, binding: String, bindingSignature: String, to url: URL
    ) {
        let payload: [String: String] = [
            "token": token, "signature": signature, "device_id": deviceId,
            "binding": binding, "binding_signature": bindingSignature,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return }
        let directory = url.deletingLastPathComponent()
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        } catch {
            return
        }
        let staging = directory.appendingPathComponent(".\(engineTokenFileName).\(UUID().uuidString)")
        // Creating the file with O_EXCL gives it exactly these permissions, whatever the umask.
        let descriptor = open(staging.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard descriptor >= 0 else { return }
        let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        do {
            try handle.write(contentsOf: data)
            try handle.close()
        } catch {
            try? FileManager.default.removeItem(at: staging)
            return
        }
        if rename(staging.path, url.path) != 0 {
            unlink(staging.path)
        }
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
