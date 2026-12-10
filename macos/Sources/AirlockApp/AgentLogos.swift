import CoreGraphics
import SwiftUI

// MARK: - Brand Logo Domain Model

enum BrandLogoKind: Hashable, Sendable {
    case antigravity
    case claudeCode
    case claudeDesktop
    case cursor
    case codex
    case windsurf
    case openai
    case gemini
    case zcode
    case dsh
    case generic(String)

    static func resolve(_ identifier: String) -> BrandLogoKind {
        let key = identifier
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .replacingOccurrences(of: "_", with: "-")

        if key.contains("antigravity") || key == "agy" {
            return .antigravity
        }
        if key.contains("claude-code") || key.contains("claude code") || key.contains("claudecode") {
            return .claudeCode
        }
        if key.contains("claude-desktop") || key.contains("claude desktop") || key.contains("claude")
            || key.contains("sonnet") || key.contains("opus") || key.contains("haiku") || key.contains("anthropic") {
            return .claudeDesktop
        }
        if key.contains("cursor") {
            return .cursor
        }
        if key.contains("codex") {
            return .codex
        }
        if key.contains("windsurf") || key.contains("codeium") {
            return .windsurf
        }
        if key.contains("openai") || key.contains("gpt") || key.contains("chatgpt") {
            return .openai
        }
        if key.contains("gemini") {
            return .gemini
        }
        if key.contains("zcode") {
            return .zcode
        }
        if key == "dsh" || key.hasPrefix("dsh ") || key.hasPrefix("dsh-") {
            return .dsh
        }
        return .generic(key)
    }

    var accessibilityLabel: String {
        switch self {
        case .antigravity: return "Antigravity"
        case .claudeCode: return "Claude Code"
        case .claudeDesktop: return "Claude"
        case .cursor: return "Cursor"
        case .codex: return "Codex"
        case .windsurf: return "Windsurf"
        case .openai: return "OpenAI"
        case .gemini: return "Gemini"
        case .zcode: return "ZCode"
        case .dsh: return "DSH"
        case .generic(let raw): return raw.isEmpty ? "Agent" : raw.capitalized
        }
    }
}

// MARK: - Inline Vector Glyph (No Outer Tile)

/// Renders an authentic vector brand logo for an AI agent or model provider.
/// Scales cleanly to any Retina size and adapts automatically to macOS Light and Dark modes.
struct BrandLogoGlyph: View {
    let kind: BrandLogoKind
    let size: CGFloat
    var active: Bool = true
    var monochrome: Bool = false

    init(kind: BrandLogoKind, size: CGFloat = 16, active: Bool = true, monochrome: Bool = false) {
        self.kind = kind
        self.size = size
        self.active = active
        self.monochrome = monochrome
    }

    init(agentId: String, size: CGFloat = 16, active: Bool = true, monochrome: Bool = false) {
        self.kind = BrandLogoKind.resolve(agentId)
        self.size = size
        self.active = active
        self.monochrome = monochrome
    }

    private var useMutedStyle: Bool {
        monochrome || !active
    }

    private var mutedInk: Color {
        monochrome ? AirlockTheme.muted : AirlockTheme.muted.opacity(0.72)
    }

