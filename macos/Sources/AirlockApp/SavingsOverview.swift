import SwiftUI

extension View {
    func dashboardCard() -> some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        return self
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(AirlockTheme.surface, in: shape)
            .overlay(shape.strokeBorder(AirlockTheme.border, lineWidth: 0.75))
    }
}

extension AirlockStatusPayload {
    /// Firewall events from the agent the overview shows, or every agent for All Tools.
    var overviewAudit: [AuditEvent] {
        guard let agent = snapshot.clientFilter else { return audit }
        return audit.filter { $0.client == agent }
    }

    var activityPoints: [SparkPoint] {
        let audit = overviewAudit
        let buckets = snapshot.buckets
        guard let first = buckets.first, let last = buckets.last,
              buckets.contains(where: { $0.events > 0 || $0.commands > 0 || $0.bytesSaved > 0 || $0.sentB > 0 }) else {
            return []
        }
        let values = buckets.map { b -> Double in
            let kb = (Double(b.bytesSaved) + Double(b.sentB)) / 1024.0
            return kb > 0 ? kb : Double(max(b.commands, b.events))
        }
        let maxVal = values.max() ?? 0
        let peakIdx = maxVal > 0 ? values.firstIndex(of: maxVal) : nil
        let span = last.date.timeIntervalSince(first.date)
        let format: Date.FormatStyle = span < 172800
            ? .dateTime.hour().minute()
            : .dateTime.month(.abbreviated).day()

        return buckets.enumerated().map { idx, bucket in
            let matching = audit.filter { $0.ts >= bucket.startMs && $0.ts <= bucket.endMs }
            let tone: SoftTone? = {
                if matching.contains(where: \.isBlocked) {
                    return .danger
                }
                if matching.contains(where: { $0.action.lowercased() == "redacted" }) {
                    return .warning
                }
                if bucket.failures > 0 {
                    return .warning
                }
                if matching.contains(where: { $0.action.lowercased() == "approved" }) {
                    return .success
                }
                if idx == peakIdx {
                    return .info
                }
                return nil
            }()

            let label = "\(AirlockFormat.compactCount(bucket.commands)) cmds · \(Formatters.compactBytes(bucket.bytesSaved)) trimmed"
            return SparkPoint(
                id: "\(bucket.id)",
                date: bucket.date,
                value: values[idx],
                label: label,
                detail: bucket.date.formatted(format),
                tone: tone
            )
        }
    }
}

struct SavingsOverview: View {
    let totals: MeasuredTotals
    let amount: String
    let points: [SparkPoint]
    let window: String

    @Environment(\.airlockContentWidth) private var width
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered: SparkPoint?

    private var compact: Bool { width < 542 }
    private var bytes: Double { Double(totals.bytesSaved) + Double(totals.sentB) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if compact {
                VStack(alignment: .leading, spacing: 12) {
                    savings
                    metrics
                }
            } else {
                HStack(spacing: 12) {
                    savings
                    Spacer(minLength: 0)
                    metrics
                }
            }
            HStack {
                Text("Activity Recap").font(AirlockType.cardTitle.font)
                Spacer(minLength: 10)
                Text(hovered?.label ?? AirlockFormat.plural(totals.commands, singular: "command"))
                    .font(AirlockType.detail.font)
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
            }
            .padding(.top, 14)
            ActivitySparklineView(points: points, height: compact ? 88 : 106) {
                hovered = $0
            }
            .accessibilityLabel("Activity during \(window)")
            .accessibilityValue(AirlockFormat.plural(totals.commands, singular: "command"))
            .padding(.horizontal, -7)
            .padding(.top, 3)
            .onChange(of: window) { _, _ in hovered = nil }
            ActivityTimeAxis(points: points, intervals: compact ? 4 : 6)
                .padding(.top, 3)
        }
        .monospacedDigit()
        .padding(.horizontal, compact ? 13 : 16)
        .padding(.top, 13)
        .padding(.bottom, 11)
        .dashboardCard()
    }

    private var savings: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("Est. Saved").font(AirlockType.body.font).foregroundStyle(AirlockTheme.muted)
            Text(amount)
                .font(.system(size: compact ? 27 : 31, weight: .semibold))
                .tracking(-0.85)
                .contentTransition(reduceMotion ? .identity : .numericText())
                .animation(reduceMotion ? nil : AirlockMotion.calm, value: amount)
                .lineLimit(1)
                .minimumScaleFactor(0.62)
            Text("\(Formatters.compactTokens(totals.estTokensSaved)) tokens saved")
                .font(AirlockType.detail.font)
                .foregroundStyle(AirlockTheme.muted)
                .lineLimit(1)
        }
        .help(AirlockFormat.plural(totals.estTokensSaved, singular: "token") + " saved")
    }

    private var metrics: some View {
        HStack(spacing: 0) {
            let trimmed = bytes > 0 ? Int((Double(totals.bytesSaved) * 100 / bytes).rounded()) : 0
            metric("Compression", String(format: "%.1f×", totals.compressionRatio))
                .help("\(trimmed)% trimmed · \(totals.medianMs) ms median")
            metric("Secrets Scrubbed", AirlockFormat.compactCount(totals.secretsRedacted))
                .help(AirlockFormat.plural(totals.secretsRedacted, singular: "secret") + " scrubbed")
            metric("Threats Stopped", AirlockFormat.compactCount(totals.threatsBlocked))
                .help(AirlockFormat.plural(totals.threatsBlocked, singular: "threat") + " stopped")
        }
        .frame(maxWidth: compact ? .infinity : min(408, width * 0.61))
    }

    private func metric(_ title: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(AirlockType.detail.font)
                .foregroundStyle(AirlockTheme.muted)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
            Text(value)
                .font(AirlockType.heroMetric.font)
                .tracking(-0.3)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .padding(.leading, compact ? 8 : 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .leading) { Divider() }
    }
}

