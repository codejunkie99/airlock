import AppKit
import SwiftUI

// MARK: - Dynamic Appearance Color Helpers

private extension NSColor {
    static func dynamic(light: NSColor, dark: NSColor) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
        }
    }

    static func srgbHex(_ hex: UInt32, alpha: CGFloat = 1.0) -> NSColor {
        let r = CGFloat((hex >> 16) & 0xFF) / 255.0
        let g = CGFloat((hex >> 8) & 0xFF) / 255.0
        let b = CGFloat(hex & 0xFF) / 255.0
        return NSColor(srgbRed: r, green: g, blue: b, alpha: alpha)
    }

    static func srgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> NSColor {
        NSColor(srgbRed: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
    }
}

extension Color {
    static func dynamic(light: NSColor, dark: NSColor) -> Color {
        Color(nsColor: .dynamic(light: light, dark: dark))
    }

    static func dynamicHex(
        light: UInt32,
        lightAlpha: CGFloat = 1.0,
        dark: UInt32,
        darkAlpha: CGFloat = 1.0
    ) -> Color {
        .dynamic(
            light: .srgbHex(light, alpha: lightAlpha),
            dark: .srgbHex(dark, alpha: darkAlpha)
        )
    }
}

// MARK: - Soft-Tone Semantic Palette (6 AffectUI Tones)

/// AffectUI's 6 restrained semantic palettes for borderless soft-tone badges,
/// status dots, and vivid categorical chart ticks across Light and Dark modes.
enum SoftTone: String, CaseIterable, Hashable, Sendable {
    case neutral
    case info
    case success
    case warning
    case danger
    case purple

    /// Soft pill background fill (`-soft`).
    var fill: Color {
        switch self {
        case .neutral:
            return .dynamic(
                light: .srgb(0, 0, 0, 0.065),
                dark: .srgb(255, 255, 255, 0.095)
            )
        case .info:
            return .dynamic(
                light: .srgb(1, 144, 254, 0.10),
                dark: .srgb(79, 176, 254, 0.14)
            )
        case .success:
            return .dynamic(
                light: .srgb(95, 200, 138, 0.14),
                dark: .srgb(125, 207, 159, 0.14)
            )
        case .warning:
            return .dynamic(
                light: .srgb(242, 138, 46, 0.12),
                dark: .srgb(242, 161, 92, 0.14)
            )
        case .danger:
            return .dynamic(
                light: .srgb(240, 68, 56, 0.10),
                dark: .srgb(255, 107, 95, 0.14)
            )
        case .purple:
            return .dynamicHex(light: 0xF4EBFD, dark: 0x2A1C3D)
        }
    }

    /// Legible badge text ink.
    var ink: Color {
        switch self {
        case .neutral:
            return .dynamicHex(light: 0x616161, dark: 0xA1A1A6)
        case .info:
            return .dynamicHex(light: 0x0070D6, dark: 0x4FB0FE)
        case .success:
            return .dynamicHex(light: 0x1E8A4F, dark: 0x7DCF9F)
        case .warning:
            return .dynamicHex(light: 0xB25E00, dark: 0xFFB35C)
        case .danger:
            return .dynamicHex(light: 0xC4320A, dark: 0xFF8A7A)
        case .purple:
            return .dynamicHex(light: 0x8A35D6, dark: 0xC9A2F5)
        }
    }

    /// Leading indicator dot color.
    var dot: Color {
        switch self {
        case .neutral:
            return .dynamicHex(light: 0xA3A3A3, dark: 0x6B6B72)
        case .info:
            return .dynamicHex(light: 0x0190FE, dark: 0x4FB0FE)
        case .success:
            return .dynamicHex(light: 0x1E8A4F, dark: 0x7DCF9F)
        case .warning:
            return .dynamicHex(light: 0xF28A2E, dark: 0xFFB35C)
        case .danger:
            return .dynamicHex(light: 0xF04438, dark: 0xFF6B5F)
        case .purple:
            return .dynamicHex(light: 0xA651F0, dark: 0xC9A2F5)
        }
    }

    /// Vivid accent strictly for chart ticks, sparkline markers, and active pixel marks.
    var vivid: Color {
        switch self {
        case .neutral:
            return .dynamic(
                light: .srgb(0, 0, 0, 0.14),
                dark: .srgb(255, 255, 255, 0.20)
            )
        case .info:
            return .dynamicHex(light: 0x0190FE, dark: 0x2F9BFF)
        case .success:
            return .dynamicHex(light: 0x5FC88A, dark: 0x7DCF9F)
        case .warning:
            return .dynamicHex(light: 0xF28A2E, dark: 0xF2A15C)
        case .danger:
            return .dynamicHex(light: 0xF04438, dark: 0xFF6B5F)
        case .purple:
            return .dynamicHex(light: 0xA651F0, dark: 0xB98AF0)
        }
    }
}

// MARK: - AffectUI Pure-Neutral Dual Light/Dark Design Tokens

/// AffectUI-calibrated native macOS design system.
/// Pure neutrals with zero blue-slate tint, dynamic Light + Dark appearance,
/// tray-framed card elevation, monochrome inverted primary actions, and semantic soft tones.
enum AirlockTheme {
    // MARK: Surfaces & Chrome
    static let windowBg = Color.dynamicHex(light: 0xF5F5F5, dark: 0x0C0C0D)
    static let sidebarBg = Color.dynamicHex(light: 0xFCFCFC, dark: 0x121213)
    static let trayBg = Color.dynamicHex(light: 0xF0F0F0, dark: 0x141416)
    static let traySubtle = Color.dynamic(
        light: .srgb(0, 0, 0, 0.03),
        dark: .srgb(255, 255, 255, 0.04)
    )
    static let surface = Color.dynamicHex(light: 0xFFFFFF, dark: 0x1C1C1E)
    static let overlay = Color.dynamicHex(light: 0xFFFFFF, dark: 0x1F1F22)
    static let recessedBg = Color.dynamicHex(light: 0xFAFAFA, dark: 0x1F1F21)
    static let rowStripe = Color.dynamicHex(light: 0xF9F9F9, dark: 0x202022)
    static let hoverBg = Color.dynamic(
        light: .srgb(0, 0, 0, 0.05),
        dark: .srgb(255, 255, 255, 0.07)
    )

    // MARK: Borders & Hairlines
    static let border = Color.dynamic(
        light: .srgb(0, 0, 0, 0.08),
        dark: .srgb(255, 255, 255, 0.14)
    )
    static let borderSubtle = Color.dynamic(
        light: .srgb(0, 0, 0, 0.055),
        dark: .srgb(255, 255, 255, 0.08)
    )
    static let borderStrong = Color.dynamic(
        light: .srgb(0, 0, 0, 0.13),
        dark: .srgb(255, 255, 255, 0.20)
    )
    static let cardStroke = Color.dynamic(
        light: .srgb(10, 10, 10, 0.055),
        dark: .srgb(255, 255, 255, 0.10)
    )
    static let panelStroke = Color.dynamicHex(light: 0xECECEC, dark: 0x222224)

    // MARK: Typography Ink
    static let ink = Color.dynamicHex(light: 0x171717, dark: 0xEDEDED)
    static let muted = Color.dynamicHex(light: 0x737373, dark: 0x8F8F92)
    static let placeholder = Color.dynamicHex(light: 0xB5B5B5, dark: 0x5C5C63)

    // MARK: Monochrome Inverted Primary Action & Keycaps
    static let primary = Color.dynamicHex(light: 0x171717, dark: 0xEDEDED)
    static let primaryHover = Color.dynamicHex(light: 0x2E2E2E, dark: 0xFFFFFF)
    static let onPrimary = Color.dynamicHex(light: 0xFFFFFF, dark: 0x161618)

    static let primaryBevelTop = Color.dynamicHex(light: 0x323137, dark: 0xF4F4F5)
    static let primaryBevelBottom = Color.dynamicHex(light: 0x201E25, dark: 0xE4E4E7)
    static let primaryEdgeTop = Color.dynamicHex(light: 0x4B4951, dark: 0xFFFFFF)
    static let primaryEdgeBottom = Color.dynamicHex(light: 0x18171B, dark: 0xD4D4D8)
    static let primaryRing = Color.dynamic(
        light: .srgbHex(0x0D0D0D, alpha: 1.0),
        dark: .srgb(0, 0, 0, 0.60)
    )

    static let primaryKbdBg = Color.dynamic(
        light: .srgb(255, 255, 255, 0.14),
        dark: .srgb(0, 0, 0, 0.08)
    )
    static let primaryKbdFg = Color.dynamic(
        light: .srgb(255, 255, 255, 0.72),
        dark: .srgb(25, 25, 27, 0.60)
    )
    static let quietKbdBg = Color.dynamic(
        light: .srgb(0, 0, 0, 0.055),
        dark: .srgb(255, 255, 255, 0.07)
    )

    static let focusRing = Color.dynamic(
        light: .srgb(0, 96, 226, 0.70),
        dark: .srgb(77, 141, 255, 0.80)
    )

    // MARK: Shadows & Chart Tracks
    static let cardShadow = Color.dynamic(
        light: .srgb(0, 0, 0, 0.05),
        dark: .srgb(0, 0, 0, 0.40)
    )
    static let overlayShadow = Color.dynamic(
        light: .srgb(0, 0, 0, 0.14),
        dark: .srgb(0, 0, 0, 0.60)
    )
    static let overlayTightShadow = Color.dynamic(
        light: .srgb(0, 0, 0, 0.06),
        dark: .srgb(0, 0, 0, 0.35)
    )
    static let tickEmpty = Color.dynamic(
        light: .srgb(0, 0, 0, 0.06),
        dark: .srgb(255, 255, 255, 0.08)
    )

    // MARK: Extra Categorical Chart Accents
    static let chartBlue = SoftTone.info.vivid
    static let chartPurple = SoftTone.purple.vivid
    static let chartAmber = Color.dynamicHex(light: 0xE8B000, dark: 0xE6C24D)
    static let chartPink = Color.dynamicHex(light: 0xEE3E9E, dark: 0xF45CAE)
    static let chartTeal = Color.dynamicHex(light: 0x13B3A0, dark: 0x4FC3B4)
    static let chartCyan = Color.dynamicHex(light: 0x14B3F0, dark: 0x5CC6EE)
    static let chartGreen = SoftTone.success.vivid
    static let chartDanger = SoftTone.danger.vivid

    // MARK: Backward-Compatible Surface & Semantic Aliases
    static let groupBg = surface
    static let groupHover = hoverBg
    static let controlBg = trayBg
    static let codeBg = recessedBg
    static let borderFocused = borderStrong

    static let textPrimary = ink
    static let textSecondary = muted
    static let textTertiary = placeholder

    static let accent = SoftTone.success.dot
    static let info = SoftTone.info.dot
    static let warning = SoftTone.warning.dot
    static let danger = SoftTone.danger.dot
    static let neutral = SoftTone.neutral.dot
    static let purple = SoftTone.purple.dot

    static let emerald = accent
    static let cyan = info
    static let amber = warning
    static let crimson = danger
    static let slate = muted

    // MARK: Semantic Mappers
    static func tone(for mode: ProtectionMode) -> SoftTone {
        switch mode {
        case .active: return .success
        case .readOnly: return .info
        case .strict: return .warning
        case .paused: return .neutral
        }
    }

    static func tone(forRisk risk: String) -> SoftTone {
        switch risk.lowercased() {
        case "critical", "high": return .danger
        case "medium", "mutating": return .warning
        case "low": return .neutral
        default: return .neutral
        }
    }

    static func tone(forAction action: String) -> SoftTone {
        switch action.lowercased() {
        case "blocked", "denied", "read_only_blocked": return .danger
        case "redacted": return .warning
        case "approved": return .success
        default: return .info
        }
    }

    static func color(for mode: ProtectionMode) -> Color {
        tone(for: mode).dot
    }

    static func color(forRisk risk: String) -> Color {
        tone(forRisk: risk).dot
    }

    static func color(forAction action: String) -> Color {
        tone(forAction: action).dot
    }

    static func shortHomePath(_ path: String) -> String {
        let home = NSHomeDirectory()
        if path.hasPrefix(home) {
            return "~" + path.dropFirst(home.count)
        }
        return path
    }

    // MARK: Preview Detection
    /// True during offscreen `--render-previews` snapshot rendering so staggered
    /// entrance animations and continuous loops settle immediately at full visibility.
    static let isStaticPreview: Bool = ProcessInfo.processInfo.arguments.contains("--render-previews")

