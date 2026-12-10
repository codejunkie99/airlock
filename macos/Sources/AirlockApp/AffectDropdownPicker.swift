import AppKit
import QuartzCore
import SwiftUI

// MARK: - AffectUI Dropdown Option Model

enum DropdownLeadingIcon: Hashable, Sendable {
    case brandLogo(String)
    case systemImage(String)
    case none
}

struct AffectDropdownOption<Value: Hashable>: Identifiable {
    let value: Value
    let title: String
    let trailingDetail: String?
    let icon: DropdownLeadingIcon

    var id: Value { value }

    init(
        value: Value,
        title: String,
        trailingDetail: String? = nil,
        icon: DropdownLeadingIcon = .none
    ) {
        self.value = value
        self.title = title
        self.trailingDetail = trailingDetail
        self.icon = icon
    }
}

enum DropdownHorizontalAlignment {
    case leading
    case trailing
}

// MARK: - Reusable AffectUI Dropdown Picker

/// Custom anchored AffectUI dropdown backed by a borderless child `NSPanel` so menus
/// never clip inside `ScrollView`s, avoid macOS translucent glass bleed-through, render
/// vector brand logos and aligned tabular pricing columns, and support keyboard navigation.
struct AffectDropdownPicker<Value: Hashable, TriggerLabel: View>: View {
    let options: [AffectDropdownOption<Value>]
    let selection: Value
    var controlHeight: CGFloat = 29
    var cornerRadius: CGFloat = 7
    var menuMinWidth: CGFloat = 218
    var alignment: DropdownHorizontalAlignment = .trailing
    let onSelect: (Value) -> Void
    @ViewBuilder let label: (_ isOpen: Bool) -> TriggerLabel

    @State private var anchorView: NSView?
    @StateObject private var controller = DropdownPanelController()

    var body: some View {
        Button {
            toggleDropdown()
        } label: {
            label(controller.isPresented)
        }
        .buttonStyle(QuietSecondaryButtonStyle(controlHeight: controlHeight, cornerRadius: cornerRadius))
        .overlay(
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .strokeBorder(
                    controller.isPresented ? AirlockTheme.borderStrong : Color.clear,
                    lineWidth: 0.75
                )
                .allowsHitTesting(false)
        )
        .background(
            DropdownAnchorView { view in
                if anchorView !== view {
                    anchorView = view
                }
            }
        )
        .onDisappear {
            controller.dismiss(animated: false)
        }
    }

    private func toggleDropdown() {
        if controller.isPresented {
            controller.dismiss(animated: true)
            return
        }
        guard let anchorView else { return }

        let initialIndex = options.firstIndex(where: { $0.value == selection }) ?? 0
        controller.present(
            from: anchorView,
            alignment: alignment,
            itemCount: options.count,
            initialHighlightIndex: initialIndex,
            onCommitHighlight: { idx in
                guard idx >= 0, idx < options.count else { return }
                let chosen = options[idx].value
                controller.dismiss(animated: true)
                onSelect(chosen)
            },
            content: { state, opensUpward in
                AffectDropdownMenuCard(
                    options: options,
                    selection: selection,
                    menuMinWidth: menuMinWidth,
                    opensUpward: opensUpward,
                    alignment: alignment,
                    keyboardState: state,
                    onChoose: { value in
                        controller.dismiss(animated: true)
                        onSelect(value)
                    }
                )
            }
        )
    }
}

// MARK: - Tool-Wise Pricing Picker (Shared by Overview & Settings)

struct PricingModelPicker: View {
    let selectedPreset: String
    var liveTools: [ToolPricingEntry] = []
    var controlHeight: CGFloat = 29
    var compactTrigger: Bool = true
    let onSelect: (String) -> Void

    private var dropdownOptions: [AffectDropdownOption<String>] {
        PricingModelOption.resolvedOptions(from: liveTools).map { opt in
            AffectDropdownOption(
                value: opt.id,
                title: opt.name,
                trailingDetail: opt.rateLabel,
                icon: opt.icon
            )
        }
    }