    var body: some View {
        Group {
            switch kind {
            case .antigravity:
                antigravityView
            case .claudeCode:
                SVGPathShape(path: BrandSVGPaths.claudeCode)
                    .fill(
                        useMutedStyle ? mutedInk : Color(red: 217.0 / 255.0, green: 119.0 / 255.0, blue: 87.0 / 255.0),
                        style: FillStyle(eoFill: true)
                    )
            case .claudeDesktop:
                SVGPathShape(path: BrandSVGPaths.claudeStarburst)
                    .fill(
                        useMutedStyle ? mutedInk : Color(red: 217.0 / 255.0, green: 119.0 / 255.0, blue: 87.0 / 255.0)
                    )
            case .cursor:
                SVGPathShape(path: BrandSVGPaths.cursor)
                    .fill(
                        useMutedStyle ? mutedInk : AirlockTheme.ink,
                        style: FillStyle(eoFill: true)
                    )
            case .codex:
                codexView
            case .windsurf:
                SVGPathShape(path: BrandSVGPaths.windsurf)
                    .fill(
                        useMutedStyle
                            ? mutedInk
                            : Color.dynamicHex(light: 0x09B6A2, dark: 0x2DD4BF),
                        style: FillStyle(eoFill: true)
                    )
            case .openai:
                SVGPathShape(path: BrandSVGPaths.openai)
                    .fill(
                        useMutedStyle ? mutedInk : AirlockTheme.ink,
                        style: FillStyle(eoFill: true)
                    )
            case .gemini:
                geminiView
            case .zcode:
                zcodeView
            case .dsh:
                dshView
            case .generic(let raw):
                genericView(raw)
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel(kind.accessibilityLabel)
    }

    @ViewBuilder
    private var antigravityView: some View {
        let shape = SVGPathShape(path: BrandSVGPaths.antigravity)
        if useMutedStyle {
            shape.fill(mutedInk)
        } else {
            // Authentic 4-color Google Antigravity gradient mesh clipped cleanly to the official arch silhouette.
            Canvas { context, canvasSize in
                let w = canvasSize.width
                let h = canvasSize.height
                let clipPath = shape.path(in: CGRect(origin: .zero, size: canvasSize))
                context.clip(to: clipPath)

                // Base Google Blue foundation
                context.fill(
                    Path(CGRect(origin: .zero, size: canvasSize)),
                    with: .color(Color(red: 49.0 / 255.0, green: 134.0 / 255.0, blue: 1.0))
                )

                // Top-right warm red glow
                let redCenter = CGPoint(x: w * 0.80, y: h * 0.16)
                context.fill(
                    Path(CGRect(origin: .zero, size: canvasSize)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 252.0 / 255.0, green: 65.0 / 255.0, blue: 61.0 / 255.0),
                            Color(red: 252.0 / 255.0, green: 65.0 / 255.0, blue: 61.0 / 255.0, opacity: 0.0)
                        ]),
                        center: redCenter,
                        startRadius: 0,
                        endRadius: w * 0.72
                    )
                )

                // Top-left yellow highlight
                let yellowCenter = CGPoint(x: w * 0.34, y: h * 0.10)
                context.fill(
                    Path(CGRect(origin: .zero, size: canvasSize)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 251.0 / 255.0, green: 188.0 / 255.0, blue: 4.0 / 255.0),
                            Color(red: 255.0 / 255.0, green: 228.0 / 255.0, blue: 50.0 / 255.0, opacity: 0.55),
                            Color(red: 251.0 / 255.0, green: 188.0 / 255.0, blue: 4.0 / 255.0, opacity: 0.0)
                        ]),
                        center: yellowCenter,
                        startRadius: 0,
                        endRadius: w * 0.62
                    )
                )

                // Mid-left emerald green sweep
                let greenCenter = CGPoint(x: w * 0.14, y: h * 0.52)
                context.fill(
                    Path(CGRect(origin: .zero, size: canvasSize)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 0.0, green: 185.0 / 255.0, blue: 92.0 / 255.0),
                            Color(red: 0.0, green: 185.0 / 255.0, blue: 92.0 / 255.0, opacity: 0.0)
                        ]),
                        center: greenCenter,
                        startRadius: 0,
                        endRadius: w * 0.62
                    )
                )

                // Bottom-right vivid blue lift
                let blueCenter = CGPoint(x: w * 0.72, y: h * 0.86)
                context.fill(
                    Path(CGRect(origin: .zero, size: canvasSize)),
                    with: .radialGradient(
                        Gradient(colors: [
                            Color(red: 49.0 / 255.0, green: 134.0 / 255.0, blue: 1.0),
                            Color(red: 116.0 / 255.0, green: 155.0 / 255.0, blue: 1.0, opacity: 0.35),
                            Color(red: 49.0 / 255.0, green: 134.0 / 255.0, blue: 1.0, opacity: 0.0)
                        ]),
                        center: blueCenter,
                        startRadius: 0,
                        endRadius: w * 0.58
                    )
                )
            }
        }
    }

    @ViewBuilder
    private var codexView: some View {
        let shape = SVGPathShape(path: BrandSVGPaths.codex)
        if useMutedStyle {
            shape.fill(mutedInk, style: FillStyle(eoFill: true))
        } else {
            shape.fill(
                LinearGradient(
                    colors: [
                        Color(red: 177.0 / 255.0, green: 167.0 / 255.0, blue: 1.0),
                        Color(red: 122.0 / 255.0, green: 157.0 / 255.0, blue: 1.0),
                        Color(red: 57.0 / 255.0, green: 65.0 / 255.0, blue: 1.0)
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                ),
                style: FillStyle(eoFill: true)
            )
        }
    }

    @ViewBuilder
    private var geminiView: some View {
        let shape = SVGPathShape(path: BrandSVGPaths.gemini)
        if useMutedStyle {
            shape.fill(mutedInk)
        } else {
            Canvas { context, canvasSize in
                let w = canvasSize.width
                let h = canvasSize.height
                let clipPath = shape.path(in: CGRect(origin: .zero, size: canvasSize))
                context.clip(to: clipPath)

                let full = Path(CGRect(origin: .zero, size: canvasSize))
                context.fill(full, with: .color(Color(red: 49.0 / 255.0, green: 134.0 / 255.0, blue: 1.0)))
                context.fill(
                    full,
                    with: .linearGradient(
                        Gradient(colors: [
                            Color(red: 8.0 / 255.0, green: 185.0 / 255.0, blue: 98.0 / 255.0),
                            Color(red: 8.0 / 255.0, green: 185.0 / 255.0, blue: 98.0 / 255.0, opacity: 0.0)
                        ]),
                        startPoint: CGPoint(x: w * (7.0 / 24.0), y: h * (15.5 / 24.0)),
                        endPoint: CGPoint(x: w * (11.0 / 24.0), y: h * (12.0 / 24.0))
                    )
                )
                context.fill(
                    full,
                    with: .linearGradient(
                        Gradient(colors: [
                            Color(red: 249.0 / 255.0, green: 69.0 / 255.0, blue: 67.0 / 255.0),
                            Color(red: 249.0 / 255.0, green: 69.0 / 255.0, blue: 67.0 / 255.0, opacity: 0.0)
                        ]),
                        startPoint: CGPoint(x: w * (8.0 / 24.0), y: h * (5.5 / 24.0)),
                        endPoint: CGPoint(x: w * (11.5 / 24.0), y: h * (11.0 / 24.0))
                    )
                )
                context.fill(
                    full,
                    with: .linearGradient(
                        Gradient(stops: [
                            .init(color: Color(red: 250.0 / 255.0, green: 188.0 / 255.0, blue: 18.0 / 255.0), location: 0.0),
                            .init(color: Color(red: 250.0 / 255.0, green: 188.0 / 255.0, blue: 18.0 / 255.0, opacity: 0.0), location: 0.46)
                        ]),
                        startPoint: CGPoint(x: w * (3.5 / 24.0), y: h * (13.5 / 24.0)),
                        endPoint: CGPoint(x: w * (17.5 / 24.0), y: h * (12.0 / 24.0))
                    )
                )
            }
        }
    }

    private var zcodeView: some View {
        SVGPathShape(path: BrandSVGPaths.zcode)
            .fill(
                useMutedStyle
                    ? AnyShapeStyle(mutedInk)
                    : AnyShapeStyle(
                        LinearGradient(
                            colors: [
                                Color.dynamicHex(light: 0xC026D3, dark: 0xE879F9),
                                Color.dynamicHex(light: 0x7C3AED, dark: 0xA78BFA)
                            ],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    )
            )
    }

    private var dshView: some View {
        SVGPathShape(path: BrandSVGPaths.dsh)
            .fill(
                useMutedStyle
                    ? mutedInk
                    : Color.dynamicHex(light: 0x059669, dark: 0x34D399)
            )
    }

    private func genericView(_ raw: String) -> some View {
        let initial = raw.first(where: { $0.isLetter || $0.isNumber }).map { String($0).uppercased() } ?? "A"
        return Text(initial)
            .font(.system(size: max(9, size * 0.62), weight: .semibold, design: .rounded))
            .foregroundStyle(useMutedStyle ? mutedInk : AirlockTheme.ink)
    }
}

// MARK: - Framed AffectUI Agent Logo Tile

/// AffectUI elevated hairline squircle tile housing an authentic vector AI agent logo.
struct AgentLogoBadge: View {
    let agentId: String
    let active: Bool
    let size: CGFloat

    init(agentId: String, active: Bool = true, size: CGFloat = 28) {
        self.agentId = agentId
        self.active = active
        self.size = size
    }

    var body: some View {
        let kind = BrandLogoKind.resolve(agentId)
        let tileRadius = max(6.0, size * 0.26)
        let tileShape = RoundedRectangle(cornerRadius: tileRadius, style: .continuous)
        let glyphSize = floor(size * glyphScale(for: kind))

        ZStack {
            tileShape
                .fill(AirlockTheme.surface)
                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)

            BrandLogoGlyph(
                kind: kind,
                size: glyphSize,
                active: true
            )
            .opacity(active ? 1.0 : 0.72)
        }
        .frame(width: size, height: size)
        .overlay(
            tileShape.strokeBorder(
                active ? AirlockTheme.borderStrong : AirlockTheme.border,
                lineWidth: 0.5
            )
        )
    }

    private func glyphScale(for kind: BrandLogoKind) -> CGFloat {
        switch kind {
        case .codex: return 0.70
        case .claudeCode: return 0.64
        case .antigravity, .cursor, .claudeDesktop, .windsurf, .openai, .gemini:
            return 0.60
        case .zcode, .dsh, .generic:
            return 0.58
        }
    }
}

