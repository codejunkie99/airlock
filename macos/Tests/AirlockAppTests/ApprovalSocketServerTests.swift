import Darwin
import Foundation
import XCTest
@testable import AirlockApp

final class ApprovalSocketServerTests: XCTestCase {
    private var server: ApprovalSocketServer?
    private var socketPath = ""

    override func tearDown() {
        server?.stop()
        server = nil
        if !socketPath.isEmpty {
            unlink(socketPath)
        }
        super.tearDown()
    }

    // MARK: - The decision

    func testASettingsChangeFromTheAppsOwnEngineIsAllowedAtOnce() {
        XCTAssertEqual(
            ApprovalSocketServer.settingsChangeRoute(parentOfAsker: 4242, appPid: 4242),
            .allow
        )
    }

    func testASettingsChangeFromAnyOtherProcessIsAsked() {
        // An agent's engine, a terminal's, a script's: each has another process for a parent.
        XCTAssertEqual(
            ApprovalSocketServer.settingsChangeRoute(parentOfAsker: 4243, appPid: 4242),
            .ask
        )
        // An engine whose parent is gone is no longer anybody's child.
        XCTAssertEqual(ApprovalSocketServer.settingsChangeRoute(parentOfAsker: 1, appPid: 4242), .ask)
    }

    func testASettingsChangeFromAnUnidentifiedProcessIsDenied() {
        XCTAssertEqual(ApprovalSocketServer.settingsChangeRoute(parentOfAsker: nil, appPid: 4242), .deny)
    }

    func testARequestWithoutTheMarkIsAnOrdinaryRequest() throws {
        let legacy = Data(
            #"{"id":"r1","client":"cli","cmd":"airlock status","raw_cmd":"airlock status","cwd":"/tmp","project":"demo","risk_level":"critical","reasons":[],"suggested_pattern":"","timeout_ms":5000,"ts":1}"#.utf8
        )
        XCTAssertFalse(try JSONDecoder().decode(ApprovalRequest.self, from: legacy).changesSettings)
    }

    // MARK: - Over the socket

    private final class Asked: @unchecked Sendable {
        private let lock = NSLock()
        private var requests: [ApprovalRequest] = []

        func record(_ request: ApprovalRequest) {
            lock.lock()
            requests.append(request)
            lock.unlock()
        }

        var count: Int {
            lock.lock()
            defer { lock.unlock() }
            return requests.count
        }

        var last: ApprovalRequest? {
            lock.lock()
            defer { lock.unlock() }
            return requests.last
        }
    }

    private func startServer(appPid: pid_t, asked: Asked, answer: ApprovalDecision) throws {
        socketPath = FileManager.default.temporaryDirectory
            .appendingPathComponent("approval-tests-\(UUID().uuidString.prefix(6)).sock").path
        let server = ApprovalSocketServer(socketPath: socketPath, appPid: appPid) { request, reply in
            asked.record(request)
            reply(ApprovalResponse(decision: answer, pattern: nil, reason: "decided by the test"))
        }
        server.start()
        self.server = server
    }

    /// Sends `line` to the app as an engine would and returns its answer.
    private func ask(_ line: String) throws -> String {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        defer { close(fd) }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let path = Array(socketPath.utf8CString)
        try withUnsafeMutableBytes(of: &addr.sun_path) { buffer in
            guard path.count <= buffer.count else {
                throw NSError(domain: NSURLErrorDomain, code: NSURLErrorBadURL)
            }
            for (index, byte) in path.enumerated() {
                buffer[index] = UInt8(bitPattern: byte)
            }
        }
        let connected = withUnsafePointer(to: &addr) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { socketPointer in
                connect(fd, socketPointer, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }

        var timeout = timeval(tv_sec: 10, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))

        let payload = Array((line + "\n").utf8)
        let sent = payload.withUnsafeBytes { write(fd, $0.baseAddress, payload.count) }
        guard sent == payload.count else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }

        var data: [UInt8] = []
        var chunk = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = read(fd, &chunk, chunk.count)
            if count <= 0 { break }
            let part = chunk[0..<count]
            data.append(contentsOf: part)
            if part.contains(0x0A) { break }
        }
        return String(decoding: data, as: UTF8.self)
    }

    private func settingsChangeRequest(requiresTouchId: Bool) -> String {
        #"{"id":"r1","client":"cli","cmd":"airlock policy set --mode paused","raw_cmd":"airlock policy set --mode paused","cwd":"/tmp","project":"demo","risk_level":"critical","reasons":["Changes tokenmaxx's own protection settings"],"suggested_pattern":"","timeout_ms":5000,"ts":1,"requires_touch_id":\#(requiresTouchId),"changes_settings":true}"#
    }

    func testTheAppAnswersItsOwnEngineWithoutAsking() throws {
        // This process asks; its parent stands in for the app that started it.
        let asked = Asked()
        try startServer(appPid: getppid(), asked: asked, answer: .deny)

        let answer = try ask(settingsChangeRequest(requiresTouchId: false))

        XCTAssertTrue(answer.contains(#""decision":"allow_once""#), answer)
        XCTAssertEqual(asked.count, 0, "the owner is not asked about the app's own change")
    }

    func testASettingsChangeFromAnotherProcessIsAskedAndAnsweredWithTheOwnersDecision() throws {
        // The asker is a child of some other process, so it counts as nobody's own engine.
        let asked = Asked()
        try startServer(appPid: getpid(), asked: asked, answer: .deny)

        let answer = try ask(settingsChangeRequest(requiresTouchId: false))

        XCTAssertTrue(answer.contains(#""decision":"deny""#), answer)
        XCTAssertEqual(asked.count, 1)
        XCTAssertEqual(asked.last?.requiresTouchId, true, "approving asks for Touch ID or the password")
    }

    func testAnOrdinaryRequestFromTheAppsOwnEngineIsStillAsked() throws {
        let asked = Asked()
        try startServer(appPid: getppid(), asked: asked, answer: .allowOnce)

        let answer = try ask(settingsChangeRequest(requiresTouchId: false)
            .replacingOccurrences(of: #""changes_settings":true"#, with: #""changes_settings":false"#))

        XCTAssertTrue(answer.contains(#""decision":"allow_once""#), answer)
        XCTAssertEqual(asked.count, 1, "a request that is not a settings change keeps its prompt")
    }
}
