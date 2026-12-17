import Darwin
import Foundation

/// How the app answers a request to change its own protection settings.
enum SettingsChangeRoute: Equatable {
    /// The engine that asked was started by the app itself, as it is for every setting
    /// the owner changes in the app's window. There is nothing to ask.
    case allow
    /// The engine was started by anything else, such as a terminal, an agent, or a
    /// script. The owner decides in the regular prompt, approving with Touch ID where
    /// the Mac has it and with the login password otherwise.
    case ask
    /// The process that asked could not be identified, so it is refused.
    case deny
}

final class ApprovalSocketServer: @unchecked Sendable {
    let socketPath: String
    private var serverFd: Int32 = -1
    private var running = false
    /// An engine the app started has this process for its parent.
    private let appPid: pid_t
    private let handler: (ApprovalRequest, @escaping (ApprovalResponse) -> Void) -> Void

    init(
        socketPath: String? = nil,
        appPid: pid_t = ProcessInfo.processInfo.processIdentifier,
        handler: @escaping (ApprovalRequest, @escaping (ApprovalResponse) -> Void) -> Void
    ) {
        if let socketPath {
            self.socketPath = socketPath
        } else {
            let appSupport = FileManager.default
                .homeDirectoryForCurrentUser
                .appendingPathComponent("Library/Application Support/Airlock", isDirectory: true)
            self.socketPath = appSupport.appendingPathComponent("approval.sock").path
        }
        self.appPid = appPid
        self.handler = handler
    }

    /// Decides how to answer a request that changes tokenmaxx's settings, from the
    /// process that started the engine which asked. Only an engine the app itself
    /// started is answered without a question: the processes of a coding agent are never
    /// started by the app, so none of them can reach that answer, however the command
    /// that runs the engine is written.
    static func settingsChangeRoute(parentOfAsker: pid_t?, appPid: pid_t) -> SettingsChangeRoute {
        guard let parentOfAsker else { return .deny }
        return parentOfAsker == appPid ? .allow : .ask
    }

    /// The process at the other end of the local socket the app accepted.
    static func peerPid(on fd: Int32) -> pid_t? {
        var pid: pid_t = 0
        var size = socklen_t(MemoryLayout<pid_t>.size)
        let result = getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &size)
        return result == 0 && pid > 0 ? pid : nil
    }

    /// The process that started `pid`.
    static func parentPid(of pid: pid_t) -> pid_t? {
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size, info.pbi_ppid > 0 else {
            return nil
        }
        return pid_t(info.pbi_ppid)
    }

    func start() {
        guard !running else { return }
        let dir = URL(fileURLWithPath: socketPath).deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        unlink(socketPath)

        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = socketPath.utf8CString
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
        guard pathBytes.count <= maxLen else {
            close(fd)
            return
        }
        withUnsafeMutableBytes(of: &addr.sun_path) { rawBuf in
            for i in 0..<pathBytes.count {
                rawBuf[i] = UInt8(bitPattern: pathBytes[i])
            }
        }

        let bindRes = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bindRes == 0 else {
            close(fd)
            return
        }

        // Restrict socket strictly to current macOS user (0600)
        chmod(socketPath, mode_t(0o600))

        guard listen(fd, 16) == 0 else {
            close(fd)
            unlink(socketPath)
            return
        }

        self.serverFd = fd
        self.running = true

        Thread.detachNewThread { [weak self] in
            self?.acceptLoop()
        }
    }

    func stop() {
        running = false
        if serverFd >= 0 {
            close(serverFd)
            serverFd = -1
        }
        unlink(socketPath)
    }

    deinit {
        stop()
    }

    private func acceptLoop() {
        while running && serverFd >= 0 {
            let clientFd = accept(serverFd, nil, nil)
            if clientFd < 0 {
                if errno == EINTR { continue }
                break
            }
            Thread.detachNewThread { [weak self] in
                self?.handleClient(fd: clientFd)
            }
        }
    }

    private func writeResponse(_ response: ApprovalResponse, to fd: Int32) {
        guard let outData = try? JSONEncoder().encode(response) else { return }
        var lineData = outData
        lineData.append(0x0A)
        lineData.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var written = 0
            while written < lineData.count {
                let n = write(fd, base.advanced(by: written), lineData.count - written)
                if n <= 0 { break }
                written += n
            }
        }
    }

    private func handleClient(fd: Int32) {
        defer { close(fd) }

        var tv = timeval(tv_sec: 2, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))

        var buffer = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        while true {
            let n = read(fd, &chunk, chunk.count)
            if n <= 0 { break }
            buffer.append(contentsOf: chunk[0..<n])
            if buffer.contains(0x0A) || buffer.count > 128 * 1024 {
                break
            }
        }

        guard let line = String(data: buffer, encoding: .utf8)?
            .split(separator: "\n", maxSplits: 1)
            .first
            .map(String.init),
            !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
            let reqData = line.data(using: .utf8),
            var req = try? JSONDecoder().decode(ApprovalRequest.self, from: reqData)
        else {
            return
        }

        if req.changesSettings {
            let parentOfAsker = Self.peerPid(on: fd).flatMap { Self.parentPid(of: $0) }
            switch Self.settingsChangeRoute(parentOfAsker: parentOfAsker, appPid: appPid) {
            case .allow:
                writeResponse(
                    ApprovalResponse(decision: .allowOnce, pattern: nil, reason: "Started by tokenmaxx"),
                    to: fd
                )
                return
            case .deny:
                writeResponse(
                    ApprovalResponse(
                        decision: .deny,
                        pattern: nil,
                        reason: "The process that asked could not be identified"
                    ),
                    to: fd
                )
                return
            case .ask:
                // Approving asks for the owner's Touch ID or the login password on a Mac
                // without one, whatever the engine asked for.
                req.requiresTouchId = true
            }
        }

        let sem = DispatchSemaphore(value: 0)
        var capturedResponse = ApprovalResponse(
            decision: .deny,
            pattern: nil,
            reason: "Approval timed out"
        )
        let lock = NSLock()
        var replied = false

        handler(req) { response in
            lock.lock()
            if !replied {
                replied = true
                capturedResponse = response
                sem.signal()
            }
            lock.unlock()
        }

        let waitMs = max(5_000, min(req.timeoutMs, 120_000))
        _ = sem.wait(timeout: .now() + .milliseconds(Int(waitMs)))

        writeResponse(capturedResponse, to: fd)
    }
}
