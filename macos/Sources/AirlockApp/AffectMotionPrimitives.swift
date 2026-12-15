import SwiftUI

struct OnboardingGrid: View {
    var body: some View {
        Canvas { context, size in
            var path = Path()
            for x in stride(from: CGFloat.zero, through: size.width, by: 44) {
                path.move(to: CGPoint(x: x, y: 0))
                path.addLine(to: CGPoint(x: x, y: size.height))
            }
            for y in stride(from: CGFloat.zero, through: size.height, by: 44) {
                path.move(to: CGPoint(x: 0, y: y))
                path.addLine(to: CGPoint(x: size.width, y: y))
            }
            context.stroke(path, with: .color(.primary.opacity(0.045)), lineWidth: 0.5)
        }
        .mask(RadialGradient(colors: [.white, .clear], center: .center, startRadius: 20, endRadius: 510))
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct UsageMetric: View {
    let text: String
    let fontSize: CGFloat
    let weight: Font.Weight
    let color: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Text(text)
            .font(.system(size: fontSize, weight: weight))
            .foregroundStyle(color)
            .monospacedDigit()
            .lineLimit(1)
            .minimumScaleFactor(0.75)
            .contentTransition(reduceMotion ? .identity : .numericText())
            .animation(reduceMotion ? nil : AirlockMotion.calm, value: text)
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