/// Overlapping micro-stack of protected AI agent logos for compact summary rows (e.g., Menu Bar Popover).
struct AgentLogoStack: View {
    let agentIds: [String]
    var maxVisible: Int = 4
    var tileSize: CGFloat = 18

    var body: some View {
        let unique = Array(deduplicated(agentIds).prefix(maxVisible))
        HStack(spacing: -5) {
            ForEach(Array(unique.enumerated()), id: \.offset) { idx, agentId in
                ZStack {
                    Circle()
                        .fill(AirlockTheme.surface)
                    BrandLogoGlyph(agentId: agentId, size: floor(tileSize * 0.62), active: true)
                }
                .frame(width: tileSize, height: tileSize)
                .overlay(
                    Circle()
                        .strokeBorder(AirlockTheme.borderStrong, lineWidth: 0.6)
                )
                .shadow(color: AirlockTheme.cardShadow, radius: 1, x: 0, y: 0.5)
                .zIndex(Double(unique.count - idx))
            }
        }
    }

    private func deduplicated(_ ids: [String]) -> [String] {
        var seen = Set<BrandLogoKind>()
        var result: [String] = []
        for id in ids {
            let kind = BrandLogoKind.resolve(id)
            if seen.insert(kind).inserted {
                result.append(id)
            }
        }
        return result
    }
}