    var body: some View {
        let active = PricingModelOption.resolve(selectedPreset, liveTools: liveTools)

        AffectDropdownPicker(
            options: dropdownOptions,
            selection: active.id,
            controlHeight: controlHeight,
            cornerRadius: 7,
            menuMinWidth: 236,
            alignment: .trailing,
            onSelect: onSelect
        ) { isOpen in
            HStack(spacing: 6) {
                triggerIcon(active.icon)

                ZStack(alignment: .leading) {
                    // Reserve width for the widest tool label so switching presets never shifts the header
                    Text(compactTrigger ? "Claude Code · $3.00/M" : "Claude Desktop · $3.00/M")
                        .font(.system(size: 12, weight: .medium))
                        .tracking(-0.08)
                        .monospacedDigit()
                        .lineLimit(1)
                        .hidden()
                        .accessibilityHidden(true)

                    HStack(spacing: 4) {
                        Text(compactTrigger ? active.shortName : active.name)
                            .font(.system(size: 12, weight: .medium))
                            .tracking(-0.08)
                            .foregroundStyle(AirlockTheme.ink)
                            .lineLimit(1)
                        Text("·")
                            .font(.system(size: 11.5))
                            .foregroundStyle(AirlockTheme.placeholder)
                        Text(active.rateLabel)
                            .font(.system(size: 11.5, weight: .regular))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                    }
                }

                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(isOpen ? AirlockTheme.ink : AirlockTheme.muted)
            }
        }
        .fixedSize()
        .accessibilityLabel("Token pricing tool: \(active.name) \(active.rateLabel)")
    }

    @ViewBuilder
    private func triggerIcon(_ icon: DropdownLeadingIcon) -> some View {
        switch icon {
        case .brandLogo(let agentId):
            BrandLogoGlyph(agentId: agentId, size: 13)
        case .systemImage(let name):
            Image(systemName: name)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(AirlockTheme.ink.opacity(0.85))
                .frame(width: 13, height: 13)
        case .none:
            EmptyView()
        }
    }
}

// MARK: - Dropdown Card Content

@MainActor
private final class DropdownKeyboardState: ObservableObject {
    @Published var highlightedIndex: Int?
    init(highlightedIndex: Int?) {
        self.highlightedIndex = highlightedIndex
    }
}

struct AffectDropdownMenuCard<Value: Hashable>: View {
    let options: [AffectDropdownOption<Value>]
    let selection: Value
    let menuMinWidth: CGFloat
    let opensUpward: Bool
    let alignment: DropdownHorizontalAlignment
    @ObservedObject private var keyboardState: DropdownKeyboardState
    let onChoose: (Value) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var appeared = false

    fileprivate init(
        options: [AffectDropdownOption<Value>],
        selection: Value,
        menuMinWidth: CGFloat,
        opensUpward: Bool,
        alignment: DropdownHorizontalAlignment,
        keyboardState: DropdownKeyboardState,
        onChoose: @escaping (Value) -> Void
    ) {
        self.options = options
        self.selection = selection
        self.menuMinWidth = menuMinWidth
        self.opensUpward = opensUpward
        self.alignment = alignment
        self.keyboardState = keyboardState
        self.onChoose = onChoose
    }

    /// Preview-only initializer for deterministic visual snapshots.
    init(
        previewOptions: [AffectDropdownOption<Value>],
        selection: Value,
        menuMinWidth: CGFloat = 236
    ) {
        self.options = previewOptions
        self.selection = selection
        self.menuMinWidth = menuMinWidth
        self.opensUpward = false
        self.alignment = .trailing
        self.keyboardState = DropdownKeyboardState(highlightedIndex: nil)
        self.onChoose = { _ in }
    }

