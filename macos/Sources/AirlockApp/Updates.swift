import Foundation
import Sparkle

/// Sparkle updates. Without SUFeedURL and SUPublicEDKey in Info.plist (local and dev builds) no controller exists and nothing touches the network.
@MainActor final class Updates: NSObject, ObservableObject, SPUUpdaterDelegate {
    static let shared = Updates()

    private var controller: SPUStandardUpdaterController?
    @Published private(set) var pending: String?

    var isAvailable: Bool { controller != nil }

    static var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "0.0.0"
        guard let build = info?["CFBundleVersion"] as? String else { return short }
        return "\(short) (\(build))"
    }

    func start() {
        guard Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") is String,
              Bundle.main.object(forInfoDictionaryKey: "SUPublicEDKey") is String
        else { return }
        if controller == nil {
            // The first check fires as the updater starts. Install the license headers before that.
            let created = SPUStandardUpdaterController(startingUpdater: false, updaterDelegate: self, userDriverDelegate: nil)
            controller = created
            applyLicenseHeaders()
            created.startUpdater()
        } else {
            applyLicenseHeaders()
        }
        objectWillChange.send()
    }

    func refreshLicenseHeaders() {
        applyLicenseHeaders()
    }

    func check() {
        applyLicenseHeaders()
        controller?.checkForUpdates(nil)
    }

    /// What Sparkle sends with every update request. The hardware id is read from this
    /// Mac each time, never from the stored license record.
    static func licenseHeaders(key: String?, deviceId: String?, hardwareId: String?) -> [String: String] {
        var headers: [String: String] = [:]
        if let key, !key.isEmpty {
            headers["X-License-Key"] = key
        }
        if let deviceId, !deviceId.isEmpty {
            headers["X-Airlock-Device-Id"] = deviceId
        }
        if let hardwareId, !hardwareId.isEmpty {
            headers["X-Airlock-Hardware-Id"] = hardwareId
        }
        return headers
    }

    private func applyLicenseHeaders() {
        controller?.updater.httpHeaders = Self.licenseHeaders(
            key: LicenseStore.readKey(),
            deviceId: LicenseStore.readDeviceId(),
            hardwareId: HardwareId.current()
        )
    }

    nonisolated func feedURLString(for updater: SPUUpdater) -> String? {
        if let override = ProcessInfo.processInfo.environment["AIRLOCK_FEED_URL"], !override.isEmpty {
            return override
        }
        return nil
    }

    var checksAutomatically: Bool {
        get { controller?.updater.automaticallyChecksForUpdates ?? false }
        set {
            controller?.updater.automaticallyChecksForUpdates = newValue
            if !newValue { controller?.updater.automaticallyDownloadsUpdates = false }
            objectWillChange.send()
        }
    }

    var installsAutomatically: Bool {
        get { controller?.updater.automaticallyDownloadsUpdates ?? false }
        set {
            controller?.updater.automaticallyDownloadsUpdates = newValue
            objectWillChange.send()
        }
    }

    nonisolated func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
        let version = item.displayVersionString
        Task { @MainActor in self.pending = version }
    }

    nonisolated func updaterDidNotFindUpdate(_ updater: SPUUpdater) {
        Task { @MainActor in self.pending = nil }
    }
}