// MARK: - SwiftUI Shape Wrapper for Normalized 24x24 Vector Paths

private struct SVGPathShape: Shape {
    let basePath: Path
    let viewBox: CGSize

    init(path: Path, viewBox: CGSize = CGSize(width: 24, height: 24)) {
        self.basePath = path
        self.viewBox = viewBox
    }

    func path(in rect: CGRect) -> Path {
        let sx = rect.width / viewBox.width
        let sy = rect.height / viewBox.height
        let scale = min(sx, sy)
        let dx = rect.minX + (rect.width - viewBox.width * scale) * 0.5
        let dy = rect.minY + (rect.height - viewBox.height * scale) * 0.5
        let transform = CGAffineTransform(translationX: dx, y: dy).scaledBy(x: scale, y: scale)
        return basePath.applying(transform)
    }
}

// MARK: - Pre-Parsed Immutable Brand Vector Paths (24x24 ViewBox)

/// Official vector paths sourced from MIT-licensed @lobehub/icons (viewBox 0 0 24 24)
/// plus custom geometric vectors for ZCode and DSH. Parsed once into immutable SwiftUI Paths.
private enum BrandSVGPaths {
    static let antigravity: Path = Path(SVGPathParser.parse(
        "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"
    ))

    static let claudeCode: Path = Path(SVGPathParser.parse(
        "M20.998 10.949H24v3.102h-3v3.028h-1.487V20H18v-2.921h-1.487V20H15v-2.921H9V20H7.488v-2.921H6V20H4.487v-2.921H3V14.05H0V10.95h3V5h17.998v5.949zM6 10.949h1.488V8.102H6v2.847zm10.51 0H18V8.102h-1.49v2.847z"
    ))