    private var originAnchor: UnitPoint {
        switch (opensUpward, alignment) {
        case (false, .leading): return .topLeading
        case (false, .trailing): return .topTrailing
        case (true, .leading): return .bottomLeading
        case (true, .trailing): return .bottomTrailing
        }
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let isVisible = AirlockTheme.isStaticPreview || appeared

        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(options.enumerated()), id: \.element.id) { index, option in
                let isSelected = option.value == selection
                let isHighlighted = keyboardState.highlightedIndex == index

                Button {
                    onChoose(option.value)
                } label: {
                    HStack(spacing: 8) {
                        leadingIconView(option.icon, selected: isSelected)

                        Text(option.title)
                            .font(.system(size: 12.5, weight: isSelected ? .medium : .regular))
                            .tracking(-0.08)
                            .foregroundStyle(AirlockTheme.ink)
                            .lineLimit(1)

                        Spacer(minLength: 14)

                        if let detail = option.trailingDetail {
                            Text(detail)
                                .font(.system(size: 11.5, weight: .regular, design: .monospaced))
                                .monospacedDigit()
                                .foregroundStyle(isSelected ? AirlockTheme.ink.opacity(0.85) : AirlockTheme.muted)
                                .lineLimit(1)
                                .fixedSize()
                        }

                        Image(systemName: "checkmark")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(AirlockTheme.ink)
                            .frame(width: 14)
                            .opacity(isSelected ? 1 : 0)
                    }
                    .padding(.horizontal, 9)
                    .frame(height: 30)
                    .frame(minWidth: menuMinWidth, alignment: .leading)
                    .background(
                        RoundedRectangle(cornerRadius: 6.5, style: .continuous)
                            .fill(
                                isHighlighted
                                    ? AirlockTheme.hoverBg
                                    : (isSelected ? AirlockTheme.trayBg.opacity(0.7) : Color.clear)
                            )
                    )
                    .contentShape(RoundedRectangle(cornerRadius: 6.5, style: .continuous))
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.985))
                .onHover { hovering in
                    if hovering {
                        keyboardState.highlightedIndex = index
                    } else if keyboardState.highlightedIndex == index {
                        keyboardState.highlightedIndex = nil
                    }
                }
            }
        }
        .padding(5)
        .background(
            shape
                .fill(AirlockTheme.overlay)
                .shadow(color: AirlockTheme.overlayTightShadow, radius: 4, x: 0, y: 2)
                .shadow(color: AirlockTheme.overlayShadow, radius: 16, x: 0, y: 8)
        )
        .overlay(
            shape.strokeBorder(AirlockTheme.border, lineWidth: 0.5)
        )
        .scaleEffect(isVisible ? 1.0 : 0.96, anchor: originAnchor)
        .opacity(isVisible ? 1.0 : 0.0)
        .onAppear {
            guard !AirlockTheme.isStaticPreview else {
                appeared = true
                return
            }
            let anim = AirlockMotion.resolve(
                .timingCurve(0.23, 1.0, 0.32, 1.0, duration: 0.16),
                reduceMotion: reduceMotion
            )
            withAnimation(anim) {
                appeared = true
            }
        }
    }

    @ViewBuilder
    private func leadingIconView(_ icon: DropdownLeadingIcon, selected: Bool) -> some View {
        switch icon {
        case .brandLogo(let agentId):
            BrandLogoGlyph(agentId: agentId, size: 14)
                .frame(width: 16, height: 16)
        case .systemImage(let name):
            Image(systemName: name)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(selected ? AirlockTheme.ink : AirlockTheme.muted)
                .frame(width: 16, height: 16)
        case .none:
            EmptyView()
        }
    }
}

// MARK: - AppKit Anchor & Floating Child Panel Controller

private struct DropdownAnchorView: NSViewRepresentable {
    let onResolve: (NSView) -> Void

    func makeNSView(context: Context) -> NSView {
        let view = NSView(frame: .zero)
        DispatchQueue.main.async {
            onResolve(view)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        DispatchQueue.main.async {
            onResolve(nsView)
        }
    }
}

private final class DropdownFloatingPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

@MainActor
private final class DropdownPanelController: ObservableObject {
    private static let shadowPadding: CGFloat = 20
    private static let verticalGap: CGFloat = 5

    @Published private(set) var isPresented = false

    private var panel: DropdownFloatingPanel?
    private weak var parentWindow: NSWindow?
    private weak var anchorView: NSView?
    private var localMouseMonitor: Any?
    private var localKeyMonitor: Any?
    private var localScrollMonitor: Any?
    private var notificationObservers: [NSObjectProtocol] = []
    private var dismissTask: Task<Void, Never>?