    // MARK: Motion Aliases
    static let snappySpring = AirlockMotion.snappySpring
    static let pressEase = AirlockMotion.press
}

// MARK: - AffectUI Motion Curves

enum AirlockMotion {
    /// AffectUI standard strong ease-out (`cubic-bezier(0.23, 1, 0.32, 1)`).
    static func standard(duration: Double = 0.22) -> Animation {
        .timingCurve(0.23, 1.0, 0.32, 1.0, duration: duration)
    }

    /// AffectUI glide/layout ease (`cubic-bezier(0.32, 0.72, 0.24, 1)`).
    static func glide(duration: Double = 0.32) -> Animation {
        .timingCurve(0.32, 0.72, 0.24, 1.0, duration: duration)
    }

    /// Subtle spring pop strictly for checkmarks and tiny selections, never layout moves.
    static func pop(duration: Double = 0.24) -> Animation {
        .spring(duration: duration, bounce: 0.18)
    }

    /// Crisp hover highlight response (100ms ease-out).
    static let hover: Animation = .easeOut(duration: 0.10)
    /// Instant tactile press feedback (120ms ease-out).
    static let press: Animation = standard(duration: 0.12)
    /// Quick fades and tooltips (160ms).
    static let quick: Animation = standard(duration: 0.16)
    /// Critically damped interruptible spring for segmented pill glides and row moves (260ms).
    static let calm: Animation = .spring(duration: 0.26, bounce: 0.0)
    /// Critically damped Approval HUD resolved height morph (340ms).
    static let morph: Animation = .spring(duration: 0.34, bounce: 0.0)
    /// Critically damped interruptible UI spring (Apple WWDC / Emil Kowalski).
    static let snappySpring: Animation = .spring(duration: 0.28, bounce: 0.0)
    /// Reduced-motion non-vestibular opacity fade.
    static let reducedFade: Animation = .easeOut(duration: 0.14)

    static func resolve(_ animation: Animation, reduceMotion: Bool) -> Animation {
        reduceMotion ? reducedFade : animation
    }
}

// MARK: - Adaptive Layout Width Environment

private struct AirlockContentWidthKey: EnvironmentKey {
    static let defaultValue: CGFloat = 760
}

extension EnvironmentValues {
    var airlockContentWidth: CGFloat {
        get { self[AirlockContentWidthKey.self] }
        set { self[AirlockContentWidthKey.self] = newValue }
    }
}

// MARK: - Compact Count, Plural & Safe Timestamp Formatting

enum AirlockFormat {
    private static let numberFormatterKey = "airlock.format.groupedInt"
    private static let shortDateFormatterKey = "airlock.format.shortMonthDay"

    /// Formats counts compactly (`0-999` raw, `1K-999K` as `1.2K`/`999K`, `1M+` as `1.2M`, `1B+` as `1.2B`).
    static func compactCount(_ value: UInt64) -> String {
        if value < 1_000 {
            return "\(value)"
        }
        if value < 999_500 {
            return formatScaled(Double(value) / 1_000.0, suffix: "K")
        }
        if value < 999_500_000 {
            return formatScaled(max(1.0, Double(value) / 1_000_000.0), suffix: "M")
        }
        return formatScaled(max(1.0, Double(value) / 1_000_000_000.0), suffix: "B")
    }

    /// Locale-aware integer formatting with thousands separators via a thread-cached `NumberFormatter`.
    static func groupedInt(_ value: UInt64) -> String {
        cachedNumberFormatter().string(from: NSNumber(value: value)) ?? "\(value)"
    }

    /// Formats `count` with singular/plural noun (e.g. `"1 agent"`, `"3 saved rules"`).
    static func plural(_ count: Int, singular: String, plural: String? = nil) -> String {
        let word = count == 1 ? singular : (plural ?? "\(singular)s")
        let formatted = count >= 0 ? groupedInt(UInt64(count)) : "\(count)"
        return "\(formatted) \(word)"
    }

    /// Formats `count` with singular/plural noun (e.g. `"1 event"`, `"1,200 events"`).
    static func plural(_ count: UInt64, singular: String, plural: String? = nil) -> String {
        let word = count == 1 ? singular : (plural ?? "\(singular)s")
        return "\(groupedInt(count)) \(word)"
    }

    /// Safe relative timestamp: epoch/pre-1971 -> `"-"`, future/<5s -> `"just now"`,
    /// `<=7d` -> `"12s ago"`/`"4m ago"`/`"3h ago"`/`"2d ago"`, `>7d` -> short localized date (e.g. `"May 14"`).
    static func safeRelativeTime(_ date: Date, now: Date = Date()) -> String {
        let epoch = date.timeIntervalSince1970
        guard epoch.isFinite, epoch >= 31_536_000 else {
            return "-"
        }
        let delta = now.timeIntervalSince(date)
        guard delta.isFinite else {
            return "-"
        }
        if delta < 5 {
            return "just now"
        }
        if delta > 7 * 86_400 {
            return cachedShortDateFormatter().string(from: date)
        }
        let secs = Int(delta)
        if secs < 60 { return "\(secs)s ago" }
        if secs < 3_600 { return "\(secs / 60)m ago" }
        if secs < 86_400 { return "\(secs / 3_600)h ago" }
        return "\(secs / 86_400)d ago"
    }

    private static func formatScaled(_ scaled: Double, suffix: String) -> String {
        if scaled >= 100.0 {
            return "\(String(format: "%.0f", scaled))\(suffix)"
        }
        let rounded = (scaled * 10.0).rounded() / 10.0
        if rounded >= 100.0 {
            return "\(String(format: "%.0f", rounded))\(suffix)"
        }
        if rounded.truncatingRemainder(dividingBy: 1.0) == 0 {
            return "\(String(format: "%.0f", rounded))\(suffix)"
        }
        return "\(String(format: "%.1f", rounded))\(suffix)"
    }

    private static func cachedNumberFormatter() -> NumberFormatter {
        let dict = Thread.current.threadDictionary
        if let existing = dict[numberFormatterKey] as? NumberFormatter {
            return existing
        }
        let formatter = NumberFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.numberStyle = .decimal
        formatter.usesGroupingSeparator = true
        dict[numberFormatterKey] = formatter
        return formatter
    }

    private static func cachedShortDateFormatter() -> DateFormatter {
        let dict = Thread.current.threadDictionary
        if let existing = dict[shortDateFormatterKey] as? DateFormatter {
            return existing
        }
        let formatter = DateFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.setLocalizedDateFormatFromTemplate("MMM d")
        dict[shortDateFormatterKey] = formatter
        return formatter
    }
}

// MARK: - AffectUI Editorial Typography Helpers

/// Optical macOS typography scale matching AffectUI's negative headline tracking
/// and tabular numerals across every metric, badge, and timestamp.
enum AirlockType: Sendable {
    /// 24pt semibold, -0.5pt tracking.
    case pageTitle
    /// 20pt semibold, -0.2pt tracking, tabular numerals.
    case heroMetric
    /// 15pt semibold, -0.15pt tracking.
    case panelTitle
    /// 14pt medium, -0.15pt tracking.
    case cardTitle
    /// 13pt regular, -0.08pt tracking.
    case body
    /// 13pt medium, -0.08pt tracking.
    case bodyMedium
    /// 12pt regular, muted ink.
    case detail
    /// 11pt medium, tabular numerals.
    case badge
    /// 11pt medium, tabular numerals.
    case keycap
    /// 12pt SF Mono regular.
    case mono
    /// 11pt SF Mono regular.
    case monoSmall

    var font: Font {
        switch self {
        case .pageTitle:
            return .system(size: 24, weight: .semibold, design: .default)
        case .heroMetric:
            return .system(size: 20, weight: .semibold, design: .default)
        case .panelTitle:
            return .system(size: 15, weight: .semibold, design: .default)
        case .cardTitle:
            return .system(size: 14, weight: .medium, design: .default)
        case .body:
            return .system(size: 13, weight: .regular, design: .default)
        case .bodyMedium:
            return .system(size: 13, weight: .medium, design: .default)
        case .detail:
            return .system(size: 12, weight: .regular, design: .default)
        case .badge, .keycap:
            return .system(size: 11, weight: .medium, design: .default)
        case .mono:
            return .system(size: 12, weight: .regular, design: .monospaced)
        case .monoSmall:
            return .system(size: 11, weight: .regular, design: .monospaced)
        }
    }

    var tracking: CGFloat {
        switch self {
        case .pageTitle: return -0.5
        case .heroMetric: return -0.2
        case .panelTitle, .cardTitle: return -0.15
        case .body, .bodyMedium: return -0.08
        case .detail, .badge, .keycap, .mono, .monoSmall: return 0
        }
    }

    var usesMonospacedDigit: Bool {
        switch self {
        case .heroMetric, .badge, .keycap, .mono, .monoSmall:
            return true
        case .pageTitle, .panelTitle, .cardTitle, .body, .bodyMedium, .detail:
            return false
        }
    }

    var defaultInk: Color {
        switch self {
        case .detail:
            return AirlockTheme.muted
        default:
            return AirlockTheme.ink
        }
    }
}

private struct AirlockTypeModifier: ViewModifier {
    let style: AirlockType
    let color: Color?

    func body(content: Content) -> some View {
        Group {
            if style.usesMonospacedDigit {
                content
                    .font(style.font)
                    .tracking(style.tracking)
                    .monospacedDigit()
            } else {
                content
                    .font(style.font)
                    .tracking(style.tracking)
            }
        }
        .foregroundStyle(color ?? style.defaultInk)
    }
}

extension View {
    /// Applies AffectUI font size, weight, optical negative tracking, tabular digits, and ink color.
    func airlockType(_ style: AirlockType, color: Color? = nil) -> some View {
        modifier(AirlockTypeModifier(style: style, color: color))
    }
}

// MARK: - Core Primitive 1: TrayCard (Signature AffectUI Tray-Framed Elevation)

/// AffectUI's signature 4pt outer tray (`trayBg`, `innerRadius + 4pt`, 0.5pt hairline)
/// wrapping a crisp elevated `surface` card (`innerRadius`, 0.5pt `cardStroke`, micro-shadow),
/// with optional tray-mounted header and footer slots.
struct TrayCard<Header: View, Content: View, Footer: View>: View {
    private let innerRadius: CGFloat
    private let contentPadding: CGFloat
    private let hasHeader: Bool
    private let hasFooter: Bool
    private let header: Header
    private let content: Content
    private let footer: Footer

    init(
        innerRadius: CGFloat = 10,
        contentPadding: CGFloat = 0,
        @ViewBuilder header: () -> Header,
        @ViewBuilder content: () -> Content,
        @ViewBuilder footer: () -> Footer
    ) {
        self.innerRadius = innerRadius
        self.contentPadding = contentPadding
        self.hasHeader = true
        self.hasFooter = true
        self.header = header()
        self.content = content()
        self.footer = footer()
    }

    var body: some View {
        let outerRadius = innerRadius + 4
        let innerShape = RoundedRectangle(cornerRadius: innerRadius, style: .continuous)
        let outerShape = RoundedRectangle(cornerRadius: outerRadius, style: .continuous)

        VStack(alignment: .leading, spacing: 0) {
            if hasHeader {
                header
            }

            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .padding(contentPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                innerShape
                    .fill(AirlockTheme.surface)
                    .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
            )
            .clipShape(innerShape)
            .overlay(
                innerShape
                    .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
            )

            if hasFooter {
                footer
            }
        }
        .padding(4)
        .background(
            outerShape
                .fill(AirlockTheme.trayBg)
        )
        .overlay(
            outerShape
                .strokeBorder(AirlockTheme.borderSubtle, lineWidth: 0.5)
        )
    }
}

extension TrayCard where Header == EmptyView, Footer == EmptyView {
    init(
        innerRadius: CGFloat = 10,
        contentPadding: CGFloat = 0,
        @ViewBuilder content: () -> Content
    ) {
        self.innerRadius = innerRadius
        self.contentPadding = contentPadding
        self.hasHeader = false
        self.hasFooter = false
        self.header = EmptyView()
        self.content = content()
        self.footer = EmptyView()
    }
}

