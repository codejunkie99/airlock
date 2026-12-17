import XCTest
@testable import AirlockApp

final class LicenseStoreTests: XCTestCase {
    private var directory: URL!

    override func setUpWithError() throws {
        // Each test gets its own folder, so none of them touches the real token file.
        directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("airlock-license-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: directory)
    }

    private var tokenFile: URL {
        directory.appendingPathComponent(LicenseStore.engineTokenFileName)
    }

    private func emptyRecord() -> LicenseRecord {
        LicenseRecord(key: "", deviceId: "dev-a", activationId: nil, token: nil, signature: nil, validUntil: nil)
    }

    private func grantedRecord(hardwareId: String?) -> LicenseRecord {
        LicenseRecord(
            key: "TMX-TEST-KEY",
            deviceId: "dev-a",
            activationId: "act-1",
            token: "v1\ndev-a\n0\n1900000000\ngranted",
            signature: "AA==",
            validUntil: 1900000000,
            hardwareId: hardwareId,
            binding: "v1\ndev-a\n\(hardwareId ?? "")\n1900000000\nhardware",
            bindingSignature: "BQ=="
        )
    }

    /// A license activated before hardware binding: no binding yet, so nothing for the engine.
    private func legacyRecord() -> LicenseRecord {
        var record = grantedRecord(hardwareId: nil)
        record.binding = nil
        record.bindingSignature = nil
        return record
    }

    private func permissions(of url: URL) throws -> Int {
        let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
        return try XCTUnwrap(attributes[.posixPermissions] as? NSNumber).intValue
    }

    func testHardwareIdIsTheSHA256OfThePrefixAndThePlatformUUID() {
        // sha256("tokenmaxx-device-v1:A1B2C3D4-E5F6-7890-ABCD-EF1234567890"), computed outside the app.
        XCTAssertEqual(
            HardwareId.from(platformUUID: "A1B2C3D4-E5F6-7890-ABCD-EF1234567890"),
            "65d16b70304b5ea9d0c555cef876b09d1e8f59212b6704a703425fa0f8efd2b3"
        )
    }

    func testHardwareIdOfThisMacIsStableLowercaseHex() throws {
        let first = try XCTUnwrap(HardwareId.current())
        XCTAssertEqual(first, HardwareId.current())
        XCTAssertNotNil(first.range(of: "^[a-f0-9]{64}$", options: .regularExpression))
    }

    func testRecordsWrittenByOlderVersionsDecodeWithoutAHardwareId() throws {
        let older = #"{"key":"TMX-TEST-KEY","deviceId":"dev-a","activationId":"act-1","token":null,"signature":null,"validUntil":null}"#
        let record = try JSONDecoder().decode(LicenseRecord.self, from: Data(older.utf8))
        XCTAssertNil(record.hardwareId)
        XCTAssertEqual(record.key, "TMX-TEST-KEY")
        XCTAssertTrue(record.isFromThisMac)

        let current = try JSONDecoder().decode(LicenseRecord.self, from: JSONEncoder().encode(grantedRecord(hardwareId: "a")))
        XCTAssertEqual(current.hardwareId, "a")
    }

    func testEngineTokenFileSitsBesideTheGlobalPolicy() {
        let folder = LicenseStore.engineTokenFileURL.deletingLastPathComponent()
        XCTAssertEqual(LicenseStore.engineTokenFileURL.lastPathComponent, "license.token")
        XCTAssertEqual(folder.lastPathComponent, "Airlock")
        XCTAssertEqual(folder.deletingLastPathComponent().lastPathComponent, "Application Support")
    }

    func testAGrantedLicenseIsWrittenForTheEngineAsPrivateJSON() throws {
        LicenseStore.syncEngineToken(grantedRecord(hardwareId: HardwareId.current()), to: tokenFile)
        XCTAssertEqual(try permissions(of: tokenFile), 0o600)

        let payload = try JSONSerialization.jsonObject(with: Data(contentsOf: tokenFile)) as? [String: String]
        // The license key itself is never written to disk for the engine.
        XCTAssertEqual(payload?.keys.sorted(), ["binding", "binding_signature", "device_id", "signature", "token"])
        XCTAssertEqual(payload?["device_id"], "dev-a")
        XCTAssertEqual(payload?["signature"], "AA==")
        // The engine checks the binding against this Mac, so it has to be in the file.
        XCTAssertEqual(payload?["binding"], grantedRecord(hardwareId: HardwareId.current()).binding)
        XCTAssertEqual(payload?["binding_signature"], "BQ==")
    }

    func testALicenseWithoutABindingIsNotHandedToTheEngine() throws {
        try Data("stale".utf8).write(to: tokenFile)

        LicenseStore.syncEngineToken(legacyRecord(), to: tokenFile)

        XCTAssertFalse(FileManager.default.fileExists(atPath: tokenFile.path))
    }

    func testRenewingTheEngineTokenReplacesItWholeAndPrivate() throws {
        try Data("stale".utf8).write(to: tokenFile)
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: tokenFile.path)

        LicenseStore.syncEngineToken(grantedRecord(hardwareId: nil), to: tokenFile)

        XCTAssertEqual(try permissions(of: tokenFile), 0o600)
        let payload = try JSONSerialization.jsonObject(with: Data(contentsOf: tokenFile)) as? [String: String]
        XCTAssertEqual(payload?["device_id"], "dev-a")
        // The temporary file is renamed into place, never left behind.
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path), [LicenseStore.engineTokenFileName])
    }

    func testAClearedLicenseRemovesTheEngineToken() throws {
        LicenseStore.syncEngineToken(grantedRecord(hardwareId: nil), to: tokenFile)
        XCTAssertTrue(FileManager.default.fileExists(atPath: tokenFile.path))

        LicenseStore.syncEngineToken(emptyRecord(), to: tokenFile)

        XCTAssertFalse(FileManager.default.fileExists(atPath: tokenFile.path))
    }

    func testALicenseCopiedFromAnotherMacIsNotThisMacsLicense() throws {
        let elsewhere = String(repeating: "f", count: 64)
        XCTAssertNotEqual(HardwareId.current(), elsewhere)

        let copied = grantedRecord(hardwareId: elsewhere)
        XCTAssertFalse(copied.isFromThisMac)
        // It is not handed to the engine, even if it holds a token.
        LicenseStore.syncEngineToken(copied, to: tokenFile)
        XCTAssertFalse(FileManager.default.fileExists(atPath: tokenFile.path))

        XCTAssertTrue(grantedRecord(hardwareId: HardwareId.current()).isFromThisMac)
    }

    @MainActor
    func testLicenseRequestsCarryTheHardwareId() {
        XCTAssertEqual(
            LicenseModel.requestBody(key: "TMX-TEST-KEY", deviceId: "dev-a", activationId: nil, hardwareId: "a"),
            ["key": "TMX-TEST-KEY", "device_id": "dev-a", "activation_id": "", "hardware_id": "a"]
        )
    }
}