    func present<Content: View>(
        from anchorView: NSView,
        alignment: DropdownHorizontalAlignment,
        itemCount: Int,
        initialHighlightIndex: Int,
        onCommitHighlight: @escaping (Int) -> Void,
        @ViewBuilder content: (_ keyboardState: DropdownKeyboardState, _ opensUpward: Bool) -> Content
    ) {
        dismiss(animated: false)
        guard let parentWindow = anchorView.window else { return }

        self.parentWindow = parentWindow
        self.anchorView = anchorView

        let anchorRectInWindow = anchorView.convert(anchorView.bounds, to: nil)
        let anchorRectOnScreen = parentWindow.convertToScreen(anchorRectInWindow)
        let screenFrame = (parentWindow.screen ?? NSScreen.main)?.visibleFrame
            ?? NSRect(x: 0, y: 0, width: 1440, height: 900)

        let keyboardState = DropdownKeyboardState(highlightedIndex: initialHighlightIndex)

        // First measure with downward placement to know whether we need to flip upward
        let probeHost = NSHostingView(
            rootView: content(keyboardState, false).padding(Self.shadowPadding)
        )
        probeHost.layoutSubtreeIfNeeded()
        let panelSize = probeHost.fittingSize
        let cardHeight = panelSize.height - (Self.shadowPadding * 2)
        let cardWidth = panelSize.width - (Self.shadowPadding * 2)

        let spaceBelow = anchorRectOnScreen.minY - screenFrame.minY
        let spaceAbove = screenFrame.maxY - anchorRectOnScreen.maxY
        let opensUpward = spaceBelow < (cardHeight + Self.verticalGap + 12) && spaceAbove > spaceBelow

        let finalHost: NSHostingView<AnyView>
        if opensUpward {
            finalHost = NSHostingView(
                rootView: AnyView(content(keyboardState, true).padding(Self.shadowPadding))
            )
            finalHost.layoutSubtreeIfNeeded()
        } else {
            finalHost = NSHostingView(
                rootView: AnyView(content(keyboardState, false).padding(Self.shadowPadding))
            )
            finalHost.layoutSubtreeIfNeeded()
        }

        let desiredCardX: CGFloat = switch alignment {
        case .leading:
            anchorRectOnScreen.minX
        case .trailing:
            anchorRectOnScreen.maxX - cardWidth
        }
        let clampedCardX = min(
            max(desiredCardX, screenFrame.minX + 8),
            max(screenFrame.minX + 8, screenFrame.maxX - cardWidth - 8)
        )

        let cardY: CGFloat = opensUpward
            ? anchorRectOnScreen.maxY + Self.verticalGap
            : anchorRectOnScreen.minY - Self.verticalGap - cardHeight
        let clampedCardY = min(
            max(cardY, screenFrame.minY + 8),
            max(screenFrame.minY + 8, screenFrame.maxY - cardHeight - 8)
        )

        let panelOrigin = NSPoint(
            x: clampedCardX - Self.shadowPadding,
            y: clampedCardY - Self.shadowPadding
        )
        let frame = NSRect(origin: panelOrigin, size: panelSize)
        finalHost.frame = NSRect(origin: .zero, size: panelSize)

        let panel = DropdownFloatingPanel(
            contentRect: frame,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.contentView = finalHost
        panel.appearance = parentWindow.effectiveAppearance
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = parentWindow.level
        panel.collectionBehavior = [.transient, .ignoresCycle]
        panel.alphaValue = 1.0

        self.panel = panel
        parentWindow.addChildWindow(panel, ordered: .above)
        panel.orderFront(nil)
        isPresented = true

        installMonitors(
            parentWindow: parentWindow,
            panel: panel,
            anchorView: anchorView,
            itemCount: itemCount,
            keyboardState: keyboardState,
            onCommitHighlight: onCommitHighlight
        )
    }

    func dismiss(animated: Bool) {
        dismissTask?.cancel()
        dismissTask = nil
        teardownMonitors()

        guard let currentPanel = panel else {
            isPresented = false
            return
        }

        isPresented = false
        let currentParent = parentWindow
        self.panel = nil
        self.parentWindow = nil
        self.anchorView = nil

        if !animated {
            currentParent?.removeChildWindow(currentPanel)
            currentPanel.orderOut(nil)
            return
        }

        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        let duration: TimeInterval = reduceMotion ? 0.05 : 0.10
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = duration
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            currentPanel.animator().alphaValue = 0.0
        }
        dismissTask = Task { [weak currentParent, weak currentPanel] in
            try? await Task.sleep(for: .milliseconds(reduceMotion ? 55 : 105))
            guard !Task.isCancelled, let currentPanel else { return }
            currentParent?.removeChildWindow(currentPanel)
            currentPanel.orderOut(nil)
        }
    }