extension TrayCard where Footer == EmptyView {
    init(
        innerRadius: CGFloat = 10,
        contentPadding: CGFloat = 0,
        @ViewBuilder header: () -> Header,
        @ViewBuilder content: () -> Content
    ) {
        self.innerRadius = innerRadius
        self.contentPadding = contentPadding
        self.hasHeader = true
        self.hasFooter = false
        self.header = header()
        self.content = content()
        self.footer = EmptyView()
    }
}

extension TrayCard where Header == EmptyView {
    init(
        innerRadius: CGFloat = 10,
        contentPadding: CGFloat = 0,
        @ViewBuilder content: () -> Content,
        @ViewBuilder footer: () -> Footer
    ) {
        self.innerRadius = innerRadius
        self.contentPadding = contentPadding
        self.hasHeader = false
        self.hasFooter = true
        self.header = EmptyView()
        self.content = content()
        self.footer = footer()
    }
}

// MARK: - Core Primitive 2: SoftBadge

/// Borderless AffectUI capsule pill (`20pt` sm / `22pt` md), sentence case only,
/// asymmetric leading padding when a dot or icon is shown, optional live expanding halo,
/// and circular tabular count variant (`99+` cap).
struct SoftBadge: View {
    enum Size: Sendable {
        case sm
        case md

        var height: CGFloat { self == .sm ? 20 : 22 }
        var fontSize: CGFloat { self == .sm ? 11 : 12 }
        var leadingWithDot: CGFloat { self == .sm ? 6 : 7 }
        var standardHorizontal: CGFloat { self == .sm ? 8 : 9 }
    }

    let text: String
    let tone: SoftTone
    var size: Size = .sm
    var leadingDot: Bool = false
    var livePulse: Bool = false
    var count: Int? = nil
    var bordered: Bool = false

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var haloExpanded = false

    init(
        text: String = "",
        tone: SoftTone = .neutral,
        size: Size = .sm,
        leadingDot: Bool = false,
        livePulse: Bool = false,
        count: Int? = nil,
        bordered: Bool = false
    ) {
        self.text = text
        self.tone = tone
        self.size = size
        self.leadingDot = leadingDot
        self.livePulse = livePulse
        self.count = count
        self.bordered = bordered
    }

    init(
        _ text: String,
        tone: SoftTone = .neutral,
        size: Size = .sm,
        leadingDot: Bool = false,
        livePulse: Bool = false,
        bordered: Bool = false
    ) {
        self.text = text
        self.tone = tone
        self.size = size
        self.leadingDot = leadingDot
        self.livePulse = livePulse
        self.count = nil
        self.bordered = bordered
    }

    private var showsDot: Bool {
        count == nil && (leadingDot || livePulse)
    }

    private var isUrgentTone: Bool {
        tone == .warning || tone == .danger
    }

    private var shouldAnimateHalo: Bool {
        livePulse && isUrgentTone && !reduceMotion && !AirlockTheme.isStaticPreview
    }

    private var displayLabel: String {
        if let count {
            return count > 99 ? "99+" : "\(max(0, count))"
        }
        return text
    }

    var body: some View {
        let dotBox: CGFloat = livePulse ? 11 : 8
        HStack(spacing: 5) {
            if showsDot {
                ZStack {
                    if shouldAnimateHalo {
                        Circle()
                            .fill(tone.dot)
                            .frame(width: 6, height: 6)
                            .scaleEffect(haloExpanded ? 1.85 : 1.0)
                            .opacity(haloExpanded ? 0.0 : 0.48)
                            .onAppear {
                                haloExpanded = false
                                withAnimation(
                                    AirlockMotion.standard(duration: 1.8)
                                        .repeatForever(autoreverses: false)
                                ) {
                                    haloExpanded = true
                                }
                            }
                            .onDisappear {
                                haloExpanded = false
                            }
                    } else if livePulse {
                        Circle()
                            .fill(tone.dot.opacity(0.20))
                            .frame(width: 10, height: 10)
                    }

                    Circle()
                        .fill(tone.dot)
                        .frame(width: 6, height: 6)
                }
                .frame(width: dotBox, height: dotBox)
                .onChange(of: livePulse) { _, isLive in
                    if !isLive {
                        haloExpanded = false
                    }
                }
            }

            Text(displayLabel)
                .font(.system(size: size.fontSize, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(tone.ink)
                .lineLimit(1)
        }
        .padding(.leading, count != nil ? 5 : (showsDot ? size.leadingWithDot : size.standardHorizontal))
        .padding(.trailing, count != nil ? 5 : size.standardHorizontal)
        .frame(minWidth: count != nil ? size.height : nil, minHeight: size.height, maxHeight: size.height)
        .background(
            Capsule(style: .continuous)
                .fill(tone.fill)
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(bordered ? AirlockTheme.border : Color.clear, lineWidth: 0.5)
        )
    }
}

// MARK: - Core Primitive 3: Keycap

/// Crisp `11pt` tabular keyboard shortcut cap (`Esc`, `⌘↵`, `⌘A`) styled for
/// both monochrome primary buttons (`onPrimary: true`) and quiet surfaces.
struct Keycap: View {
    let label: String
    var onPrimary: Bool = false

    init(_ label: String, onPrimary: Bool = false) {
        self.label = label
        self.onPrimary = onPrimary
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        Text(label)
            .font(.system(size: 11, weight: .medium))
            .monospacedDigit()
            .foregroundStyle(onPrimary ? AirlockTheme.primaryKbdFg : AirlockTheme.muted)
            .padding(.horizontal, 5)
            .frame(minWidth: 20, minHeight: 20, maxHeight: 20)
            .background(
                shape.fill(onPrimary ? AirlockTheme.primaryKbdBg : AirlockTheme.quietKbdBg)
            )
            .overlay(
                shape.strokeBorder(
                    onPrimary ? Color.clear : AirlockTheme.borderSubtle,
                    lineWidth: 0.5
                )
            )
    }
}

// MARK: - Core Primitive 4: Monochrome Beveled Primary & Quiet Secondary Buttons

/// Tactile press-scale button style for custom clickable rows, pills, and icon buttons.
struct TactilePressButtonStyle: ButtonStyle {
    let scale: CGFloat

    init(scale: CGFloat = 0.97) {
        self.scale = scale
    }

    func makeBody(configuration: Configuration) -> some View {
        TactilePressButtonBody(configuration: configuration, scale: scale)
    }
}

private struct TactilePressButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let scale: CGFloat

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1.0)
            .opacity(configuration.isPressed && reduceMotion ? 0.78 : 1.0)
            .animation(
                AirlockMotion.resolve(AirlockMotion.press, reduceMotion: reduceMotion),
                value: configuration.isPressed
            )
    }
}

/// AffectUI monochrome inverted primary button with subtle bevel highlight and 0.97 press response.
struct BeveledPrimaryButtonStyle: ButtonStyle {
    var controlHeight: CGFloat = 28
    var cornerRadius: CGFloat = 7
    var fullWidth: Bool = false
    var leadingPadding: CGFloat? = nil
    var trailingPadding: CGFloat? = nil

    func makeBody(configuration: Configuration) -> some View {
        BeveledPrimaryButtonBody(
            configuration: configuration,
            controlHeight: controlHeight,
            cornerRadius: cornerRadius,
            fullWidth: fullWidth,
            leadingPadding: leadingPadding,
            trailingPadding: trailingPadding
        )
    }
}

private struct BeveledPrimaryButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let controlHeight: CGFloat
    let cornerRadius: CGFloat
    let fullWidth: Bool
    let leadingPadding: CGFloat?
    let trailingPadding: CGFloat?

    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isHovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)

        configuration.label
            .font(.system(size: 13, weight: .medium))
            .tracking(-0.08)
            .foregroundStyle(AirlockTheme.onPrimary)
            .padding(.leading, leadingPadding ?? 12)
            .padding(.trailing, trailingPadding ?? 12)
            .frame(minHeight: controlHeight)
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .background(
                ZStack {
                    shape.fill(
                        LinearGradient(
                            colors: [AirlockTheme.primaryBevelTop, AirlockTheme.primaryBevelBottom],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                    if isHovered && isEnabled {
                        shape.fill(AirlockTheme.onPrimary.opacity(0.06))
                    }
                    if configuration.isPressed {
                        shape.fill(Color.black.opacity(0.10))
                    }
                }
            )
            .overlay(
                shape.strokeBorder(
                    LinearGradient(
                        colors: [AirlockTheme.primaryEdgeTop, AirlockTheme.primaryEdgeBottom],
                        startPoint: .top,
                        endPoint: .bottom
                    ),
                    lineWidth: 0.75
                )
                .padding(0.5)
            )
            .overlay(
                shape.strokeBorder(AirlockTheme.primaryRing, lineWidth: 0.5)
            )
            .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
            .opacity(isEnabled ? 1.0 : 0.45)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1.0)
            .animation(
                AirlockMotion.resolve(AirlockMotion.press, reduceMotion: reduceMotion),
                value: configuration.isPressed
            )
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: isHovered)
            .contentShape(shape)
            .onHover { isHovered = $0 }
    }
}

/// AffectUI quiet secondary (and optional ghost or soft-destructive) button style.
struct QuietSecondaryButtonStyle: ButtonStyle {
    var destructive: Bool = false
    var ghost: Bool = false
    var controlHeight: CGFloat = 28
    var cornerRadius: CGFloat = 7
    var fullWidth: Bool = false
    var leadingPadding: CGFloat? = nil
    var trailingPadding: CGFloat? = nil
    var iconOnly: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        QuietSecondaryButtonBody(
            configuration: configuration,
            destructive: destructive,
            ghost: ghost,
            controlHeight: controlHeight,
            cornerRadius: cornerRadius,
            fullWidth: fullWidth,
            leadingPadding: leadingPadding,
            trailingPadding: trailingPadding,
            iconOnly: iconOnly
        )
    }
}

private struct QuietSecondaryButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let destructive: Bool
    let ghost: Bool
    let controlHeight: CGFloat
    let cornerRadius: CGFloat
    let fullWidth: Bool
    let leadingPadding: CGFloat?
    let trailingPadding: CGFloat?
    let iconOnly: Bool

    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isHovered = false

    private var fillColor: Color {
        if destructive {
            if configuration.isPressed { return SoftTone.danger.vivid.opacity(0.22) }
            if isHovered { return SoftTone.danger.vivid.opacity(0.16) }
            return ghost ? .clear : SoftTone.danger.fill
        }
        if configuration.isPressed { return AirlockTheme.hoverBg }
        if isHovered { return ghost ? AirlockTheme.hoverBg : AirlockTheme.recessedBg }
        return ghost ? .clear : AirlockTheme.surface
    }

    private var strokeColor: Color {
        if destructive {
            return ghost && !isHovered ? .clear : SoftTone.danger.vivid.opacity(isHovered ? 0.34 : 0.22)
        }
        if ghost {
            return isHovered ? AirlockTheme.borderSubtle : .clear
        }
        return isHovered ? AirlockTheme.borderStrong : AirlockTheme.border
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let defaultHorizontal: CGFloat = ghost ? 9 : 11

        configuration.label
            .font(.system(size: 13, weight: .medium))
            .tracking(-0.08)
            .foregroundStyle(destructive ? SoftTone.danger.ink : AirlockTheme.ink)
            .padding(.leading, iconOnly ? 0 : (leadingPadding ?? defaultHorizontal))
            .padding(.trailing, iconOnly ? 0 : (trailingPadding ?? defaultHorizontal))
            .frame(
                width: iconOnly ? controlHeight : nil,
                height: iconOnly ? controlHeight : nil
            )
            .frame(minHeight: iconOnly ? nil : controlHeight)
            .frame(maxWidth: (!iconOnly && fullWidth) ? .infinity : nil)
            .background(shape.fill(fillColor))
            .overlay(shape.strokeBorder(strokeColor, lineWidth: 0.5))
            .shadow(color: ghost || destructive ? .clear : AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
            .opacity(isEnabled ? 1.0 : 0.45)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1.0)
            .animation(
                AirlockMotion.resolve(AirlockMotion.press, reduceMotion: reduceMotion),
                value: configuration.isPressed
            )
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: isHovered)
            .contentShape(shape)
            .onHover { isHovered = $0 }
    }
}

// MARK: - Core Primitive 5: PixelAgentMark (3x3 Mirrored Pixel Matrix)

/// AffectUI's deterministic horizontally mirrored 3x3 pixel agent mark.
/// Replaces cliché sparkles/atoms/robots with a crisp static hairline tile.
struct PixelAgentMark: View {
    let agentId: String
    let active: Bool
    let size: CGFloat