struct ActivityTimeAxis: View {
    let points: [SparkPoint]
    let intervals: Int

    var body: some View {
        if let start = points.first?.date, let end = points.last?.date, end > start {
            let span = end.timeIntervalSince(start)
            let divisions = min(intervals, max(1, points.count - 1))
            let format: Date.FormatStyle = span < 172800
                ? .dateTime.hour().minute()
                : (span > 15552000 ? .dateTime.month(.abbreviated).year(.twoDigits) : .dateTime.month(.abbreviated).day())
            HStack(spacing: 2) {
                ForEach(0...divisions, id: \.self) { index in
                    if index > 0 { Spacer(minLength: 0) }
                    Text(start.addingTimeInterval(span * Double(index) / Double(divisions)), format: format)
                }
            }
            .font(.system(size: 11))
            .foregroundStyle(AirlockTheme.muted)
            .lineLimit(1)
        }
    }
}

struct ContextSplit: View {
    let slices: [TickSlice]
    let openAudit: () -> Void
    @State private var hovered: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text("Context & Firewall Split")
                    .airlockType(.cardTitle)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                Spacer(minLength: 2)
                Button(action: openAudit) {
                    HStack(spacing: 4) {
                        Text("Audit Log")
                        Image(systemName: "arrow.up.right")
                    }
                }
                .font(.system(size: 11.5, weight: .medium))
                .buttonStyle(.link)
                .fixedSize()
            }
            .frame(height: 22)

            GeometryReader { geometry in
                let visible = slices.filter { $0.value > 0 }
                let sum = visible.reduce(0.0) { $0 + $1.value }
                let usable = max(0, geometry.size.width - CGFloat(max(0, visible.count - 1)) * 3)
                HStack(spacing: 3) {
                    ForEach(visible) { slice in
                        Rectangle()
                            .fill(slice.color)
                            .frame(width: usable * slice.value / max(sum, 1))
                            .opacity(hovered == nil || hovered == slice.id ? 1 : 0.28)
                            .onHover { hovered = $0 ? slice.id : nil }
                            .help("\(slice.label) · \(slice.formattedValue)")
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                .background(visible.isEmpty ? AirlockTheme.trayBg : Color.clear)
                .clipShape(RoundedRectangle(cornerRadius: 4))
            }
            .frame(height: 8)
            .padding(.top, 14)
            .padding(.bottom, 12)

            ForEach(slices) { slice in
                HStack(spacing: 10) {
                    Circle().fill(slice.color).frame(width: 7, height: 7)
                    Text(slice.label).foregroundStyle(AirlockTheme.muted)
                    Spacer()
                    Text(slice.formattedValue)
                        .fontWeight(.semibold)
                        .monospacedDigit()
                }
                .font(AirlockType.body.font)
                .frame(height: 29)
                .contentShape(Rectangle())
                .onHover { hovered = $0 ? slice.id : nil }
            }
        }
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .dashboardCard()
    }
}
