import XCTest
@testable import AirlockApp

final class CommandCenterPhaseTests: XCTestCase {
    func testLockedAppStaysOnActivationWhileOnboardingIsStillPending() {
        XCTAssertEqual(
            CommandCenterPhase(servicesEnabled: true, unlocked: false, showOnboarding: true),
            .activation
        )
    }

    func testUnlockShowsOnboardingWhenSetupHasNotBeenCompleted() {
        XCTAssertEqual(
            CommandCenterPhase(servicesEnabled: true, unlocked: true, showOnboarding: true),
            .onboarding
        )
    }

    func testUnlockShowsTheAppAfterOnboardingWasCompleted() {
        XCTAssertEqual(
            CommandCenterPhase(servicesEnabled: true, unlocked: true, showOnboarding: false),
            .app
        )
    }

    func testPreviewRenderingSkipsTheLicenseGate() {
        XCTAssertEqual(
            CommandCenterPhase(servicesEnabled: false, unlocked: false, showOnboarding: false),
            .app
        )
        XCTAssertEqual(
            CommandCenterPhase(servicesEnabled: false, unlocked: false, showOnboarding: true),
            .onboarding
        )
    }
}
