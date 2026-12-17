import Foundation
import XCTest
@testable import AirlockApp

@MainActor
final class AddedWorkspacesTests: XCTestCase {
    func testAddedFoldersShowWithoutLiveSessionsAndCanBeRemoved() {
        let state = AppState(startServices: false)
        XCTAssertTrue(state.projects.isEmpty)

        state.addWorkspaces([URL(fileURLWithPath: "/tmp/My App"), URL(fileURLWithPath: "/tmp/My App/")])
        XCTAssertEqual(state.addedWorkspaces, ["/tmp/My App"])
        XCTAssertEqual(state.projects.map(\.project), ["My_App"])
        XCTAssertTrue(state.isAddedWorkspace("My_App"))

        state.connectedWorkspaces = ConnectedWorkspaces(names: ["live-repo"])
        XCTAssertEqual(Set(state.projects.map(\.project)), ["My_App", "live-repo"])

        state.removeWorkspace("My_App")
        XCTAssertEqual(state.projects.map(\.project), ["live-repo"])
        XCTAssertFalse(state.isAddedWorkspace("live-repo"))
    }
}