    private func installMonitors(
        parentWindow: NSWindow,
        panel: DropdownFloatingPanel,
        anchorView: NSView,
        itemCount: Int,
        keyboardState: DropdownKeyboardState,
        onCommitHighlight: @escaping (Int) -> Void
    ) {
        localMouseMonitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self, weak panel, weak anchorView] event in
            guard let self, let panel else { return event }
            if event.window === panel {
                return event
            }
            // If clicking the trigger button again, swallow the click after dismissing so it doesn't immediately reopen.
            if let anchorView, event.window === anchorView.window {
                let ptInAnchor = anchorView.convert(event.locationInWindow, from: nil)
                if anchorView.bounds.contains(ptInAnchor) {
                    self.dismiss(animated: true)
                    return nil
                }
            }
            self.dismiss(animated: true)
            return event
        }

        localScrollMonitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel]) { [weak self, weak panel] event in
            guard let self, let panel else { return event }
            if event.window !== panel {
                self.dismiss(animated: false)
            }
            return event
        }

        localKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown]) { [weak self] event in
            guard let self else { return event }
            switch event.keyCode {
            case 53: // Escape
                self.dismiss(animated: true)
                return nil
            case 125: // Down arrow
                guard itemCount > 0 else { return nil }
                let next = ((keyboardState.highlightedIndex ?? -1) + 1) % itemCount
                keyboardState.highlightedIndex = next
                return nil
            case 126: // Up arrow
                guard itemCount > 0 else { return nil }
                let prev = ((keyboardState.highlightedIndex ?? 0) - 1 + itemCount) % itemCount
                keyboardState.highlightedIndex = prev
                return nil
            case 36, 76: // Return / keypad Enter
                if let idx = keyboardState.highlightedIndex {
                    onCommitHighlight(idx)
                    return nil
                }
                self.dismiss(animated: true)
                return nil
            default:
                return event
            }
        }

        let center = NotificationCenter.default
        let names: [(Notification.Name, AnyObject?)] = [
            (NSWindow.didResignKeyNotification, parentWindow),
            (NSWindow.willMoveNotification, parentWindow),
            (NSWindow.didResizeNotification, parentWindow),
            (NSApplication.didResignActiveNotification, NSApp)
        ]
        notificationObservers = names.map { name, obj in
            center.addObserver(forName: name, object: obj, queue: .main) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.dismiss(animated: false)
                }
            }
        }
    }

    private func teardownMonitors() {
        if let m = localMouseMonitor {
            NSEvent.removeMonitor(m)
            localMouseMonitor = nil
        }
        if let m = localKeyMonitor {
            NSEvent.removeMonitor(m)
            localKeyMonitor = nil
        }
        if let m = localScrollMonitor {
            NSEvent.removeMonitor(m)
            localScrollMonitor = nil
        }
        for obs in notificationObservers {
            NotificationCenter.default.removeObserver(obs)
        }
        notificationObservers.removeAll()
    }

    deinit {
        if let m = localMouseMonitor { NSEvent.removeMonitor(m) }
        if let m = localKeyMonitor { NSEvent.removeMonitor(m) }
        if let m = localScrollMonitor { NSEvent.removeMonitor(m) }
        for obs in notificationObservers {
            NotificationCenter.default.removeObserver(obs)
        }
    }
}