    init(agentId: String, active: Bool, size: CGFloat = 28) {
        self.agentId = agentId
        self.active = active
        self.size = size
    }

    private var pattern: [Bool] {
        Self.bitmask(for: agentId)
    }

    private var accentColor: Color {
        Self.categoryColor(for: agentId)
    }

    var body: some View {
        let scale = size / 28.0
        let cell = 3.0 * scale
        let gap = 1.5 * scale
        let cellRadius = max(0.75, 1.0 * scale)
        let tileRadius = max(6.0, size * 0.25)
        let tileShape = RoundedRectangle(cornerRadius: tileRadius, style: .continuous)

        ZStack {
            tileShape
                .fill(AirlockTheme.surface)
                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)

            Canvas { context, canvasSize in
                let gridSide = (cell * 3.0) + (gap * 2.0)
                let originX = (canvasSize.width - gridSide) * 0.5
                let originY = (canvasSize.height - gridSide) * 0.5
                let litFill = active ? accentColor : AirlockTheme.muted.opacity(0.55)

                for idx in 0..<9 {
                    let row = idx / 3
                    let col = idx % 3
                    let x = originX + CGFloat(col) * (cell + gap)
                    let y = originY + CGFloat(row) * (cell + gap)
                    let rect = CGRect(x: x, y: y, width: cell, height: cell)
                    let path = Path(roundedRect: rect, cornerRadius: cellRadius)

                    if pattern[idx] {
                        context.fill(path, with: .color(litFill))
                    } else {
                        context.fill(path, with: .color(AirlockTheme.borderSubtle.opacity(0.65)))
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .overlay(
            tileShape.strokeBorder(
                active ? AirlockTheme.borderStrong : AirlockTheme.border,
                lineWidth: 0.5
            )
        )
    }

    /// Returns a deterministic horizontally mirrored 3x3 mask with at least 5 lit cells.
    private static func bitmask(for agentId: String) -> [Bool] {
        switch agentId.lowercased() {
        case "claude-code", "claude code":
            return [
                false, true, false,
                true,  true, true,
                true,  false, true
            ] // 6 lit
        case "claude-desktop", "claude desktop":
            return [
                true,  false, true,
                true,  true,  true,
                false, true,  false
            ] // 6 lit
        case "cursor":
            return [
                true,  true,  true,
                false, true,  false,
                true,  false, true
            ] // 6 lit
        case "antigravity":
            return [
                false, true,  false,
                true,  false, true,
                true,  true,  true
            ] // 6 lit
        case "codex", "codex cli":
            return [
                true,  false, true,
                false, true,  false,
                true,  false, true
            ] // 5 lit
        case "windsurf":
            return [
                true,  true,  true,
                true,  true,  true,
                false, true,  false
            ] // 7 lit
        default:
            let hash = fnv1a64(agentId.lowercased())
            var grid = Array(repeating: false, count: 9)
            for row in 0..<3 {
                let left = ((hash >> (row * 2)) & 1) == 1
                let mid = ((hash >> (row * 2 + 1)) & 1) == 1
                grid[row * 3] = left
                grid[row * 3 + 1] = mid
                grid[row * 3 + 2] = left
            }
            // Guarantee >= 5 lit cells while preserving horizontal symmetry.
            let priorityPairs: [[Int]] = [[4], [1], [3, 5], [7], [0, 2], [6, 8]]
            var lit = grid.filter { $0 }.count
            for group in priorityPairs where lit < 5 {
                for idx in group where !grid[idx] {
                    grid[idx] = true
                    lit += 1
                }
            }
            return grid
        }
    }

    private static func categoryColor(for agentId: String) -> Color {
        switch agentId.lowercased() {
        case "claude-code", "claude code", "claude-desktop", "claude desktop":
            return SoftTone.warning.vivid
        case "cursor":
            return SoftTone.info.vivid
        case "antigravity":
            return SoftTone.purple.vivid
        case "codex", "codex cli":
            return AirlockTheme.chartTeal
        case "windsurf":
            return AirlockTheme.chartCyan
        default:
            let palette: [Color] = [
                SoftTone.purple.vivid,
                SoftTone.info.vivid,
                AirlockTheme.chartTeal,
                SoftTone.warning.vivid,
                AirlockTheme.chartPink
            ]
            let idx = Int(fnv1a64(agentId.lowercased()) % UInt64(palette.count))
            return palette[idx]
        }
    }

    private static func fnv1a64(_ string: String) -> UInt64 {
        var hash: UInt64 = 14_695_981_039_346_656_037
        for byte in string.utf8 {
            hash ^= UInt64(byte)
            hash &*= 1_099_511_628_211
        }
        return hash
    }
}

// MARK: - Core Primitive 6: SixtyTickSplitCard (AffectUI AgentTimeSplit)

/// A single categorical slice rendered inside `SixtyTickSplitCard`.
struct TickSlice: Identifiable, Hashable, Sendable {
    let id: String
    let label: String
    let value: Double
    let formattedValue: String
    let color: Color

    init(
        id: String? = nil,
        label: String,
        value: Double,
        formattedValue: String,
        color: Color
    ) {
        self.id = id ?? label
        self.label = label
        self.value = value
        self.formattedValue = formattedValue
        self.color = color
    }
}

/// AffectUI's 60-tick horizontal split strip inside a tray-framed card, featuring
/// flicker-free continuous hover isolation dimming (0.22 non-matching ticks / 0.40 columns)
/// and equal leading-bar stat columns.
struct SixtyTickSplitCard: View {
    let title: String
    let totalLabel: String
    let slices: [TickSlice]
    let iconName: String
    let openLabel: String
    let isLive: Bool
    let onOpenDetail: (() -> Void)?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.airlockContentWidth) private var contentWidth
    @State private var hoveredSliceId: String?

    private static let totalTicks = 60

    init(
        title: String = "Context & Firewall Split",
        totalLabel: String,
        slices: [TickSlice],
        iconName: String = "chart.bar.xaxis",
        openLabel: String = "Open",
        isLive: Bool = true,
        onOpenDetail: (() -> Void)? = nil
    ) {
        self.title = title
        self.totalLabel = totalLabel
        self.slices = slices
        self.iconName = iconName
        self.openLabel = openLabel
        self.isLive = isLive
        self.onOpenDetail = onOpenDetail
    }

    private var totalValue: Double {
        slices.reduce(0) { $0 + max(0, $1.value) }
    }

    /// Maps each of the 60 tick slots to an optional `TickSlice` using Hamilton rounding.
    private var tickAssignments: [TickSlice?] {
        let total = totalValue
        guard total > 0, !slices.isEmpty else {
            return Array(repeating: nil, count: Self.totalTicks)
        }

        let exact = slices.map { max(0, $0.value) / total * Double(Self.totalTicks) }
        var counts = exact.map { Int(floor($0)) }

        // Ensure any positive slice gets at least 1 visible tick if capacity allows.
        for i in slices.indices where slices[i].value > 0 && counts[i] == 0 {
            counts[i] = 1
        }

        var sum = counts.reduce(0, +)
        if sum < Self.totalTicks {
            let remainders = exact.enumerated()
                .map { (idx: $0.offset, rem: $0.element - floor($0.element)) }
                .sorted { $0.rem > $1.rem }
            var rIdx = 0
            while sum < Self.totalTicks && !remainders.isEmpty {
                counts[remainders[rIdx % remainders.count].idx] += 1
                sum += 1
                rIdx += 1
            }
        } else if sum > Self.totalTicks {
            while sum > Self.totalTicks {
                if let maxIdx = counts.indices.max(by: { counts[$0] < counts[$1] }), counts[maxIdx] > 1 {
                    counts[maxIdx] -= 1
                    sum -= 1
                } else {
                    break
                }
            }
        }

        var result: [TickSlice?] = []
        result.reserveCapacity(Self.totalTicks)
        for (slice, count) in zip(slices, counts) {
            for _ in 0..<count where result.count < Self.totalTicks {
                result.append(slice)
            }
        }
        while result.count < Self.totalTicks {
            result.append(nil)
        }
        return result
    }

    /// Largest-remainder (Hamilton) integer percentages summing to exactly 100% when `totalValue > 0`.
    private var slicePercentages: [Int] {
        let total = totalValue
        guard total > 0, !slices.isEmpty else {
            return Array(repeating: 0, count: slices.count)
        }

        let exact = slices.map { max(0, $0.value) / total * 100.0 }
        var pcts = exact.map { Int(floor($0)) }

        // Ensure strictly positive slices display at least 1% when capacity allows.
        let positiveCount = slices.filter { $0.value > 0 }.count
        if positiveCount <= 100 {
            for i in slices.indices where slices[i].value > 0 && pcts[i] == 0 {
                pcts[i] = 1
            }
        }

        var sum = pcts.reduce(0, +)
        if sum < 100 {
            let order = slices.indices
                .filter { slices[$0].value > 0 }
                .sorted { (exact[$0] - Double(pcts[$0])) > (exact[$1] - Double(pcts[$1])) }
            var idx = 0
            while sum < 100 && !order.isEmpty {
                pcts[order[idx % order.count]] += 1
                sum += 1
                idx += 1
            }
        } else if sum > 100 {
            while sum > 100 {
                let candidate = slices.indices
                    .filter { pcts[$0] > 1 }
                    .min { (exact[$0] - Double(pcts[$0])) < (exact[$1] - Double(pcts[$1])) }
                if let target = candidate {
                    pcts[target] -= 1
                    sum -= 1
                } else {
                    break
                }
            }
        }
        return pcts
    }

    var body: some View {
        let hoverAnim: Animation? = reduceMotion ? nil : AirlockMotion.hover
        let assignments = tickAssignments

        TrayCard(innerRadius: 12) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(AirlockTheme.surface)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
                        )
                    Image(systemName: iconName)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(AirlockTheme.muted)
                }
                .frame(width: 28, height: 28)

                Text(title)
                    .airlockType(.cardTitle)
                    .lineLimit(1)

                Spacer(minLength: 8)

                if let onOpenDetail {
                    Button(action: onOpenDetail) {
                        HStack(spacing: 4) {
                            Text(openLabel)
                            Image(systemName: "arrow.right")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                    }
                    .buttonStyle(QuietSecondaryButtonStyle(ghost: true, controlHeight: 24, cornerRadius: 6))
                    .fixedSize()
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            VStack(alignment: .leading, spacing: 18) {
                // Top Row: Tabular hero total + adaptive inline legend
                HStack(alignment: .center, spacing: 12) {
                    Text(totalLabel)
                        .airlockType(.heroMetric)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .layoutPriority(1)

                    Spacer(minLength: 8)

                    ViewThatFits(in: .horizontal) {
                        legendRow(compact: false, hoverAnim: hoverAnim)
                        legendRow(compact: true, hoverAnim: hoverAnim)
                        legendRow(compact: true, swatchesOnly: true, hoverAnim: hoverAnim)
                    }
                }

                // Middle: 60 vertical ticks with gapless container-level continuous hover scrub
                GeometryReader { geo in
                    HStack(spacing: 2) {
                        ForEach(0..<Self.totalTicks, id: \.self) { idx in
                            let slice = assignments[idx]
                            let isDimmed = hoveredSliceId != nil && slice?.id != hoveredSliceId

                            RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                                .fill(slice?.color ?? AirlockTheme.tickEmpty)
                                .frame(maxWidth: .infinity)
                                .frame(height: 20)
                                .opacity(isDimmed ? 0.22 : 1.0)
                                .animation(hoverAnim, value: hoveredSliceId)
                        }
                    }
                    .contentShape(Rectangle())
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let location):
                            let width = max(1.0, Double(geo.size.width))
                            let ratio = max(0.0, min(0.9999, Double(location.x) / width))
                            let idx = min(Self.totalTicks - 1, max(0, Int(ratio * Double(Self.totalTicks))))
                            let nextId = assignments[idx]?.id
                            if hoveredSliceId != nextId {
                                hoveredSliceId = nextId
                            }
                        case .ended:
                            if hoveredSliceId != nil {
                                hoveredSliceId = nil
                            }
                        }
                    }
                }
                .frame(height: 20)

                // Bottom: Equal stat columns (4-up wide -> 2x2 grid on narrow aspect ratios)
                if !slices.isEmpty {
                    let percentages = slicePercentages
                    let useTwoColGrid = contentWidth < 520 && slices.count > 2

                    if useTwoColGrid {
                        LazyVGrid(
                            columns: [
                                GridItem(.flexible(), spacing: 12, alignment: .leading),
                                GridItem(.flexible(), spacing: 12, alignment: .leading)
                            ],
                            alignment: .leading,
                            spacing: 12
                        ) {
                            ForEach(Array(slices.enumerated()), id: \.element.id) { index, slice in
                                sliceStatColumn(slice: slice, pct: percentages[index], hoverAnim: hoverAnim)
                            }
                        }
                    } else {
                        HStack(alignment: .top, spacing: 12) {
                            ForEach(Array(slices.enumerated()), id: \.element.id) { index, slice in
                                sliceStatColumn(slice: slice, pct: percentages[index], hoverAnim: hoverAnim)
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 16)
        }
    }

    private func sliceStatColumn(slice: TickSlice, pct: Int, hoverAnim: Animation?) -> some View {
        let isDimmed = hoveredSliceId != nil && hoveredSliceId != slice.id

        return HStack(alignment: .center, spacing: 10) {
            Capsule(style: .continuous)
                .fill(slice.color)
                .frame(width: 1.5, height: 30)

            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    Text(slice.formattedValue)
                        .font(.system(size: 13, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                        .lineLimit(1)
                        .minimumScaleFactor(0.82)
                    Text("\(pct)%")
                        .font(.system(size: 11, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                        .fixedSize()
                }
                Text(slice.label)
                    .font(.system(size: 11))
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .opacity(isDimmed ? 0.40 : 1.0)
        .animation(hoverAnim, value: hoveredSliceId)
        .contentShape(Rectangle())
        .onHover { hovering in
            hoveredSliceId = hovering ? slice.id : (hoveredSliceId == slice.id ? nil : hoveredSliceId)
        }
    }

    @ViewBuilder
    private func legendRow(compact: Bool, swatchesOnly: Bool = false, hoverAnim: Animation?) -> some View {
        HStack(spacing: swatchesOnly ? 5 : (compact ? 7 : 12)) {
            ForEach(slices) { slice in
                let dimmed = hoveredSliceId != nil && hoveredSliceId != slice.id
                HStack(spacing: compact ? 4 : 5) {
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(slice.color)
                        .frame(width: compact ? 7 : 8, height: compact ? 7 : 8)
                    if !swatchesOnly {
                        Text(slice.label)
                            .font(.system(size: compact ? 11 : 12, weight: .regular))
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                            .fixedSize()
                    }
                }
                .opacity(dimmed ? 0.40 : 1.0)
                .animation(hoverAnim, value: hoveredSliceId)
                .contentShape(Rectangle())
                .help(slice.label)
                .onHover { hovering in
                    hoveredSliceId = hovering ? slice.id : (hoveredSliceId == slice.id ? nil : hoveredSliceId)
                }
            }
        }
    }
}

// MARK: - Core Primitive 7: AutonomyDialCard (AffectUI AutonomyDial)

/// Individual firewall guard flags controllable via per-row lock pins in `AutonomyDialCard`.
enum AutonomyGuard: String, CaseIterable, Identifiable, Sendable {
    case destructiveCommands
    case forcePush
    case pipeToShell
    case sensitivePaths

    var id: String { rawValue }

    var cliFlag: String {
        switch self {
        case .destructiveCommands: return "--prompt-destructive"
        case .forcePush: return "--guard-force-push"
        case .pipeToShell: return "--guard-pipe-to-shell"
        case .sensitivePaths: return "--guard-sensitive-paths"
        }
    }

    var label: String {
        switch self {
        case .destructiveCommands: return "Destructive Prompts"
        case .forcePush: return "Force-Push Guard"
        case .pipeToShell: return "Pipe-to-Shell Guard"
        case .sensitivePaths: return "Sensitive Path Guard"
        }
    }

    func isEnabled(in policy: PolicyConfig) -> Bool {
        switch self {
        case .destructiveCommands: return policy.promptDestructive
        case .forcePush: return policy.guardForcePush
        case .pipeToShell: return policy.guardPipeToShell
        case .sensitivePaths: return policy.guardSensitivePaths
        }
    }
}

private struct AutonomyActionItem: Identifiable, Equatable {
    let id: String
    let title: String
    let detail: String
    let icon: String
    let riskLabel: String?
    let riskTone: SoftTone?
    let guardKind: AutonomyGuard?
    let isMutating: Bool

    func runsAutonomously(mode: ProtectionMode, policy: PolicyConfig) -> Bool {
        switch mode {
        case .paused:
            return true
        case .readOnly:
            return !isMutating && guardKind == nil
        case .strict:
            return !isMutating && guardKind == nil
        case .active:
            guard let guardKind else { return true }
            return !guardKind.isEnabled(in: policy)
        }
    }

    static let catalog: [AutonomyActionItem] = [
        AutonomyActionItem(
            id: "read-files",
            title: "Read files & git status",
            detail: "Non-mutating repository inspection and search",
            icon: "doc.text.magnifyingglass",
            riskLabel: nil,
            riskTone: nil,
            guardKind: nil,
            isMutating: false
        ),
        AutonomyActionItem(
            id: "run-tests",
            title: "Run tests & builds",
            detail: "Local build, lint, and test suites",
            icon: "play.circle",
            riskLabel: nil,
            riskTone: nil,
            guardKind: nil,
            isMutating: true
        ),
        AutonomyActionItem(
            id: "edit-commit",
            title: "Edit files & commit",
            detail: "Write workspace files and create local commits",
            icon: "pencil.line",
            riskLabel: "Mutating",
            riskTone: .info,
            guardKind: nil,
            isMutating: true
        ),
        AutonomyActionItem(
            id: "force-push",
            title: "Force push & git reset",
            detail: "Commands that rewrite remote or local git history",
            icon: "arrow.uturn.backward.circle",
            riskLabel: "Risky",
            riskTone: .warning,
            guardKind: .forcePush,
            isMutating: true
        ),
        AutonomyActionItem(
            id: "delete-files",
            title: "Delete files (rm -rf)",
            detail: "Recursive deletion, sudo, chmod, and launchctl",
            icon: "trash",
            riskLabel: "Destructive",
            riskTone: .danger,
            guardKind: .destructiveCommands,
            isMutating: true
        ),
        AutonomyActionItem(
            id: "pipe-shell",
            title: "Pipe to shell (curl | sh)",
            detail: "Remote scripts piped directly into a shell",
            icon: "terminal",
            riskLabel: "Destructive",
            riskTone: .danger,
            guardKind: .pipeToShell,
            isMutating: true
        ),
        AutonomyActionItem(
            id: "sensitive-paths",
            title: "Touch .env & SSH keys",
            detail: "Access ~/.ssh, ~/.aws, Keychain, or credentials",
            icon: "key",
            riskLabel: "Risky",
            riskTone: .warning,
            guardKind: .sensitivePaths,
            isMutating: true
        )
    ]
}

/// AffectUI's interactive `AutonomyDial` tray-framed card:
/// sliding-pill mode selector (`matchedGeometryEffect`) over two live consequence lists
/// (`"Runs on its own"` and `"Asks or blocks first"`) with rolling count pills and
/// hover-revealed lock pins wired to Airlock's firewall guard flags.
struct AutonomyDialCard: View {
    let mode: ProtectionMode
    let policy: PolicyConfig
    let onSelectMode: (ProtectionMode) -> Void
    let onToggleGuard: (AutonomyGuard, Bool) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var pillNamespace
    @Namespace private var rowNamespace
    @State private var hoveredMode: ProtectionMode?

    init(
        mode: ProtectionMode,
        policy: PolicyConfig,
        onSelectMode: @escaping (ProtectionMode) -> Void,
        onToggleGuard: @escaping (AutonomyGuard, Bool) -> Void
    ) {
        self.mode = mode
        self.policy = policy
        self.onSelectMode = onSelectMode
        self.onToggleGuard = onToggleGuard
    }

    private static let orderedModes: [ProtectionMode] = [.readOnly, .strict, .active, .paused]

    private var autonomousItems: [AutonomyActionItem] {
        AutonomyActionItem.catalog.filter { $0.runsAutonomously(mode: mode, policy: policy) }
    }

    private var gatedItems: [AutonomyActionItem] {
        AutonomyActionItem.catalog.filter { !$0.runsAutonomously(mode: mode, policy: policy) }
    }

    private var gatedHeaderTitle: String {
        mode == .readOnly ? "Blocked automatically" : "Asks or blocks first"
    }

    var body: some View {
        let layoutAnim = AirlockMotion.resolve(AirlockMotion.calm, reduceMotion: reduceMotion)
        let hoverAnim: Animation? = reduceMotion ? nil : AirlockMotion.hover

        TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .center, spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Protection Mode")
                            .airlockType(.panelTitle)
                        Text(mode.subtitle)
                            .airlockType(.detail)
                            .lineLimit(2)
                    }
                    Spacer(minLength: 8)
                    SoftBadge(
                        text: mode.displayName,
                        tone: AirlockTheme.tone(for: mode),
                        leadingDot: true,
                        livePulse: mode == .active
                    )
                    .fixedSize()
                }

                // Sliding-pill mode selector
                HStack(spacing: 3) {
                    ForEach(Self.orderedModes) { candidate in
                        let isSelected = candidate == mode
                        let isHovered = hoveredMode == candidate && !isSelected
                        let tone = AirlockTheme.tone(for: candidate)
                        Button {
                            withAnimation(layoutAnim) {
                                onSelectMode(candidate)
                            }
                        } label: {
                            HStack(spacing: 5) {
                                Circle()
                                    .fill(isSelected ? tone.dot : tone.dot.opacity(isHovered ? 0.72 : 0.45))
                                    .frame(width: 6, height: 6)
                                ZStack {
                                    Text(candidate.displayName)
                                        .font(.system(size: 12.5, weight: .semibold))
                                        .tracking(-0.08)
                                        .lineLimit(1)
                                        .hidden()
                                        .accessibilityHidden(true)

                                    Text(candidate.displayName)
                                        .font(.system(size: 12.5, weight: isSelected ? .semibold : .medium))
                                        .tracking(-0.08)
                                        .foregroundStyle(
                                            isSelected
                                                ? AirlockTheme.ink
                                                : (isHovered ? AirlockTheme.ink.opacity(0.85) : AirlockTheme.muted)
                                        )
                                        .lineLimit(1)
                                }
                            }
                            .frame(maxWidth: .infinity)
                            .frame(height: 30)
                            .background {
                                if isSelected {
                                    let pill = RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .fill(AirlockTheme.surface)
                                        .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                                .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
                                        )
                                    if reduceMotion {
                                        pill
                                    } else {
                                        pill.matchedGeometryEffect(id: "autonomyModePill", in: pillNamespace)
                                    }
                                } else if isHovered {
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .fill(AirlockTheme.hoverBg)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(TactilePressButtonStyle(scale: 0.98))
                        .animation(hoverAnim, value: hoveredMode)
                        .onHover { hovering in
                            if hovering {
                                hoveredMode = candidate
                            } else if hoveredMode == candidate {
                                hoveredMode = nil
                            }
                        }
                    }
                }
                .padding(3)
                .background(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(AirlockTheme.trayBg)
                        .overlay(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(AirlockTheme.borderSubtle, lineWidth: 0.5)
                        )
                )
            }
            .padding(16)
        } footer: {
            VStack(alignment: .leading, spacing: 14) {
                actionGroup(
                    title: "Runs on its own",
                    count: autonomousItems.count,
                    countTone: .neutral,
                    items: autonomousItems,
                    emptyText: "Every mutating action requires intervention in this mode."
                )

                actionGroup(
                    title: gatedHeaderTitle,
                    count: gatedItems.count,
                    countTone: gatedItems.isEmpty ? .neutral : (mode == .readOnly ? .info : .warning),
                    items: gatedItems,
                    emptyText: "Firewall is paused. Telemetry and redaction stay active."
                )
            }
            .padding(.horizontal, 0)
            .padding(.top, 12)
            .padding(.bottom, 6)
            .animation(layoutAnim, value: mode)
            .animation(layoutAnim, value: policy)
        }
    }

    private func actionGroup(
        title: String,
        count: Int,
        countTone: SoftTone,
        items: [AutonomyActionItem],
        emptyText: String
    ) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(title)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(AirlockTheme.muted)

                RollingCountPill(count: count, tone: countTone)

                Spacer()
            }
            .padding(.horizontal, 8)

            if items.isEmpty {
                Text(emptyText)
                    .font(.system(size: 12))
                    .foregroundStyle(AirlockTheme.placeholder)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12)
                    .frame(height: 36)
                    .background(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(AirlockTheme.borderSubtle, style: StrokeStyle(lineWidth: 0.75, dash: [3, 3]))
                    )
            } else {
                VStack(spacing: 4) {
                    ForEach(items) { item in
                        if reduceMotion {
                            AutonomyActionRow(
                                item: item,
                                mode: mode,
                                isPinned: item.guardKind?.isEnabled(in: policy) ?? false,
                                onTogglePin: { guardKind, newValue in
                                    onToggleGuard(guardKind, newValue)
                                }
                            )
                        } else {
                            AutonomyActionRow(
                                item: item,
                                mode: mode,
                                isPinned: item.guardKind?.isEnabled(in: policy) ?? false,
                                onTogglePin: { guardKind, newValue in
                                    onToggleGuard(guardKind, newValue)
                                }
                            )
                            .matchedGeometryEffect(id: item.id, in: rowNamespace)
                        }
                    }
                }
            }
        }
    }
}

