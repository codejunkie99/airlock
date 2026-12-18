import AppKit
import Foundation
import ServiceManagement

enum AppAppearance: String, CaseIterable, Identifiable, Sendable {
    case system
    case light
    case dark

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .system: return "System"
        case .light: return "Light"
        case .dark: return "Dark"
        }
    }

    var nsAppearance: NSAppearance? {
        switch self {
        case .system: return nil
        case .light: return NSAppearance(named: .aqua)
        case .dark: return NSAppearance(named: .darkAqua)
        }
    }
}

enum HudPosition: String, CaseIterable, Identifiable, Sendable {
    case topRight
    case topLeft
    case topCenter
    case bottomRight

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .topRight: return "Top Right"
        case .topLeft: return "Top Left"
        case .topCenter: return "Top Center"
        case .bottomRight: return "Bottom Right"
        }
    }
}

enum ApprovalAlertSound: String, CaseIterable, Identifiable, Sendable {
    case tink = "Tink"
    case glass = "Glass"
    case ping = "Ping"
    case pop = "Pop"
    case hero = "Hero"
    case submarine = "Submarine"

    var id: String { rawValue }

    var displayName: String { rawValue }

    var soundName: NSSound.Name {
        NSSound.Name(rawValue)
    }
}

enum PollIntervalOption: Int, CaseIterable, Identifiable, Sendable {
    case fast = 2
    case balanced = 4
    case battery = 10

    var id: Int { rawValue }

    var displayName: String {
        switch self {
        case .fast: return "2s"
        case .balanced: return "4s"
        case .battery: return "10s"
        }
    }
}

enum LaunchAtLoginStatus: Equatable, Sendable {
    case enabled
    case disabled
    case requiresApproval
    case unavailable(String)

    var isOn: Bool {
        switch self {
        case .enabled, .requiresApproval:
            return true
        case .disabled, .unavailable:
            return false
        }
    }

    var badgeLabel: String? {
        switch self {
        case .enabled: return "Active"
        case .disabled: return nil
        case .requiresApproval: return "Needs approval"
        case .unavailable: return "App bundle required"
        }
    }

    var badgeTone: SoftTone {
        switch self {
        case .enabled: return .success
        case .disabled: return .neutral
        case .requiresApproval: return .warning
        case .unavailable: return .neutral
        }
    }

    static func current() -> LaunchAtLoginStatus {
        guard Bundle.main.bundleURL.pathExtension == "app" else {
            return .unavailable("Run from tokenmaxx.app to register a macOS login item.")
        }
        switch SMAppService.mainApp.status {
        case .enabled:
            return .enabled
        case .requiresApproval:
            return .requiresApproval
        case .notRegistered:
            return .disabled
        case .notFound:
            return .unavailable("Move tokenmaxx.app to Applications to enable launch at login.")
        @unknown default:
            return .disabled
        }
    }
}

enum SettingsSection: String, CaseIterable, Identifiable, Sendable {
    case general = "General"
    case hud = "HUD & Alerts"
    case protection = "Protection"
    case license = "License"
    case system = "CLI & Data"

    var id: String { rawValue }
}

struct PricingModelOption: Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let shortName: String
    let rateLabel: String
    let icon: DropdownLeadingIcon

    /// All Tools, then the agents in the Agents tab's order. All Tools prices each agent at its
    /// own rate and adds them up, so it has no single rate to show.
    static let allToolsRateLabel = "mixed"

    static let all: [PricingModelOption] = [
        PricingModelOption(
            id: "all-tools",
            name: "All Tools",
            shortName: "All Tools",
            rateLabel: allToolsRateLabel,
            icon: .systemImage("square.grid.2x2")
        ),
        PricingModelOption(
            id: "antigravity",
            name: "Antigravity",
            shortName: "Antigravity",
            rateLabel: "$2.25/M",
            icon: .brandLogo("antigravity")
        ),
        PricingModelOption(
            id: "claude-code",
            name: "Claude Code",
            shortName: "Claude Code",
            rateLabel: "$3.00/M",
            icon: .brandLogo("claude-code")
        ),
        PricingModelOption(
            id: "claude-desktop",
            name: "Claude Desktop",
            shortName: "Claude",
            rateLabel: "$3.00/M",
            icon: .brandLogo("claude-desktop")
        ),
        PricingModelOption(
            id: "cursor",
            name: "Cursor",
            shortName: "Cursor",
            rateLabel: "$2.50/M",
            icon: .brandLogo("cursor")
        ),
        PricingModelOption(
            id: "codex",
            name: "Codex",
            shortName: "Codex",
            rateLabel: "$2.00/M",
            icon: .brandLogo("codex")
        ),
        PricingModelOption(
            id: "opencode",
            name: "OpenCode",
            shortName: "OpenCode",
            rateLabel: "$2.45/M",
            icon: .brandLogo("opencode")
        )
    ]

    static func icon(for toolId: String) -> DropdownLeadingIcon {
        switch toolId {
        case "all-tools":
            return .systemImage("square.grid.2x2")
        default:
            return .brandLogo(toolId)
        }
    }

    /// Merges live rates from `pricing.json` (`PricingCatalogSummary.tools`) into the picker options.
    static func resolvedOptions(from liveTools: [ToolPricingEntry]) -> [PricingModelOption] {
        guard !liveTools.isEmpty else { return all }
        return liveTools.map { entry in
            PricingModelOption(
                id: entry.id,
                name: entry.name,
                shortName: entry.shortName,
                rateLabel: entry.id == "all-tools" ? allToolsRateLabel : entry.rateLabel,
                icon: icon(for: entry.id)
            )
        }
    }

    static func resolve(_ presetId: String, liveTools: [ToolPricingEntry] = []) -> PricingModelOption {
        let catalog = resolvedOptions(from: liveTools)
        let key = presetId.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let direct = catalog.first(where: { $0.id == key }) {
            return direct
        }
        // Backward-compatible mapping for older saved policy.json presets
        switch key {
        case "claude-sonnet", "sonnet", "claude-opus", "opus":
            return catalog.first(where: { $0.id == "claude-code" }) ?? catalog[0]
        case "gpt-5", "gpt5", "gpt-4o":
            return catalog.first(where: { $0.id == "codex" }) ?? catalog[0]
        case "gemini-pro", "gemini":
            return catalog.first(where: { $0.id == "antigravity" }) ?? catalog[0]
        default:
            return catalog[0]
        }
    }
}

