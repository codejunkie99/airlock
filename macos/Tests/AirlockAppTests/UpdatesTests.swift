import XCTest
@testable import AirlockApp

final class UpdatesTests: XCTestCase {
    @MainActor
    func testBuildWithoutFeedUpdatesManually() {
        Updates.shared.start()
        XCTAssertFalse(Updates.shared.isAvailable)
        XCTAssertFalse(Updates.shared.checksAutomatically)
    }

    @MainActor
    func testUpdateRequestsIdentifyTheLicenseAndTheMac() {
        XCTAssertEqual(
            Updates.licenseHeaders(key: "TMX-TEST-KEY", deviceId: "dev-a", hardwareId: "a"),
            ["X-License-Key": "TMX-TEST-KEY", "X-Airlock-Device-Id": "dev-a", "X-Airlock-Hardware-Id": "a"]
        )
        // Nothing is invented for a Mac that has no license yet.
        XCTAssertEqual(Updates.licenseHeaders(key: nil, deviceId: nil, hardwareId: nil), [:])
        XCTAssertEqual(Updates.licenseHeaders(key: "", deviceId: "", hardwareId: ""), [:])
    }
}