private struct RollingCountPill: View {
    let count: Int
    let tone: SoftTone

    var body: some View {
        Text("\(count)")
            .font(.system(size: 11, weight: .medium))
            .monospacedDigit()
            .contentTransition(.numericText(value: Double(count)))
            .foregroundStyle(tone.ink)
            .padding(.horizontal, 6)
            .frame(minWidth: 18, minHeight: 18, maxHeight: 18)
            .background(Capsule(style: .continuous).fill(tone.fill))
            .overlay(
                Capsule(style: .continuous)
                    .strokeBorder(tone == .neutral ? AirlockTheme.borderSubtle : Color.clear, lineWidth: 0.5)
            )
    }
}

private struct AutonomyActionRow: View {
    let item: AutonomyActionItem
    let mode: ProtectionMode
    let isPinned: Bool
    let onTogglePin: (AutonomyGuard, Bool) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    @State private var pinHovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let pinShape = RoundedRectangle(cornerRadius: 7, style: .continuous)
        let pinInteractive = item.guardKind != nil && mode == .active
        let hoverAnim: Animation? = reduceMotion ? nil : AirlockMotion.hover

        HStack(spacing: 10) {
            Image(systemName: item.icon)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(AirlockTheme.muted)
                .frame(width: 18)

            VStack(alignment: .leading, spacing: 1) {
                Text(item.title)
                    .font(.system(size: 13, weight: .medium))
                    .tracking(-0.08)
                    .foregroundStyle(AirlockTheme.ink)
                    .lineLimit(1)
                Text(item.detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            if let riskLabel = item.riskLabel, let riskTone = item.riskTone {
                SoftBadge(text: riskLabel, tone: riskTone)
                    .fixedSize()
            }

            if let guardKind = item.guardKind {
                Button {
                    guard pinInteractive else { return }
                    onTogglePin(guardKind, !isPinned)
                } label: {
                    Image(systemName: isPinned ? "lock.fill" : "lock.open")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(
                            isPinned
                                ? (pinInteractive ? AirlockTheme.ink : AirlockTheme.muted)
                                : (pinHovered && pinInteractive ? AirlockTheme.ink : AirlockTheme.placeholder)
                        )
                        .frame(width: 28, height: 28)
                        .background(
                            pinShape.fill(
                                pinHovered && pinInteractive
                                    ? AirlockTheme.hoverBg
                                    : (hovered && pinInteractive ? AirlockTheme.traySubtle : .clear)
                            )
                        )
                        .overlay(
                            pinShape.strokeBorder(
                                pinHovered && pinInteractive ? AirlockTheme.borderSubtle : .clear,
                                lineWidth: 0.5
                            )
                        )
                        .contentShape(pinShape)
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.92))
                .disabled(!pinInteractive)
                .opacity(isPinned || hovered ? 1.0 : 0.0)
                .animation(hoverAnim, value: hovered)
                .animation(hoverAnim, value: pinHovered)
                .onHover { pinHovered = $0 }
                .help(
                    pinInteractive
                        ? (isPinned ? "Unpin guard (allow \(item.title.lowercased()) in Active mode)" : "Pin guard to always ask first")
                        : "Switch to Active mode to customize per-action guard pins"
                )
            }
        }
        .padding(.horizontal, 12)
        .frame(height: 42)
        .background(
            shape
                .fill(AirlockTheme.surface)
                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
        )
        .overlay(
            shape.strokeBorder(
                hovered ? AirlockTheme.border : AirlockTheme.cardStroke,
                lineWidth: 0.5
            )
        )
        .animation(hoverAnim, value: hovered)
        .contentShape(shape)
        .onHover { hovered = $0 }
    }
}

