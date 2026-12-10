import AppKit
import Darwin
import Foundation
import Network

/// Native macOS event-trigger monitor for Airlock's dynamic pricing engine:
/// 1. Kernel `kqueue` (`DispatchSourceFileSystemObject`) watches `~/Library/Application Support/Airlock`
///    for external or background updates to `pricing.json` and notifies SwiftUI immediately.
/// 2. `NSWorkspace.didWakeNotification` fires a conditional ETag sync check whenever the Mac wakes.
/// 3. `NWPathMonitor` fires a conditional ETag sync check whenever network connectivity recovers.
@MainActor
final class PricingEventMonitor {
    private let dataDirectory: URL
    private let pricingFileURL: URL
    private let onFileChanged: @MainActor () -> Void
    private let onSystemTrigger: @MainActor (_ trigger: String) -> Void

    private var dirFileDescriptor: Int32 = -1
    private var dirSource: DispatchSourceFileSystemObject?
    private var lastObservedMtime: Date?
    private var debounceTask: Task<Void, Never>?

    private var wakeObserver: NSObjectProtocol?
    private var pathMonitor: NWPathMonitor?
    private var wasOffline = false

    init(
        dataDirectory: URL,
        onFileChanged: @escaping @MainActor () -> Void,
        onSystemTrigger: @escaping @MainActor (_ trigger: String) -> Void
    ) {
        self.dataDirectory = dataDirectory
        self.pricingFileURL = dataDirectory.appendingPathComponent("pricing.json")
        self.onFileChanged = onFileChanged
        self.onSystemTrigger = onSystemTrigger
    }

    func start() {
        startFileWatcher()
        startWakeObserver()
        startNetworkMonitor()
    }

    func stop() {
        debounceTask?.cancel()
        debounceTask = nil

        if let source = dirSource {
            source.cancel()
            dirSource = nil
        }
        dirFileDescriptor = -1

        if let obs = wakeObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
            wakeObserver = nil
        }

        pathMonitor?.cancel()
        pathMonitor = nil
    }

    private func startFileWatcher() {
        try? FileManager.default.createDirectory(at: dataDirectory, withIntermediateDirectories: true)
        lastObservedMtime = currentPricingMtime()

        let fd = open(dataDirectory.path, O_EVTONLY)
        guard fd >= 0 else { return }
        dirFileDescriptor = fd

        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: fd,
            eventMask: [.write, .rename, .delete, .extend],
            queue: DispatchQueue.global(qos: .utility)
        )

        source.setEventHandler { [weak self] in
            Task { @MainActor [weak self] in
                self?.handleDirectoryEvent()
            }
        }

        source.setCancelHandler {
            close(fd)
        }

        dirSource = source
        source.resume()
    }

    private func handleDirectoryEvent() {
        let nextMtime = currentPricingMtime()
        guard nextMtime != lastObservedMtime else { return }
        lastObservedMtime = nextMtime

        debounceTask?.cancel()
        debounceTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(220))
            guard !Task.isCancelled, let self else { return }
            self.onFileChanged()
        }
    }

    private func currentPricingMtime() -> Date? {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: pricingFileURL.path) else {
            return nil
        }
        return attrs[.modificationDate] as? Date
    }

    private func startWakeObserver() {
        wakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.onSystemTrigger("mac_wake")
            }
        }
    }

    private func startNetworkMonitor() {
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let isOnline = path.status == .satisfied
            Task { @MainActor [weak self] in
                guard let self else { return }
                if !isOnline {
                    self.wasOffline = true
                } else if self.wasOffline {
                    self.wasOffline = false
                    self.onSystemTrigger("network_online")
                }
            }
        }
        pathMonitor = monitor
        monitor.start(queue: DispatchQueue.global(qos: .utility))
    }
}
