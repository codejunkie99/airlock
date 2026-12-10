import SwiftUI

// MARK: - AffectUI Motion 1: Drifting Radial Grid Background (/motion/grid-background)

/// Fine hairline architectural grid that drifts gently diagonally and fades cleanly
/// out toward the edges via a radial mask, with an ease-out reveal on appear.
struct AffectGridBackground: View {
    var spacing: CGFloat = 44
    var driftSeconds: Double = 9.0

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @State private var revealed = false

    var body: some View {
        let lineColor = colorScheme == .dark
            ? Color.white.opacity(0.048)
            : Color.black.opacity(0.045)

        Group {
            if reduceMotion || AirlockTheme.isStaticPreview {
                gridCanvas(phase: 0, lineColor: lineColor)
            } else {
                TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                    let t = timeline.date.timeIntervalSinceReferenceDate
                    let phase = (t.truncatingRemainder(dividingBy: driftSeconds)) / driftSeconds
                    gridCanvas(phase: phase, lineColor: lineColor)
                }
            }
        }
        .mask(
            RadialGradient(
                stops: [
                    .init(color: .white, location: 0.0),
                    .init(color: .white.opacity(0.85), location: 0.45),
                    .init(color: .clear, location: 0.88)
                ],
                center: UnitPoint(x: 0.5, y: 0.36),
                startRadius: 20,
                endRadius: 520
            )
            .scaleEffect((revealed || reduceMotion || AirlockTheme.isStaticPreview) ? 1.0 : 0.35)
            .opacity((revealed || reduceMotion || AirlockTheme.isStaticPreview) ? 1.0 : 0.0)
        )
        .allowsHitTesting(false)
        .onAppear {
            guard !reduceMotion && !AirlockTheme.isStaticPreview else {
                revealed = true
                return
            }
            withAnimation(.timingCurve(0.22, 1.0, 0.36, 1.0, duration: 1.3)) {
                revealed = true
            }
        }
    }

    private func gridCanvas(phase: Double, lineColor: Color) -> some View {
        Canvas { context, size in
            let dx = -CGFloat(phase) * spacing
            let dy = CGFloat(phase) * spacing
            var path = Path()

            var x = dx.truncatingRemainder(dividingBy: spacing)
            while x <= size.width + spacing {
                path.move(to: CGPoint(x: x, y: 0))
                path.addLine(to: CGPoint(x: x, y: size.height))
                x += spacing
            }

            var y = dy.truncatingRemainder(dividingBy: spacing)
            while y <= size.height + spacing {
                path.move(to: CGPoint(x: 0, y: y))
                path.addLine(to: CGPoint(x: size.width, y: y))
                y += spacing
            }

            context.stroke(path, with: .color(lineColor), lineWidth: 0.5)
        }
    }
}

// MARK: - AffectUI Motion 2: Odometer Number Ticker (/motion/number-ticker)

/// Odometer-style rolling number ticker. Every digit sits on its own vertical 0-9 reel
/// and rolls smoothly with quartic ease-out (`1 - (1 - t)^4`) when entering or changing.
struct AffectNumberTicker: View {
    let text: String
    var fontSize: CGFloat = 34
    var weight: Font.Weight = .semibold
    var color: Color = AirlockTheme.ink
    var delay: Double = 0.08
    var duration: Double = 0.90

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var settled = false

    private struct Token: Identifiable {
        let id: String
        let char: Character
        let digit: Int?
        let digitPositionFromRight: Int
    }

    private var tokens: [Token] {
        let chars = Array(text)
        var dIdx = 0
        var sIdx = 0
        var out: [Token] = []
        out.reserveCapacity(chars.count)
        for ch in chars.reversed() {
            if let d = ch.wholeNumberValue {
                out.append(Token(id: "d\(dIdx)", char: ch, digit: d, digitPositionFromRight: dIdx))
                dIdx += 1
            } else {
                out.append(Token(id: "s\(sIdx)_\(ch)", char: ch, digit: nil, digitPositionFromRight: 0))
                sIdx += 1
            }
        }
        return out.reversed()
    }