struct AppPreferences: Equatable, Sendable {
    var appearance: AppAppearance
    var openWindowOnLaunch: Bool
    var showMenuBarMetric: Bool
    var pollInterval: PollIntervalOption
    var approvalSoundEnabled: Bool
    var approvalSound: ApprovalAlertSound
    var hudPosition: HudPosition
    var installWithRules: Bool
    var installHooks: Bool
    var hasCompletedOnboarding: Bool

    static let defaults = AppPreferences(
        appearance: .light,
        openWindowOnLaunch: true,
        showMenuBarMetric: false,
        pollInterval: .balanced,
        approvalSoundEnabled: true,
        approvalSound: .tink,
        hudPosition: .topRight,
        installWithRules: true,
        installHooks: true,
        hasCompletedOnboarding: false
    )

    private enum Keys {
        // New key so installs that saved the old System/Dark default start on Light once.
        static let appearance = "airlock.pref.theme"
        static let openWindowOnLaunch = "airlock.pref.openWindowOnLaunch"
        static let showMenuBarMetric = "airlock.pref.showMenuBarMetric"
        static let pollInterval = "airlock.pref.pollInterval"
        static let approvalSoundEnabled = "airlock.pref.approvalSoundEnabled"
        static let approvalSound = "airlock.pref.approvalSound"
        static let hudPosition = "airlock.pref.hudPosition"
        static let installWithRules = "airlock.pref.installWithRules"
        static let installHooks = "airlock.pref.installHooks"
        static let hasCompletedOnboarding = "airlock.pref.hasCompletedOnboarding"
    }

    static func load(from store: UserDefaults = .standard) -> AppPreferences {
        var prefs = AppPreferences.defaults

        if let raw = store.string(forKey: Keys.appearance),
           let parsed = AppAppearance(rawValue: raw) {
            prefs.appearance = parsed
        }
        if store.object(forKey: Keys.openWindowOnLaunch) != nil {
            prefs.openWindowOnLaunch = store.bool(forKey: Keys.openWindowOnLaunch)
        }
        if store.object(forKey: Keys.showMenuBarMetric) != nil {
            prefs.showMenuBarMetric = store.bool(forKey: Keys.showMenuBarMetric)
        }
        if store.object(forKey: Keys.pollInterval) != nil,
           let parsed = PollIntervalOption(rawValue: store.integer(forKey: Keys.pollInterval)) {
            prefs.pollInterval = parsed
        }
        if store.object(forKey: Keys.approvalSoundEnabled) != nil {
            prefs.approvalSoundEnabled = store.bool(forKey: Keys.approvalSoundEnabled)
        }
        if let raw = store.string(forKey: Keys.approvalSound),
           let parsed = ApprovalAlertSound(rawValue: raw) {
            prefs.approvalSound = parsed
        }
        if let raw = store.string(forKey: Keys.hudPosition),
           let parsed = HudPosition(rawValue: raw) {
            prefs.hudPosition = parsed
        }
        if store.object(forKey: Keys.installWithRules) != nil {
            prefs.installWithRules = store.bool(forKey: Keys.installWithRules)
        }
        if store.object(forKey: Keys.installHooks) != nil {
            prefs.installHooks = store.bool(forKey: Keys.installHooks)
        }
        if store.object(forKey: Keys.hasCompletedOnboarding) != nil {
            prefs.hasCompletedOnboarding = store.bool(forKey: Keys.hasCompletedOnboarding)
        }
        return prefs
    }

    func save(to store: UserDefaults = .standard) {
        store.set(appearance.rawValue, forKey: Keys.appearance)
        store.set(openWindowOnLaunch, forKey: Keys.openWindowOnLaunch)
        store.set(showMenuBarMetric, forKey: Keys.showMenuBarMetric)
        store.set(pollInterval.rawValue, forKey: Keys.pollInterval)
        store.set(approvalSoundEnabled, forKey: Keys.approvalSoundEnabled)
        store.set(approvalSound.rawValue, forKey: Keys.approvalSound)
        store.set(hudPosition.rawValue, forKey: Keys.hudPosition)
        store.set(installWithRules, forKey: Keys.installWithRules)
        store.set(installHooks, forKey: Keys.installHooks)
        store.set(hasCompletedOnboarding, forKey: Keys.hasCompletedOnboarding)
    }
}
