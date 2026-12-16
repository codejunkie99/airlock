import XCTest
@testable import AirlockApp

final class UpdatesTests: XCTestCase {
    @MainActor
    func testBuildWithoutFeedUpdatesManually() {
        Updates.shared.start()
        XCTAssertFalse(Updates.shared.isAvailable)
        XCTAssertFalse(Updates.shared.checksAutomatically)
    }
}