    var body: some View {
        let lineHeight = ceil(fontSize * 1.18)
        let shouldInstant = reduceMotion || AirlockTheme.isStaticPreview

        HStack(spacing: 0) {
            ForEach(tokens) { tok in
                if let digit = tok.digit {
                    OdometerDigitReel(
                        targetDigit: (shouldInstant || settled) ? digit : 0,
                        fontSize: fontSize,
                        lineHeight: lineHeight,
                        weight: weight,
                        color: color,
                        duration: shouldInstant ? 0 : (duration + Double(tok.digitPositionFromRight) * 0.055),
                        delay: shouldInstant ? 0 : delay
                    )
                } else {
                    Text(String(tok.char))
                        .font(.system(size: fontSize, weight: weight))
                        .tracking(-0.7)
                        .foregroundStyle(color)
                        .frame(height: lineHeight, alignment: .center)
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .onAppear {
            if shouldInstant {
                settled = true
            } else {
                DispatchQueue.main.async {
                    settled = true
                }
            }
        }
    }
}

private struct OdometerDigitReel: View {
    let targetDigit: Int
    let fontSize: CGFloat
    let lineHeight: CGFloat
    let weight: Font.Weight
    let color: Color
    let duration: Double
    let delay: Double

    var body: some View {
        let clamped = max(0, min(9, targetDigit))
        ZStack(alignment: .top) {
            // Invisible single-digit spacer gives crisp tabular cell width
            Text("8")
                .font(.system(size: fontSize, weight: weight))
                .monospacedDigit()
                .hidden()
                .frame(height: lineHeight)

            VStack(spacing: 0) {
                ForEach(0..<10, id: \.self) { n in
                    Text("\(n)")
                        .font(.system(size: fontSize, weight: weight))
                        .monospacedDigit()
                        .foregroundStyle(color)
                        .frame(height: lineHeight, alignment: .center)
                }
            }
            .offset(y: -CGFloat(clamped) * lineHeight)
            .animation(
                duration > 0
                    ? .timingCurve(0.22, 1.0, 0.36, 1.0, duration: duration).delay(delay)
                    : nil,
                value: clamped
            )
        }
        .frame(height: lineHeight, alignment: .top)
        .clipped()
        .alignmentGuide(.lastTextBaseline) { d in d[.bottom] - (lineHeight * 0.16) }
        .alignmentGuide(.firstTextBaseline) { d in d[.bottom] - (lineHeight * 0.16) }
    }
}

// MARK: - AffectUI Motion 3: Text Reveal (/motion/text-reveal)

/// Word-by-word rise-out-of-blur headline reveal (`cubic-bezier(0.2, 0.7, 0.2, 1)`).
struct AffectTextReveal: View {
    let text: String
    var fontSize: CGFloat = 24
    var weight: Font.Weight = .semibold
    var color: Color = AirlockTheme.ink
    var staggerSeconds: Double = 0.036
    var duration: Double = 0.52

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var shown = false

    private var words: [String] {
        text.split(separator: " ", omittingEmptySubsequences: true).map(String.init)
    }

    var body: some View {
        let instant = reduceMotion || AirlockTheme.isStaticPreview
        let visible = instant || shown

        AffectWordFlowLayout(horizontalSpacing: 5.5, verticalSpacing: 2) {
            ForEach(Array(words.enumerated()), id: \.offset) { idx, word in
                Text(word)
                    .font(.system(size: fontSize, weight: weight))
                    .tracking(-0.45)
                    .foregroundStyle(color)
                    .opacity(visible ? 1.0 : 0.0)
                    .blur(radius: visible ? 0 : 4.5)
                    .offset(y: visible ? 0 : 7)
                    .animation(
                        instant
                            ? nil
                            : .timingCurve(0.2, 0.7, 0.2, 1.0, duration: duration)
                                .delay(Double(idx) * staggerSeconds),
                        value: visible
                    )
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .onAppear {
            if instant {
                shown = true
            } else {
                shown = false
                DispatchQueue.main.async {
                    shown = true
                }
            }
        }
    }
}

private struct AffectWordFlowLayout: Layout {
    let horizontalSpacing: CGFloat
    let verticalSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var totalWidth: CGFloat = 0

        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > 0 && x + sz.width > maxWidth {
                totalWidth = max(totalWidth, x - horizontalSpacing)
                x = 0
                y += lineHeight + verticalSpacing
                lineHeight = 0
            }
            x += sz.width + horizontalSpacing
            lineHeight = max(lineHeight, sz.height)
        }
        totalWidth = max(totalWidth, max(0, x - horizontalSpacing))
        return CGSize(width: min(maxWidth, totalWidth), height: y + lineHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var lineHeight: CGFloat = 0

        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > bounds.minX && x + sz.width > bounds.maxX + 0.5 {
                x = bounds.minX
                y += lineHeight + verticalSpacing
                lineHeight = 0
            }
            sub.place(at: CGPoint(x: x, y: y), anchor: .topLeading, proposal: ProposedViewSize(sz))
            x += sz.width + horizontalSpacing
            lineHeight = max(lineHeight, sz.height)
        }
    }
}

// MARK: - AffectUI Motion 4: Shimmer Text & Skeleton Loader (/motion/shimmer-loader)

/// Luminous sweeping highlight across scanning/thinking copy (`2.0s` linear sweep).
struct AffectShimmerText: View {
    let text: String
    var fontSize: CGFloat = 13
    var weight: Font.Weight = .medium
    var duration: Double = 2.0

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let baseText = Text(text)
            .font(.system(size: fontSize, weight: weight))
            .tracking(-0.08)

        if reduceMotion || AirlockTheme.isStaticPreview {
            baseText.foregroundStyle(AirlockTheme.muted)
        } else {
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let progress = (t.truncatingRemainder(dividingBy: duration)) / duration
                let center = -0.35 + progress * 1.7
                baseText
                    .foregroundStyle(AirlockTheme.muted)
                    .overlay {
                        GeometryReader { geo in
                            LinearGradient(
                                stops: [
                                    .init(color: .clear, location: max(0, center - 0.22)),
                                    .init(color: AirlockTheme.ink, location: min(1, max(0, center))),
                                    .init(color: .clear, location: min(1, center + 0.22))
                                ],
                                startPoint: .leading,
                                endPoint: .trailing
                            )
                            .frame(width: geo.size.width, height: geo.size.height)
                            .mask(baseText)
                        }
                    }
            }
        }
    }
}

/// Diagonal light-sweep skeleton placeholder block (`2.2s` linear sweep).
struct AffectSkeletonBlock: View {
    var width: CGFloat? = nil
    var height: CGFloat = 12
    var cornerRadius: CGFloat = 6

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let glowColor = colorScheme == .dark
            ? Color.white.opacity(0.08)
            : Color.white.opacity(0.82)

        Group {
            if reduceMotion || AirlockTheme.isStaticPreview {
                shape.fill(AirlockTheme.trayBg)
            } else {
                TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                    let t = timeline.date.timeIntervalSinceReferenceDate
                    let progress = (t.truncatingRemainder(dividingBy: 2.2)) / 2.2
                    let band = -0.4 + progress * 1.8
                    shape
                        .fill(AirlockTheme.trayBg)
                        .overlay {
                            LinearGradient(
                                stops: [
                                    .init(color: .clear, location: max(0, band - 0.24)),
                                    .init(color: glowColor, location: min(1, max(0, band))),
                                    .init(color: .clear, location: min(1, band + 0.24))
                                ],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                            .clipShape(shape)
                        }
                }
            }
        }
        .frame(width: width, height: height)
        .frame(maxWidth: width == nil ? .infinity : nil)
    }
}