// MARK: - Core Primitive 8: ActivitySparklineView (Gaussian-Peak Smooth Curve)

/// Event datum plotted on `ActivitySparklineView`.
struct SparkPoint: Identifiable, Hashable, Sendable {
    let id: String
    let date: Date
    let value: Double
    let label: String
    let detail: String?
    let tone: SoftTone?

    init(
        id: String? = nil,
        date: Date,
        value: Double,
        label: String,
        detail: String? = nil,
        tone: SoftTone? = nil
    ) {
        self.id = id ?? "\(date.timeIntervalSince1970)-\(label)"
        self.date = date
        self.value = value
        self.label = label
        self.detail = detail
        self.tone = tone
    }
}

/// AffectUI's `96pt` Gaussian-peak smooth activity sparkline:
/// 1.5pt muted neutral stroke, 6% area wash, 6pt event dots with 2pt cutout rings,
/// pointer hover scrub crosshair, and inverted monochrome tooltip.
struct ActivitySparklineView: View {
    let points: [SparkPoint]
    let height: CGFloat
    let onHoverPoint: ((SparkPoint?) -> Void)?

    @State private var hoveredIndex: Int?

    init(
        points: [SparkPoint],
        height: CGFloat = 96,
        onHoverPoint: ((SparkPoint?) -> Void)? = nil
    ) {
        self.points = points
        self.height = height
        self.onHoverPoint = onHoverPoint
    }

    private static let sampleCount = 128

    private var normalizedXPositions: [Double] {
        guard !points.isEmpty else { return [] }
        if points.count == 1 { return [0.5] }
        let times = points.map { $0.date.timeIntervalSince1970 }
        let minT = times.min() ?? 0
        let maxT = times.max() ?? 0
        let span = maxT - minT
        if span > 1.0 {
            return times.map { ($0 - minT) / span }
        }
        return points.indices.map { Double($0) / Double(points.count - 1) }
    }

    private func gaussianField(at u: Double, xCoords: [Double], maxVal: Double, sigma: Double) -> Double {
        var sum = 0.0
        let denom = 2.0 * sigma * sigma
        for i in points.indices {
            let weight = max(0.0, points[i].value) / maxVal
            if weight <= 0 { continue }
            let d = u - xCoords[i]
            sum += weight * exp(-(d * d) / denom)
        }
        return sum
    }

    private func curveSamples(xCoords: [Double]) -> (samples: [Double], peak: Double) {
        guard !points.isEmpty else { return ([], 1.0) }
        let maxVal = max(points.map(\.value).max() ?? 1.0, 1e-6)
        let sigma = max(0.032, min(0.095, 0.55 / Double(max(points.count, 3))))
        var raw: [Double] = []
        raw.reserveCapacity(Self.sampleCount)
        var peak = 0.001
        for i in 0..<Self.sampleCount {
            let u = Double(i) / Double(Self.sampleCount - 1)
            let y = gaussianField(at: u, xCoords: xCoords, maxVal: maxVal, sigma: sigma)
            raw.append(y)
            if y > peak { peak = y }
        }
        return (raw, peak)
    }

    var body: some View {
        GeometryReader { geo in
            let width = max(1, geo.size.width)
            let padX: CGFloat = 8
            let padTop: CGFloat = 14
            let padBottom: CGFloat = 8
            let plotW = max(1, width - padX * 2)
            let plotH = max(1, height - padTop - padBottom)
            let baselineY = padTop + plotH

            let xCoords = normalizedXPositions
            let computed = curveSamples(xCoords: xCoords)
            let maxVal = max(points.map(\.value).max() ?? 1.0, 1e-6)
            let sigma = max(0.032, min(0.095, 0.55 / Double(max(points.count, 3))))

            ZStack(alignment: .topLeading) {
                Canvas { context, _ in
                    // Baseline rule
                    var baseLine = Path()
                    baseLine.move(to: CGPoint(x: padX, y: baselineY))
                    baseLine.addLine(to: CGPoint(x: padX + plotW, y: baselineY))
                    context.stroke(baseLine, with: .color(AirlockTheme.borderSubtle), lineWidth: 0.5)

                    guard !computed.samples.isEmpty else { return }

                    var strokePath = Path()
                    var fillPath = Path()

                    for (idx, val) in computed.samples.enumerated() {
                        let u = CGFloat(idx) / CGFloat(Self.sampleCount - 1)
                        let px = padX + u * plotW
                        let py = baselineY - CGFloat(val / computed.peak) * plotH
                        let pt = CGPoint(x: px, y: py)
                        if idx == 0 {
                            strokePath.move(to: pt)
                            fillPath.move(to: CGPoint(x: px, y: baselineY))
                            fillPath.addLine(to: pt)
                        } else {
                            strokePath.addLine(to: pt)
                            fillPath.addLine(to: pt)
                        }
                    }

                    fillPath.addLine(to: CGPoint(x: padX + plotW, y: baselineY))
                    fillPath.closeSubpath()

                    context.fill(
                        fillPath,
                        with: .linearGradient(
                            Gradient(colors: [
                                AirlockTheme.ink.opacity(0.065),
                                AirlockTheme.ink.opacity(0.005)
                            ]),
                            startPoint: CGPoint(x: 0, y: padTop),
                            endPoint: CGPoint(x: 0, y: baselineY)
                        )
                    )

                    context.stroke(
                        strokePath,
                        with: .color(AirlockTheme.muted.opacity(0.68)),
                        style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round)
                    )

                    // Pointer scrub crosshair
                    if let idx = hoveredIndex, idx < xCoords.count {
                        let u = xCoords[idx]
                        let sx = padX + CGFloat(u) * plotW
                        var cross = Path()
                        cross.move(to: CGPoint(x: sx, y: padTop - 4))
                        cross.addLine(to: CGPoint(x: sx, y: baselineY))
                        context.stroke(
                            cross,
                            with: .color(AirlockTheme.borderStrong),
                            style: StrokeStyle(lineWidth: 1.0)
                        )
                    }

                    // Event marker dots (6pt core + 2pt cutout ring)
                    for i in points.indices {
                        let pt = points[i]
                        let isHovered = hoveredIndex == i
                        guard pt.tone != nil || isHovered else { continue }

                        let u = xCoords[i]
                        let rawY = gaussianField(at: u, xCoords: xCoords, maxVal: maxVal, sigma: sigma)
                        let cx = padX + CGFloat(u) * plotW
                        let cy = baselineY - CGFloat(min(1.0, rawY / computed.peak)) * plotH

                        let dotDiameter: CGFloat = isHovered ? 7.5 : 6.0
                        let cutoutDiameter = dotDiameter + 4.0

                        let cutoutRect = CGRect(
                            x: cx - cutoutDiameter * 0.5,
                            y: cy - cutoutDiameter * 0.5,
                            width: cutoutDiameter,
                            height: cutoutDiameter
                        )
                        context.fill(Path(ellipseIn: cutoutRect), with: .color(AirlockTheme.surface))

                        let dotRect = CGRect(
                            x: cx - dotDiameter * 0.5,
                            y: cy - dotDiameter * 0.5,
                            width: dotDiameter,
                            height: dotDiameter
                        )
                        let dotColor = pt.tone?.vivid ?? AirlockTheme.ink
                        context.fill(Path(ellipseIn: dotRect), with: .color(dotColor))
                    }
                }

                if points.isEmpty {
                    Text("No activity recorded in this window")
                        .font(.system(size: 12))
                        .foregroundStyle(AirlockTheme.placeholder)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .center)
                }

                // Inverted monochrome tooltip on scrub (clamped beside crosshair with left/right flip)
                if let idx = hoveredIndex, idx < points.count, idx < xCoords.count {
                    let point = points[idx]
                    let anchorX = padX + CGFloat(xCoords[idx]) * plotW
                    let edgeMargin: CGFloat = 10
                    let crosshairGap: CGFloat = 10
                    let placeLeft = anchorX > width * 0.55
                    let maxAllowedWidth = max(60, min(220, width - 24))
                    let slotLeading: CGFloat = placeLeft
                        ? edgeMargin
                        : min(anchorX + crosshairGap, max(edgeMargin, width - edgeMargin - 60))
                    let slotWidth: CGFloat = placeLeft
                        ? max(60, min(width - edgeMargin * 2, anchorX - crosshairGap - edgeMargin))
                        : max(60, width - edgeMargin - slotLeading)
                    let containerWidth = min(maxAllowedWidth, slotWidth)
                    let containerX: CGFloat = placeLeft
                        ? max(edgeMargin, anchorX - crosshairGap - containerWidth)
                        : slotLeading

                    VStack(alignment: .leading, spacing: 1) {
                        Text(point.label)
                            .font(.system(size: 11.5, weight: .medium))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.onPrimary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if let detail = point.detail, !detail.isEmpty {
                            Text(detail)
                                .font(.system(size: 10.5))
                                .foregroundStyle(AirlockTheme.primaryKbdFg)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(AirlockTheme.primary)
                            .shadow(color: AirlockTheme.overlayTightShadow, radius: 6, x: 0, y: 2)
                    )
                    .frame(width: containerWidth, alignment: placeLeft ? .trailing : .leading)
                    .offset(x: containerX, y: 4)
                    .allowsHitTesting(false)
                    .transition(.opacity)
                }
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                switch phase {
                case .active(let location):
                    guard !xCoords.isEmpty else { return }
                    let u = Double(max(0, min(1, (location.x - padX) / plotW)))
                    let nearest = xCoords.enumerated().min(by: { abs($0.element - u) < abs($1.element - u) })?.offset
                    if nearest != hoveredIndex {
                        hoveredIndex = nearest
                        onHoverPoint?(nearest.map { points[$0] })
                    }
                case .ended:
                    if hoveredIndex != nil {
                        hoveredIndex = nil
                        onHoverPoint?(nil)
                    }
                }
            }
        }
        .frame(height: height)
    }
}