    static let claudeStarburst: Path = Path(SVGPathParser.parse(
        "M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z"
    ))

    static let cursor: Path = Path(SVGPathParser.parse(
        "M22.106 5.68L12.5.135a.998.998 0 00-.998 0L1.893 5.68a.84.84 0 00-.419.726v11.186c0 .3.16.577.42.727l9.607 5.547a.999.999 0 00.998 0l9.608-5.547a.84.84 0 00.42-.727V6.407a.84.84 0 00-.42-.726zm-.603 1.176L12.228 22.92c-.063.108-.228.064-.228-.061V12.34a.59.59 0 00-.295-.51l-9.11-5.26c-.107-.062-.063-.228.062-.228h18.55c.264 0 .428.286.296.514z"
    ))

    static let codex: Path = Path(SVGPathParser.parse(
        "M9.064 3.344a4.578 4.578 0 012.285-.312c1 .115 1.891.54 2.673 1.275.01.01.024.017.037.021a.09.09 0 00.043 0 4.55 4.55 0 013.046.275l.047.022.116.057a4.581 4.581 0 012.188 2.399c.209.51.313 1.041.315 1.595a4.24 4.24 0 01-.134 1.223.123.123 0 00.03.115c.594.607.988 1.33 1.183 2.17.289 1.425-.007 2.71-.887 3.854l-.136.166a4.548 4.548 0 01-2.201 1.388.123.123 0 00-.081.076c-.191.551-.383 1.023-.74 1.494-.9 1.187-2.222 1.846-3.711 1.838-1.187-.006-2.239-.44-3.157-1.302a.107.107 0 00-.105-.024c-.388.125-.78.143-1.204.138a4.441 4.441 0 01-1.945-.466 4.544 4.544 0 01-1.61-1.335c-.152-.202-.303-.392-.414-.617a5.81 5.81 0 01-.37-.961 4.582 4.582 0 01-.014-2.298.124.124 0 00.006-.056.085.085 0 00-.027-.048 4.467 4.467 0 01-1.034-1.651 3.896 3.896 0 01-.251-1.192 5.189 5.189 0 01.141-1.6c.337-1.112.982-1.985 1.933-2.618.212-.141.413-.251.601-.33.215-.089.43-.164.646-.227a.098.098 0 00.065-.066 4.51 4.51 0 01.829-1.615 4.535 4.535 0 011.837-1.388zm3.482 10.565a.637.637 0 000 1.272h3.636a.637.637 0 100-1.272h-3.636zM8.462 9.23a.637.637 0 00-1.106.631l1.272 2.224-1.266 2.136a.636.636 0 101.095.649l1.454-2.455a.636.636 0 00.005-.64L8.462 9.23z"
    ))

    static let windsurf: Path = Path(SVGPathParser.parse(
        "M23.78 5.004h-.228a2.187 2.187 0 00-2.18 2.196v4.912c0 .98-.804 1.775-1.76 1.775a1.818 1.818 0 01-1.472-.773L13.168 5.95a2.197 2.197 0 00-1.81-.95c-1.134 0-2.154.972-2.154 2.173v4.94c0 .98-.797 1.775-1.76 1.775-.57 0-1.136-.289-1.472-.773L.408 5.098C.282 4.918 0 5.007 0 5.228v4.284c0 .216.066.426.188.604l5.475 7.889c.324.466.8.812 1.351.938 1.377.316 2.645-.754 2.645-2.117V11.89c0-.98.787-1.775 1.76-1.775h.002c.586 0 1.135.288 1.472.773l4.972 7.163a2.15 2.15 0 001.81.95c1.158 0 2.151-.973 2.151-2.173v-4.939c0-.98.787-1.775 1.76-1.775h.194c.122 0 .22-.1.22-.222V5.225a.221.221 0 00-.22-.222z"
    ))

    static let openai: Path = Path(SVGPathParser.parse(
        "M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"
    ))

    static let gemini: Path = Path(SVGPathParser.parse(
        "M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z"
    ))

    static let zcode: Path = Path(SVGPathParser.parse(
        "M4 4.5h16a1 1 0 01.78 1.625L10.2 16.5H20a1.5 1.5 0 010 3H4a1 1 0 01-.78-1.625L13.8 7.5H4a1.5 1.5 0 010-3z"
    ))

    static let dsh: Path = Path(SVGPathParser.parse(
        "M3.3 5.3a1.25 1.25 0 011.77 0l5.6 5.6a1.25 1.25 0 010 1.77l-5.6 5.6a1.25 1.25 0 01-1.77-1.77L8.02 11.78 3.3 7.07a1.25 1.25 0 010-1.77zM12 16.25c0-.69.56-1.25 1.25-1.25h7.5a1.25 1.25 0 110 2.5h-7.5c-.69 0-1.25-.56-1.25-1.25z"
    ))
}

// MARK: - Complete SVG Path `d` Parser (W3C SVG 1.1 F.6.5 Compliant)

private enum SVGPathParser {
    static func parse(_ d: String) -> CGPath {
        let path = CGMutablePath()
        let bytes = Array(d.utf8)
        var index = 0

        var current = CGPoint.zero
        var subpathStart = CGPoint.zero
        var lastCubicControl: CGPoint?
        var lastQuadControl: CGPoint?
        var activeCommand: UInt8 = 0

        func skipSeparators() {
            while index < bytes.count {
                let c = bytes[index]
                if c == 32 || c == 9 || c == 10 || c == 13 || c == 44 { // space, tab, LF, CR, comma
                    index += 1
                } else {
                    break
                }
            }
        }

        func isLetter(_ c: UInt8) -> Bool {
            (c >= 65 && c <= 90) || (c >= 97 && c <= 122)
        }

        func hasNumber() -> Bool {
            skipSeparators()
            guard index < bytes.count else { return false }
            let c = bytes[index]
            return (c >= 48 && c <= 57) || c == 43 || c == 45 || c == 46 // 0-9, +, -, .
        }

        func readFlag() -> Bool? {
            skipSeparators()
            guard index < bytes.count else { return nil }
            let c = bytes[index]
            if c == 48 { index += 1; return false }
            if c == 49 { index += 1; return true }
            return nil
        }

        func readNumber() -> CGFloat? {
            skipSeparators()
            guard index < bytes.count else { return nil }
            let start = index

            if bytes[index] == 43 || bytes[index] == 45 { // +, -
                index += 1
            }

            var hasDigits = false
            while index < bytes.count && bytes[index] >= 48 && bytes[index] <= 57 {
                hasDigits = true
                index += 1
            }

            if index < bytes.count && bytes[index] == 46 { // .
                index += 1
                while index < bytes.count && bytes[index] >= 48 && bytes[index] <= 57 {
                    hasDigits = true
                    index += 1
                }
            }

            guard hasDigits else {
                index = start
                return nil
            }

            // Optional scientific exponent
            if index < bytes.count && (bytes[index] == 101 || bytes[index] == 69) { // e, E
                let expMark = index
                index += 1
                if index < bytes.count && (bytes[index] == 43 || bytes[index] == 45) {
                    index += 1
                }
                var expDigits = false
                while index < bytes.count && bytes[index] >= 48 && bytes[index] <= 57 {
                    expDigits = true
                    index += 1
                }
                if !expDigits {
                    index = expMark
                }
            }

            let slice = bytes[start..<index]
            guard let str = String(bytes: slice, encoding: .ascii),
                  let val = Double(str) else {
                return nil
            }
            return CGFloat(val)
        }

        while true {
            skipSeparators()
            guard index < bytes.count else { break }

            if isLetter(bytes[index]) {
                activeCommand = bytes[index]
                index += 1
            } else if activeCommand == 0 {
                break
            }

            switch activeCommand {
            case 77, 109: // M, m
                let relative = activeCommand == 109
                guard let x = readNumber(), let y = readNumber() else { break }
                let target = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.move(to: target)
                current = target
                subpathStart = target
                lastCubicControl = nil
                lastQuadControl = nil
                // Subsequent coordinate pairs after M/m are implicit L/l.
                activeCommand = relative ? 108 : 76

            case 76, 108: // L, l
                let relative = activeCommand == 108
                while hasNumber() {
                    guard let x = readNumber(), let y = readNumber() else { break }
                    let target = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    path.addLine(to: target)
                    current = target
                }
                lastCubicControl = nil
                lastQuadControl = nil

            case 72, 104: // H, h
                let relative = activeCommand == 104
                while hasNumber() {
                    guard let x = readNumber() else { break }
                    let nx = relative ? current.x + x : x
                    let target = CGPoint(x: nx, y: current.y)
                    path.addLine(to: target)
                    current = target
                }
                lastCubicControl = nil
                lastQuadControl = nil

            case 86, 118: // V, v
                let relative = activeCommand == 118
                while hasNumber() {
                    guard let y = readNumber() else { break }
                    let ny = relative ? current.y + y : y
                    let target = CGPoint(x: current.x, y: ny)
                    path.addLine(to: target)
                    current = target
                }
                lastCubicControl = nil
                lastQuadControl = nil

            case 67, 99: // C, c
                let relative = activeCommand == 99
                while hasNumber() {
                    guard let x1 = readNumber(), let y1 = readNumber(),
                          let x2 = readNumber(), let y2 = readNumber(),
                          let x = readNumber(), let y = readNumber() else { break }
                    let c1 = relative ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
                    let c2 = relative ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
                    let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    path.addCurve(to: end, control1: c1, control2: c2)
                    current = end
                    lastCubicControl = c2
                    lastQuadControl = nil
                }

            case 83, 115: // S, s
                let relative = activeCommand == 115
                while hasNumber() {
                    guard let x2 = readNumber(), let y2 = readNumber(),
                          let x = readNumber(), let y = readNumber() else { break }
                    let c1: CGPoint
                    if let prev = lastCubicControl {
                        c1 = CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
                    } else {
                        c1 = current
                    }
                    let c2 = relative ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
                    let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    path.addCurve(to: end, control1: c1, control2: c2)
                    current = end
                    lastCubicControl = c2
                    lastQuadControl = nil
                }

            case 81, 113: // Q, q
                let relative = activeCommand == 113
                while hasNumber() {
                    guard let x1 = readNumber(), let y1 = readNumber(),
                          let x = readNumber(), let y = readNumber() else { break }
                    let c1 = relative ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
                    let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    path.addQuadCurve(to: end, control: c1)
                    current = end
                    lastQuadControl = c1
                    lastCubicControl = nil
                }

            case 84, 116: // T, t
                let relative = activeCommand == 116
                while hasNumber() {
                    guard let x = readNumber(), let y = readNumber() else { break }
                    let c1: CGPoint
                    if let prev = lastQuadControl {
                        c1 = CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
                    } else {
                        c1 = current
                    }
                    let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    path.addQuadCurve(to: end, control: c1)
                    current = end
                    lastQuadControl = c1
                    lastCubicControl = nil
                }

            case 65, 97: // A, a (elliptical arc)
                let relative = activeCommand == 97
                while hasNumber() {
                    guard let rx = readNumber(), let ry = readNumber(),
                          let xAxisRotation = readNumber(),
                          let largeArc = readFlag(),
                          let sweep = readFlag(),
                          let x = readNumber(), let y = readNumber() else { break }
                    let end = relative ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                    addSVGArc(
                        to: path,
                        from: current,
                        to: end,
                        rx: rx,
                        ry: ry,
                        xAxisRotationDeg: xAxisRotation,
                        largeArc: largeArc,
                        sweep: sweep
                    )
                    current = end
                    lastCubicControl = nil
                    lastQuadControl = nil
                }

            case 90, 122: // Z, z
                path.closeSubpath()
                current = subpathStart
                lastCubicControl = nil
                lastQuadControl = nil
                activeCommand = 0

            default:
                index += 1
            }
        }

        return path.copy() ?? path
    }