// MARK: - Additional Editorial Micro-Primitives for Approval HUD & Flows

/// AffectUI custom `16x16pt` (`5pt` radius) monochrome checkbox with crisp pop checkmark.
struct AffectCheckbox<Label: View>: View {
    @Binding var isOn: Bool
    private let label: Label
    private let applyDefaultStringTruncation: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(isOn: Binding<Bool>, @ViewBuilder label: () -> Label) {
        self._isOn = isOn
        self.label = label()
        self.applyDefaultStringTruncation = false
    }

    var body: some View {
        Button {
            withAnimation(AirlockMotion.resolve(AirlockMotion.pop(duration: 0.22), reduceMotion: reduceMotion)) {
                isOn.toggle()
            }
        } label: {
            if applyDefaultStringTruncation {
                label
                    .font(.system(size: 12.5, weight: .regular))
                    .foregroundStyle(AirlockTheme.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
            } else {
                label
                    .font(.system(size: 12.5, weight: .regular))
                    .foregroundStyle(AirlockTheme.ink)
            }
        }
        .buttonStyle(AffectCheckboxButtonStyle(isOn: isOn))
    }
}

extension AffectCheckbox where Label == Text {
    init(isOn: Binding<Bool>, label: String) {
        self._isOn = isOn
        self.label = Text(label)
        self.applyDefaultStringTruncation = true
    }
}

private struct AffectCheckboxButtonStyle: ButtonStyle {
    let isOn: Bool

    func makeBody(configuration: Configuration) -> some View {
        AffectCheckboxButtonBody(configuration: configuration, isOn: isOn)
    }
}

private struct AffectCheckboxButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let isOn: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isHovered = false

    var body: some View {
        HStack(spacing: 8) {
            let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
            ZStack {
                shape
                    .fill(isOn ? AirlockTheme.primary : AirlockTheme.surface)
                    .overlay(
                        shape.strokeBorder(
                            isOn ? AirlockTheme.primary : (isHovered ? AirlockTheme.borderStrong : AirlockTheme.border),
                            lineWidth: 1.0
                        )
                    )
                    .frame(width: 16, height: 16)

                if isOn {
                    Image(systemName: "checkmark")
                        .font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(AirlockTheme.onPrimary)
                        .transition(reduceMotion ? .opacity : .scale(scale: 0.7).combined(with: .opacity))
                }
            }
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.92 : 1.0)
            .animation(
                AirlockMotion.resolve(AirlockMotion.press, reduceMotion: reduceMotion),
                value: configuration.isPressed
            )
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: isHovered)

            configuration.label
        }
        .padding(.vertical, 3)
        .frame(minHeight: 24)
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
    }
}

/// Stroke-drawn resolution glyph inside a `22pt` soft-tone circle for resolved approval rows.
struct StrokeCheckmark: View {
    enum Kind: Sendable {
        case checkmark
        case cross
        case lock
        case timeout
    }

    let size: CGFloat
    let tone: SoftTone
    let animate: Bool
    let kind: Kind

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var trimEnd: CGFloat = 0
    @State private var symbolVisible = false

    init(
        size: CGFloat = 22,
        tone: SoftTone = .success,
        animate: Bool = true,
        kind: Kind = .checkmark
    ) {
        self.size = size
        self.tone = tone
        self.animate = animate
        self.kind = kind
    }

    var body: some View {
        let shouldAnimate = animate && !reduceMotion && !AirlockTheme.isStaticPreview
        let strokeWidth = max(1.6, size * 0.09)

        ZStack {
            Circle()
                .fill(tone.fill)
                .frame(width: size, height: size)

            switch kind {
            case .checkmark:
                CheckmarkPathShape()
                    .trim(from: 0, to: shouldAnimate ? trimEnd : 1.0)
                    .stroke(
                        tone.ink,
                        style: StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round)
                    )
                    .frame(width: size * 0.44, height: size * 0.44)
            case .cross:
                CrossPathShape()
                    .trim(from: 0, to: shouldAnimate ? trimEnd : 1.0)
                    .stroke(
                        tone.ink,
                        style: StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round)
                    )
                    .frame(width: size * 0.38, height: size * 0.38)
            case .lock:
                Image(systemName: "lock.fill")
                    .font(.system(size: size * 0.46, weight: .semibold))
                    .foregroundStyle(tone.ink)
                    .scaleEffect(!shouldAnimate || symbolVisible ? 1.0 : 0.90)
                    .opacity(!shouldAnimate || symbolVisible ? 1.0 : 0.0)
            case .timeout:
                Image(systemName: "clock")
                    .font(.system(size: size * 0.48, weight: .semibold))
                    .foregroundStyle(tone.ink)
                    .scaleEffect(!shouldAnimate || symbolVisible ? 1.0 : 0.90)
                    .opacity(!shouldAnimate || symbolVisible ? 1.0 : 0.0)
            }
        }
        .onAppear {
            playEntrance(shouldAnimate: shouldAnimate)
        }
        .onChange(of: kind) { _, _ in
            playEntrance(shouldAnimate: shouldAnimate)
        }
    }

    private func playEntrance(shouldAnimate: Bool) {
        guard shouldAnimate else {
            trimEnd = 1.0
            symbolVisible = true
            return
        }
        trimEnd = 0
        symbolVisible = false
        withAnimation(AirlockMotion.standard(duration: 0.26)) {
            trimEnd = 1.0
            symbolVisible = true
        }
    }
}

private struct CheckmarkPathShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.midY + rect.height * 0.05))
        path.addLine(to: CGPoint(x: rect.minX + rect.width * 0.36, y: rect.maxY - rect.height * 0.12))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY + rect.height * 0.12))
        return path
    }
}

private struct CrossPathShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        path.move(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY))
        return path
    }
}

// MARK: - Upgraded Native & Backward-Compatible Components

/// Tactile hover highlight for macOS grouped rows (instant feel, zero layout shift).
struct TactileRowModifier: ViewModifier {
    var horizontalPadding: CGFloat = 14
    var verticalPadding: CGFloat = 11
    var interactive: Bool = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, horizontalPadding)
            .padding(.vertical, verticalPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(interactive && hovered ? AirlockTheme.hoverBg : Color.clear)
            .contentShape(Rectangle())
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: hovered)
            .onHover { isHovering in
                guard interactive else { return }
                hovered = isHovering
            }
    }
}

extension View {
    func tactileRow(
        horizontal: CGFloat = 14,
        vertical: CGFloat = 11,
        interactive: Bool = true
    ) -> some View {
        modifier(TactileRowModifier(
            horizontalPadding: horizontal,
            verticalPadding: vertical,
            interactive: interactive
        ))
    }
}

/// Native NSVisualEffectView wrapper for true macOS vibrancy in sidebars, popovers, and HUDs.
struct NativeVibrancyView: NSViewRepresentable {
    let material: NSVisualEffectView.Material
    let blendingMode: NSVisualEffectView.BlendingMode

    init(
        material: NSVisualEffectView.Material = .sidebar,
        blendingMode: NSVisualEffectView.BlendingMode = .behindWindow
    ) {
        self.material = material
        self.blendingMode = blendingMode
    }

    func makeNSView(context: Context) -> NSVisualEffectView {
        let v = NSVisualEffectView()
        v.material = material
        v.blendingMode = blendingMode
        v.state = .active
        return v
    }

    func updateNSView(_ nsView: NSVisualEffectView, context: Context) {
        nsView.material = material
        nsView.blendingMode = blendingMode
    }
}

/// Refined dual-appearance Airlock seal mark (interlocking split chamber arcs + live status jewel).
struct ApertureEmblem: View {
    let size: CGFloat
    let accent: Color
    let pulsing: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pulse = false

    init(size: CGFloat = 24, accent: Color = AirlockTheme.accent, pulsing: Bool = false) {
        self.size = size
        self.accent = accent
        self.pulsing = pulsing
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
        let strokeW = max(1.5, size * 0.082)
        let ringDiameter = size * 0.60
        let shouldPulse = pulsing && !reduceMotion && !AirlockTheme.isStaticPreview

        ZStack {
            if shouldPulse {
                Circle()
                    .stroke(accent.opacity(0.32), lineWidth: 1.25)
                    .frame(width: size * 1.12, height: size * 1.12)
                    .scaleEffect(pulse ? 1.24 : 0.96)
                    .opacity(pulse ? 0.0 : 0.78)
                    .onAppear {
                        pulse = false
                        withAnimation(AirlockMotion.standard(duration: 1.8).repeatForever(autoreverses: false)) {
                            pulse = true
                        }
                    }
                    .onDisappear {
                        pulse = false
                    }
            }

            shape
                .fill(AirlockTheme.surface)
                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
                .overlay(
                    shape.strokeBorder(AirlockTheme.borderStrong, lineWidth: 0.5)
                )
                .frame(width: size, height: size)

            // Precision interlocking upper & lower airlock seal arcs
            Canvas { context, canvasSize in
                let center = CGPoint(x: canvasSize.width * 0.5, y: canvasSize.height * 0.5)
                let radius = ringDiameter * 0.5
                let arcStyle = StrokeStyle(lineWidth: strokeW, lineCap: .round)

                var upperArc = Path()
                upperArc.addArc(
                    center: center,
                    radius: radius,
                    startAngle: .degrees(-154),
                    endAngle: .degrees(-26),
                    clockwise: false
                )
                context.stroke(upperArc, with: .color(AirlockTheme.ink.opacity(0.84)), style: arcStyle)

                var lowerArc = Path()
                lowerArc.addArc(
                    center: center,
                    radius: radius,
                    startAngle: .degrees(26),
                    endAngle: .degrees(154),
                    clockwise: false
                )
                context.stroke(lowerArc, with: .color(AirlockTheme.ink.opacity(0.84)), style: arcStyle)

                // Opposing chamber gate ticks at 9 and 3 o'clock
                let tickLen = max(2.0, size * 0.11)
                let tickW = max(1.15, size * 0.058)
                let leftX = center.x - radius - (tickLen * 0.25)
                let rightX = center.x + radius - (tickLen * 0.75)
                let tickY = center.y - (tickW * 0.5)
                let leftTick = Path(roundedRect: CGRect(x: leftX, y: tickY, width: tickLen, height: tickW), cornerRadius: tickW * 0.5)
                let rightTick = Path(roundedRect: CGRect(x: rightX, y: tickY, width: tickLen, height: tickW), cornerRadius: tickW * 0.5)
                context.fill(leftTick, with: .color(AirlockTheme.muted.opacity(0.52)))
                context.fill(rightTick, with: .color(AirlockTheme.muted.opacity(0.52)))
            }
            .frame(width: size, height: size)

            // Live status core jewel
            Circle()
                .fill(accent)
                .frame(width: size * 0.25, height: size * 0.25)
        }
        .frame(width: size, height: size)
        .onChange(of: pulsing) { _, isPulsing in
            if !isPulsing {
                pulse = false
            }
        }
    }
}

/// Clean AffectUI-elevated macOS grouped section container.
struct SettingsGroup<Content: View>: View {
    let title: String?
    let footer: String?
    @ViewBuilder let content: () -> Content

    init(_ title: String? = nil, footer: String? = nil, @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self.footer = footer
        self.content = content
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        VStack(alignment: .leading, spacing: 8) {
            if let title {
                Text(title)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(AirlockTheme.muted)
                    .padding(.leading, 4)
            }
            VStack(spacing: 0) {
                content()
            }
            .background(
                shape
                    .fill(AirlockTheme.surface)
                    .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
            )
            .clipShape(shape)
            .overlay(
                shape.strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
            )

            if let footer {
                Text(footer)
                    .font(.system(size: 11.5))
                    .foregroundStyle(AirlockTheme.placeholder)
                    .padding(.horizontal, 4)
            }
        }
    }
}

/// Hairline inset divider inside cards and grouped lists.
struct GroupDivider: View {
    var leadingInset: CGFloat = 14
    var body: some View {
        Rectangle()
            .fill(AirlockTheme.borderSubtle)
            .frame(height: 0.5)
            .padding(.leading, leadingInset)
    }
}

/// Backward-compatible borderless status pill upgraded to AffectUI geometry.
struct QuietBadge: View {
    let text: String
    let color: Color
    var showDot: Bool = true

    var body: some View {
        HStack(spacing: 5) {
            if showDot {
                Circle()
                    .fill(color)
                    .frame(width: 6, height: 6)
            }
            Text(text)
                .font(.system(size: 11, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(color)
                .lineLimit(1)
        }
        .padding(.leading, showDot ? 6 : 8)
        .padding(.trailing, 8)
        .frame(height: 20)
        .background(
            Capsule(style: .continuous)
                .fill(color.opacity(0.12))
        )
    }
}

/// Shared option model for `TraySegmentedControl`.
struct TraySegmentedOption<Value: Hashable>: Identifiable {
    let value: Value
    let label: String
    var id: Value { value }

    init(value: Value, label: String) {
        self.value = value
        self.label = label
    }
}

extension TraySegmentedOption: Sendable where Value: Sendable {}

/// Shared AffectUI sliding-pill segmented control with zero weight shift, hover tint, and tactile press.
struct TraySegmentedControl<Value: Hashable>: View {
    let options: [TraySegmentedOption<Value>]
    let selection: Value
    let controlHeight: CGFloat
    let horizontalPadding: CGFloat
    let equalWidth: Bool
    let onSelect: (Value) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var pillNamespace
    @State private var hoveredValue: Value?

    init(
        options: [TraySegmentedOption<Value>],
        selection: Value,
        controlHeight: CGFloat = 24,
        horizontalPadding: CGFloat = 10,
        equalWidth: Bool = false,
        onSelect: @escaping (Value) -> Void
    ) {
        self.options = options
        self.selection = selection
        self.controlHeight = controlHeight
        self.horizontalPadding = horizontalPadding
        self.equalWidth = equalWidth
        self.onSelect = onSelect
    }

    var body: some View {
        let anim = AirlockMotion.resolve(AirlockMotion.calm, reduceMotion: reduceMotion)
        let hoverAnim: Animation? = reduceMotion ? nil : AirlockMotion.hover

        HStack(spacing: 2) {
            ForEach(options) { option in
                let isSelected = option.value == selection
                let isHovered = hoveredValue == option.value && !isSelected

                Button {
                    withAnimation(anim) {
                        onSelect(option.value)
                    }
                } label: {
                    ZStack {
                        Text(option.label)
                            .font(.system(size: 12, weight: .semibold))
                            .tracking(-0.08)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                            .hidden()
                            .accessibilityHidden(true)

                        Text(option.label)
                            .font(.system(size: 12, weight: isSelected ? .semibold : .medium))
                            .tracking(-0.08)
                            .foregroundStyle(
                                isSelected
                                    ? AirlockTheme.ink
                                    : (isHovered ? AirlockTheme.ink.opacity(0.85) : AirlockTheme.muted)
                            )
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                    .padding(.horizontal, horizontalPadding)
                    .frame(maxWidth: equalWidth ? .infinity : nil)
                    .frame(height: controlHeight)
                    .background {
                        if isSelected {
                            let pill = RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(AirlockTheme.surface)
                                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
                                )
                            if reduceMotion {
                                pill
                            } else {
                                pill.matchedGeometryEffect(id: "traySegmentedPill", in: pillNamespace)
                            }
                        } else if isHovered {
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(AirlockTheme.hoverBg)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.98))
                .animation(hoverAnim, value: hoveredValue)
                .onHover { hovering in
                    if hovering {
                        hoveredValue = option.value
                    } else if hoveredValue == option.value {
                        hoveredValue = nil
                    }
                }
            }
        }
        .padding(2.5)
        .background(
            RoundedRectangle(cornerRadius: 8.5, style: .continuous)
                .fill(AirlockTheme.trayBg)
                .overlay(
                    RoundedRectangle(cornerRadius: 8.5, style: .continuous)
                        .strokeBorder(AirlockTheme.borderSubtle, lineWidth: 0.5)
                )
        )
    }
}

/// AffectUI sliding-pill segmented control for protection modes (`matchedGeometryEffect`).
struct ModeSegmentedControl: View {
    let selected: ProtectionMode
    let compact: Bool
    let onSelect: (ProtectionMode) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var pillNamespace
    @State private var hoveredMode: ProtectionMode?

    private static let orderedModes: [ProtectionMode] = [.readOnly, .strict, .active, .paused]

    init(selected: ProtectionMode, compact: Bool = false, onSelect: @escaping (ProtectionMode) -> Void) {
        self.selected = selected
        self.compact = compact
        self.onSelect = onSelect
    }

    var body: some View {
        let anim = AirlockMotion.resolve(AirlockMotion.calm, reduceMotion: reduceMotion)
        let hoverAnim: Animation? = reduceMotion ? nil : AirlockMotion.hover
        let fontSize: CGFloat = compact ? 11.5 : 12.5

        HStack(spacing: 3) {
            ForEach(Self.orderedModes) { mode in
                let isSelected = selected == mode
                let isHovered = hoveredMode == mode && !isSelected
                let dotColor = AirlockTheme.color(for: mode)

                Button {
                    withAnimation(anim) {
                        onSelect(mode)
                    }
                } label: {
                    HStack(spacing: compact ? 4 : 5) {
                        Circle()
                            .fill(isSelected ? dotColor : dotColor.opacity(isHovered ? 0.72 : 0.45))
                            .frame(width: 5.5, height: 5.5)
                        ZStack {
                            Text(mode.displayName)
                                .font(.system(size: fontSize, weight: .semibold))
                                .tracking(-0.08)
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .hidden()
                                .accessibilityHidden(true)

                            Text(mode.displayName)
                                .font(.system(size: fontSize, weight: isSelected ? .semibold : .medium))
                                .tracking(-0.08)
                                .foregroundStyle(
                                    isSelected
                                        ? AirlockTheme.ink
                                        : (isHovered ? AirlockTheme.ink.opacity(0.85) : AirlockTheme.muted)
                                )
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: compact ? 24 : 28)
                    .padding(.horizontal, compact ? 4 : 6)
                    .background {
                        if isSelected {
                            let pill = RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(AirlockTheme.surface)
                                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
                                )
                            if reduceMotion {
                                pill
                            } else {
                                pill.matchedGeometryEffect(id: "modeSegmentedPill", in: pillNamespace)
                            }
                        } else if isHovered {
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(AirlockTheme.hoverBg)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.98))
                .animation(hoverAnim, value: hoveredMode)
                .onHover { hovering in
                    if hovering {
                        hoveredMode = mode
                    } else if hoveredMode == mode {
                        hoveredMode = nil
                    }
                }
            }
        }
        .padding(3)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(AirlockTheme.trayBg)
                .overlay(
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .strokeBorder(AirlockTheme.borderSubtle, lineWidth: 0.5)
                )
        )
    }
}

/// Backward-compatible primary button style backed by AffectUI's monochrome `BeveledPrimaryButtonStyle`.
struct AirlockPrimaryButtonStyle: ButtonStyle {
    var tint: Color? = nil
    var fullWidth: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        if let tint {
            TintedPrimaryButtonBody(
                configuration: configuration,
                tint: tint,
                fullWidth: fullWidth
            )
        } else {
            BeveledPrimaryButtonStyle(fullWidth: fullWidth).makeBody(configuration: configuration)
        }
    }
}

private struct TintedPrimaryButtonBody: View {
    let configuration: ButtonStyle.Configuration
    let tint: Color
    let fullWidth: Bool

    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        configuration.label
            .font(.system(size: 13, weight: .medium))
            .tracking(-0.08)
            .foregroundStyle(AirlockTheme.onPrimary)
            .padding(.horizontal, 12)
            .frame(minHeight: 28)
            .frame(maxWidth: fullWidth ? .infinity : nil)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(tint.opacity(configuration.isPressed ? 0.82 : 0.96))
            )
            .opacity(isEnabled ? 1.0 : 0.45)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1.0)
            .animation(
                AirlockMotion.resolve(AirlockMotion.press, reduceMotion: reduceMotion),
                value: configuration.isPressed
            )
    }
}

/// Backward-compatible secondary button style backed by AffectUI's `QuietSecondaryButtonStyle`.
struct AirlockSecondaryButtonStyle: ButtonStyle {
    var destructive: Bool = false
    var fullWidth: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        QuietSecondaryButtonStyle(destructive: destructive, fullWidth: fullWidth)
            .makeBody(configuration: configuration)
    }
}

/// Clean recessed monospace command preview block (`recessedBg`, 0.5pt border) with copy action.
struct CommandCodeBlock: View {
    let command: String
    let maxHeight: CGFloat

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var copied = false
    @State private var copyHovered = false
    @State private var resetTask: Task<Void, Never>?

    init(command: String, maxHeight: CGFloat = 72) {
        self.command = command
        self.maxHeight = maxHeight
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        let copyShape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        HStack(alignment: .top, spacing: 8) {
            Text("$")
                .font(.system(size: 12, weight: .semibold, design: .monospaced))
                .foregroundStyle(AirlockTheme.placeholder)
                .padding(.top, 1)

            ScrollView([.vertical, .horizontal], showsIndicators: false) {
                Text(command)
                    .font(.system(size: 12, weight: .regular, design: .monospaced))
                    .foregroundStyle(AirlockTheme.ink)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: maxHeight)

            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(command, forType: .string)
                copied = true
                resetTask?.cancel()
                resetTask = Task {
                    try? await Task.sleep(for: .seconds(1.2))
                    if !Task.isCancelled {
                        copied = false
                    }
                }
            } label: {
                Image(systemName: copied ? "checkmark" : "doc.on.doc")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(copied ? SoftTone.success.ink : AirlockTheme.muted)
                    .frame(width: 22, height: 22)
                    .background(
                        copyShape.fill(copyHovered ? AirlockTheme.hoverBg : .clear)
                    )
                    .contentShape(copyShape)
            }
            .buttonStyle(TactilePressButtonStyle(scale: 0.90))
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: copyHovered)
            .onHover { copyHovered = $0 }
            .help("Copy command")
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .background(
            shape
                .fill(AirlockTheme.recessedBg)
                .overlay(
                    shape.strokeBorder(AirlockTheme.border, lineWidth: 0.5)
                )
        )
        .onDisappear {
            resetTask?.cancel()
        }
    }
}

/// Backward-compatible agent mark wrapper backed by authentic vector brand logos.
struct AgentIconBadge: View {
    let agentId: String
    let active: Bool

    var body: some View {
        AgentLogoBadge(agentId: agentId, active: active, size: 28)
    }
}