    /// W3C SVG 1.1 F.6.5 / F.6.6 endpoint-to-center elliptical arc conversion into cubic Beziers.
    private static func addSVGArc(
        to path: CGMutablePath,
        from p1: CGPoint,
        to p2: CGPoint,
        rx rawRx: CGFloat,
        ry rawRy: CGFloat,
        xAxisRotationDeg: CGFloat,
        largeArc: Bool,
        sweep: Bool
    ) {
        if abs(p1.x - p2.x) < 1e-7 && abs(p1.y - p2.y) < 1e-7 {
            return
        }
        var rx = abs(rawRx)
        var ry = abs(rawRy)
        if rx < 1e-7 || ry < 1e-7 {
            path.addLine(to: p2)
            return
        }

        let phi = Double(xAxisRotationDeg) * .pi / 180.0
        let cosPhi = cos(phi)
        let sinPhi = sin(phi)

        let dx2 = Double(p1.x - p2.x) * 0.5
        let dy2 = Double(p1.y - p2.y) * 0.5
        let x1p = cosPhi * dx2 + sinPhi * dy2
        let y1p = -sinPhi * dx2 + cosPhi * dy2

        var rxD = Double(rx)
        var ryD = Double(ry)
        let lambda = (x1p * x1p) / (rxD * rxD) + (y1p * y1p) / (ryD * ryD)
        if lambda > 1.0 {
            let root = sqrt(lambda)
            rxD *= root
            ryD *= root
            rx = CGFloat(rxD)
            ry = CGFloat(ryD)
        }

        let rx2 = rxD * rxD
        let ry2 = ryD * ryD
        let x1p2 = x1p * x1p
        let y1p2 = y1p * y1p

        let num = max(0.0, rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2)
        let den = rx2 * y1p2 + ry2 * x1p2
        let factor = den > 1e-12 ? sqrt(num / den) : 0.0
        let sign = (largeArc == sweep) ? -1.0 : 1.0

        let cxp = sign * factor * (rxD * y1p / ryD)
        let cyp = sign * factor * (-ryD * x1p / rxD)

        let cx = cosPhi * cxp - sinPhi * cyp + Double(p1.x + p2.x) * 0.5
        let cy = sinPhi * cxp + cosPhi * cyp + Double(p1.y + p2.y) * 0.5

        func vectorAngle(ux: Double, uy: Double, vx: Double, vy: Double) -> Double {
            let dot = ux * vx + uy * vy
            let len = max(1e-12, sqrt(ux * ux + uy * uy) * sqrt(vx * vx + vy * vy))
            let ratio = max(-1.0, min(1.0, dot / len))
            let angle = acos(ratio)
            return (ux * vy - uy * vx) < 0 ? -angle : angle
        }

        let ux = (x1p - cxp) / rxD
        let uy = (y1p - cyp) / ryD
        let vx = (-x1p - cxp) / rxD
        let vy = (-y1p - cyp) / ryD

        let theta1 = vectorAngle(ux: 1.0, uy: 0.0, vx: ux, vy: uy)
        var deltaTheta = vectorAngle(ux: ux, uy: uy, vx: vx, vy: vy)
        if !sweep && deltaTheta > 0 {
            deltaTheta -= 2.0 * .pi
        } else if sweep && deltaTheta < 0 {
            deltaTheta += 2.0 * .pi
        }

        let segments = max(1, Int(ceil(abs(deltaTheta) / (.pi * 0.5))))
        let step = deltaTheta / Double(segments)
        let alpha = (4.0 / 3.0) * tan(step * 0.25)

        func mapPoint(angle: Double) -> CGPoint {
            let ex = rxD * cos(angle)
            let ey = ryD * sin(angle)
            return CGPoint(
                x: CGFloat(cosPhi * ex - sinPhi * ey + cx),
                y: CGFloat(sinPhi * ex + cosPhi * ey + cy)
            )
        }

        func mapTangent(angle: Double) -> CGPoint {
            let tx = -rxD * sin(angle)
            let ty = ryD * cos(angle)
            return CGPoint(
                x: CGFloat(cosPhi * tx - sinPhi * ty),
                y: CGFloat(sinPhi * tx + cosPhi * ty)
            )
        }

        for seg in 0..<segments {
            let a1 = theta1 + Double(seg) * step
            let a2 = a1 + step
            let start = mapPoint(angle: a1)
            let end = mapPoint(angle: a2)
            let t1 = mapTangent(angle: a1)
            let t2 = mapTangent(angle: a2)
            let c1 = CGPoint(x: start.x + CGFloat(alpha) * t1.x, y: start.y + CGFloat(alpha) * t1.y)
            let c2 = CGPoint(x: end.x - CGFloat(alpha) * t2.x, y: end.y - CGFloat(alpha) * t2.y)
            path.addCurve(to: end, control1: c1, control2: c2)
        }
    }
}
