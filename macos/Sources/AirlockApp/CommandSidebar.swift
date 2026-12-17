import AppKit
import SwiftUI

struct SidebarVisibility {
    var collapsed = false
    private(set) var compact = false
    private(set) var overlayPresented = false

    var isVisible: Bool { compact ? overlayPresented : !collapsed }

    mutating func setCompact(_ compact: Bool) {
        self.compact = compact
        overlayPresented = false
    }

    mutating func toggle() {
        if compact { overlayPresented.toggle() } else { collapsed.toggle() }
    }

    mutating func dismissOverlay() { overlayPresented = false }
}

enum SidebarMetrics {
    static let defaultWidth: CGFloat = 208
    static let minimumWidth: CGFloat = 168
    static let maximumWidth: CGFloat = 320
    static let inlineThreshold: CGFloat = 768
    static let margin: CGFloat = 6
    static let inset: CGFloat = 8
    static let iconWidth: CGFloat = 18
    static let gap: CGFloat = 8
    static let height: CGFloat = 28
    static let projectHeight: CGFloat = 24
    static let projectLabel = Color.dynamicHex(light: 0x494949, dark: 0xC9C9C9)

    static let surface = Color.dynamicHex(light: 0xF6F6F6, dark: 0x212121)
    static let foreground = Color.dynamicHex(light: 0x333333, dark: 0xD4D4D4)
    static let secondary = Color.dynamicHex(light: 0x707070, dark: 0xA0A0A0)
    static let selection = Color.dynamicHex(light: 0xE5E5E5, dark: 0x323232)
}

struct SidebarDivider: View {
    let width: CGFloat
    let maximum: CGFloat
    @Binding var temporary: CGFloat?
    let save: (CGFloat) -> Void
    @State private var origin: CGFloat?

    private func clamped(_ value: CGFloat) -> CGFloat {
        min(max(SidebarMetrics.minimumWidth, value.rounded()), maximum)
    }

    var body: some View {
        Color.clear
            .frame(width: 7)
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                switch phase {
                case .active: NSCursor.resizeLeftRight.set()
                case .ended: NSCursor.arrow.set()
                }
            }
            .onTapGesture(count: 2) { save(SidebarMetrics.defaultWidth) }
            .gesture(DragGesture(minimumDistance: 2, coordinateSpace: .global)
                .onChanged { drag in
                    let start = origin ?? width
                    origin = start
                    temporary = clamped(start + drag.translation.width)
                }
                .onEnded { _ in
                    if let temporary { save(temporary) }
                    origin = nil
                    temporary = nil
                }
            )
            .help("Drag to resize the sidebar. Double-click to reset.")
            .accessibilityElement()
            .accessibilityLabel("Sidebar width")
            .accessibilityValue("\(Int(width)) points")
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: save(clamped(width + 12))
                case .decrement: save(clamped(width - 12))
                @unknown default: break
                }
            }
    }
}

private enum ProjectOrder: String, CaseIterable {
    case activity = "Most commands"
    case name = "Name"
    case savings = "Most saved"

    func precedes(_ lhs: ProjectRow, _ rhs: ProjectRow) -> Bool {
        switch self {
        case .activity where lhs.commands != rhs.commands: return lhs.commands > rhs.commands
        case .savings where lhs.bytesSaved != rhs.bytesSaved: return lhs.bytesSaved > rhs.bytesSaved
        default: return lhs.project.localizedStandardCompare(rhs.project) == .orderedAscending
        }
    }
}

struct SidebarProjects {
    fileprivate var order: ProjectOrder = .activity
    fileprivate var expanded = Set<String>()
}

private struct ProjectList {
    let pinned: [ProjectRow]
    let visible: [ProjectRow]
    private let ambiguousTitles: Set<String>

    init(rows: [ProjectRow], pins: [String], state: SidebarProjects, query: String?) {
        // Different folders can produce the same title, e.g. web-app and web_app.
        let groups = Dictionary(grouping: rows) { $0.displayTitle.lowercased() }
        ambiguousTitles = Set(groups.compactMap { $0.value.count > 1 ? $0.key : nil })

        pinned = query == nil ? pins.compactMap { id in rows.first { $0.id == id } } : []
        let pinnedIDs = Set(pinned.map(\.id))
        let term = query?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        visible = rows.filter { !pinnedIDs.contains($0.id) && $0.matches(term) }
            .sorted(by: state.order.precedes)
    }

    func title(for row: ProjectRow) -> String {
        let title = row.displayTitle
        return ambiguousTitles.contains(title.lowercased()) ? row.project : title
    }

    func contains(_ id: String) -> Bool {
        pinned.contains { $0.id == id } || visible.contains { $0.id == id }
    }
}

@MainActor
final class ProjectSearch: ObservableObject {
    @Published var query: String?
    fileprivate weak var host: NSView?
    fileprivate let field = NSTextField()

    var isActive: Bool { query != nil }

    func begin() {
        guard let host, let window = host.window else { return }
        if !isActive { query = "" }
        if field.superview !== host {
            field.frame = host.bounds
            host.addSubview(field)
        }
        window.makeFirstResponder(field)
        field.selectText(nil)
    }

    func end() {
        guard isActive else { return }
        if field.currentEditor() != nil { field.window?.makeFirstResponder(nil) }
        field.removeFromSuperview()
        field.stringValue = ""
        query = nil
    }
}

private struct ProjectSearchField: NSViewRepresentable {
    let search: ProjectSearch
    let submit: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSView {
        let host = NSView()
        let field = search.field
        field.font = .systemFont(ofSize: 12.5)
        field.isBezeled = false
        field.drawsBackground = false
        field.usesSingleLineMode = true
        field.focusRingType = .none
        field.placeholderString = "Find project"
        field.setAccessibilityLabel("Find project")
        field.autoresizingMask = [.width, .height]
        field.delegate = context.coordinator
        search.host = host
        return host
    }

    func updateNSView(_ host: NSView, context: Context) {
        context.coordinator.parent = self
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: ProjectSearchField
        init(_ parent: ProjectSearchField) { self.parent = parent }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSTextField else { return }
            parent.search.query = field.stringValue
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
            switch command {
            case #selector(NSResponder.cancelOperation(_:)): parent.search.end()
            case #selector(NSResponder.insertNewline(_:)): parent.submit()
            default: return false
            }
            return true
        }
    }
}

struct CommandSidebar: View {
    @ObservedObject var appState: AppState
    @Binding var projectState: SidebarProjects
    @ObservedObject var search: ProjectSearch
    let findProject: () -> Void
    let open: (WorkspaceRoute) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var projects: ProjectList {
        ProjectList(rows: appState.projects, pins: appState.pinnedProjects, state: projectState, query: search.query)
    }

    private var animation: Animation? { reduceMotion ? nil : .smooth(duration: 0.18) }

    var body: some View {
        let list = projects
        let inProject = appState.history.current.auditProject.map {
            projectState.expanded.contains($0) && list.contains($0)
        } ?? false
        VStack(alignment: .leading, spacing: 0) {
            header
                .frame(height: 26)
                .padding(.top, 8)
                .padding(.bottom, 8)

            // Keep the host mounted so ⌘F can focus the editor before the next key event.
            searchField
                .padding(.horizontal, 3)
                .padding(.bottom, 7)
                .frame(height: search.isActive ? 31 : 0)
                .opacity(search.isActive ? 1 : 0)
                .allowsHitTesting(search.isActive)

            VStack(spacing: 1) {
                ForEach(CommandTab.primaryTabs) { tab in
                    navigationRow(tab, inProject: inProject)
                }
            }

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    projectList(list)
                }
                .padding(.bottom, 4)
            }
            .id(search.query)
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .padding(.top, 16)

            navigationRow(.settings).padding(.vertical, 4)
            status
        }
        .font(.system(size: 12.5))
        .foregroundStyle(SidebarMetrics.foreground)
        .padding(.horizontal, SidebarMetrics.margin)
        .onChange(of: appState.history.current.auditProject, initial: true) { _, name in
            guard let name else { return }
            projectState.expanded.insert(name)
        }
    }

    private var header: some View {
        HStack(spacing: 1) {
            HStack(spacing: 6) {
                if let icon = NSImage(named: "AppIcon") {
                    Image(nsImage: icon)
                        .resizable()
                        .frame(width: 20, height: 20)
                        .accessibilityHidden(true)
                } else {
                    ApertureEmblem(size: 18, accent: AirlockTheme.accent)
                        .accessibilityHidden(true)
                }
                Text("tokenmaxx")
                    .font(.system(size: 15, weight: .semibold))
                    .tracking(-0.3)
                    .lineLimit(1)
                    .minimumScaleFactor(0.84)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("tokenmaxx")
            .accessibilityAddTraits(.isHeader)

            Spacer(minLength: 0)

            Menu {
                Picker("Sort projects by", selection: $projectState.order) {
                    ForEach(ProjectOrder.allCases, id: \.self) { value in
                        Text(value.rawValue).tag(value)
                    }
                }
                .pickerStyle(.inline)
            } label: {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.system(size: 13))
                    .frame(width: 24, height: 25)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(SidebarRowStyle())
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Sort projects")
            .accessibilityLabel("Sort projects")

            Button(action: findProject) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 13))
                    .frame(width: 24, height: 25)
                    .contentShape(Rectangle())
            }
            .buttonStyle(SidebarRowStyle(selected: search.isActive))
            .help("Find project (⌘F)")
            .accessibilityLabel("Find project")

            Button(action: appState.chooseWorkspaceFolders) {
                Image(systemName: "plus")
                    .font(.system(size: 13))
                    .frame(width: 24, height: 25)
                    .contentShape(Rectangle())
            }
            .buttonStyle(SidebarRowStyle())
            .help("Add workspace")
            .accessibilityLabel("Add workspace")
        }
        .padding(.leading, 7)
        .padding(.trailing, 2)
    }

    private var searchField: some View {
        HStack(spacing: 4) {
            ProjectSearchField(search: search) {
                if let project = projects.visible.first { open(.project(project)) }
            }
            .frame(height: 16)
            if search.isActive {
                Button(action: search.end) { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close search")
            }
        }
        .padding(.horizontal, 6)
        .frame(height: 24)
        .background(SidebarMetrics.selection, in: RoundedRectangle(cornerRadius: 6))
    }

    private func icon(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 13, weight: .regular))
            .frame(width: SidebarMetrics.iconWidth)
    }

    private func select(_ tab: CommandTab) {
        appState.requestedTab = tab
        appState.dismissSidebarOverlay()
    }

    private func navigationRow(_ tab: CommandTab, inProject: Bool = false) -> some View {
        let selected = appState.requestedTab == tab && !inProject
        let count = appState.approvalQueue.count + (appState.activeApproval == nil ? 0 : 1)
        let showBadge = tab == .firewall && count > 0
        return Button { select(tab) } label: {
            HStack(spacing: SidebarMetrics.gap) {
                icon(tab.icon)
                Text(tab.rawValue).lineLimit(1)
                Spacer(minLength: 0)
                if showBadge { SoftBadge(tone: .warning, size: .sm, count: count) }
            }
            .padding(.horizontal, SidebarMetrics.inset)
            .frame(maxWidth: .infinity, alignment: .leading)
            .frame(height: SidebarMetrics.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(SidebarRowStyle(selected: selected))
        .help(tab.rawValue)
        .accessibilityLabel(tab.rawValue)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func heading(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11.5, weight: .medium))
            .foregroundStyle(SidebarMetrics.secondary)
            .padding(.horizontal, SidebarMetrics.inset)
            .frame(height: 22)
            .fixedSize()
            .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder
    private func projectList(_ list: ProjectList) -> some View {
        if !list.pinned.isEmpty {
            HStack(spacing: 0) {
                heading("Pinned")
                if list.visible.isEmpty {
                    Spacer(minLength: 0)
                    Button("View all") { open(.all) }
                        .buttonStyle(.plain)
                        .font(.system(size: 11))
                        .foregroundStyle(SidebarMetrics.secondary)
                        .padding(.trailing, SidebarMetrics.inset)
                        .accessibilityLabel("All projects")
                }
            }
            ForEach(list.pinned) { projectGroup($0, title: list.title(for: $0)) }
        }
        if !list.visible.isEmpty || list.pinned.isEmpty {
            Button { open(.all) } label: { heading("Projects") }
                .buttonStyle(.plain)
                .accessibilityLabel("Connected projects")
                .help("Connected projects and history")
                .padding(.top, list.pinned.isEmpty ? 0 : 12)
        }
        if list.visible.isEmpty && list.pinned.isEmpty {
            Text(appState.projects.isEmpty ? appState.workspaceMessage : "No matches")
                .font(.system(size: 11))
                .foregroundStyle(SidebarMetrics.secondary)
                .padding(.horizontal, SidebarMetrics.inset)
        }
        ForEach(list.visible) { projectGroup($0, title: list.title(for: $0)) }
    }

    @ViewBuilder
    private func projectGroup(_ row: ProjectRow, title: String) -> some View {
        let isOpen = projectState.expanded.contains(row.id)
        let pinned = appState.pinnedProjects.contains(row.id)
        let toggle = {
            withAnimation(animation) {
                if isOpen { projectState.expanded.remove(row.id) } else { projectState.expanded.insert(row.id) }
            }
        }
        HStack(spacing: 0) {
            Button(action: toggle) {
                Image(systemName: pinned ? "pin" : "folder")
                    .symbolVariant(isOpen ? .fill : .none)
                    .font(.system(size: 11.5, weight: .regular))
                    .foregroundStyle(SidebarMetrics.secondary)
                    .frame(width: SidebarMetrics.iconWidth)
                    .padding(.leading, SidebarMetrics.inset)
                    .padding(.trailing, SidebarMetrics.gap)
                    .frame(height: SidebarMetrics.projectHeight)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel((isOpen ? "Collapse " : "Expand ") + title)
            .help(isOpen ? "Collapse project" : "Expand project")
            Button { open(.project(row)) } label: {
                Text(verbatim: title)
                    .font(.system(size: 12.5, weight: .light))
                    .foregroundStyle(SidebarMetrics.projectLabel)
                    .lineLimit(search.isActive || isOpen ? 2 : 1)
                    .truncationMode(.tail)
                    .multilineTextAlignment(.leading)
                    .padding(.vertical, 3)
                    .padding(.trailing, SidebarMetrics.inset)
                    .frame(maxWidth: .infinity, minHeight: SidebarMetrics.projectHeight, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(row.project)
            .accessibilityLabel("Open workspace \(title)")
        }
        .modifier(SidebarHighlight(selected: false))
        .contextMenu {
            Button(pinned ? "Unpin project" : "Pin project") { appState.togglePin(row.id) }
            Button(isOpen ? "Collapse project" : "Expand project", action: toggle)
            Button("Show audit log") { showAudit(row) }
            if appState.isAddedWorkspace(row.id) {
                Divider()
                Button("Remove workspace") { appState.removeWorkspace(row.id) }
            }
        }

        if isOpen {
            projectLink("Usage summary", selected: false) { open(.project(row)) }
            projectLink("Audit log", selected: appState.history.current.auditProject == row.id) { showAudit(row) }
        }
    }

    private func projectLink(_ label: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 11.5))
                .foregroundStyle(selected ? Color.primary : SidebarMetrics.secondary)
                .lineLimit(1)
                .padding(.leading, SidebarMetrics.inset + SidebarMetrics.iconWidth + SidebarMetrics.gap)
                .frame(maxWidth: .infinity, minHeight: SidebarMetrics.projectHeight, alignment: .leading)
                .overlay(alignment: .leading) {
                    Rectangle()
                        .fill(SidebarMetrics.secondary.opacity(0.3))
                        .frame(width: 1)
                        .padding(.leading, SidebarMetrics.inset + SidebarMetrics.iconWidth / 2)
                }
                .contentShape(Rectangle())
        }
        .buttonStyle(SidebarRowStyle(selected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func showAudit(_ row: ProjectRow) {
        projectState.expanded.insert(row.id)
        appState.history.visit(.vault, auditProject: row.id)
        appState.dismissSidebarOverlay()
    }

    private var status: some View {
        let pending = appState.activeApproval != nil
        let offline = appState.statusUnavailable || appState.status?.hudConnected == false
        let connecting = appState.status == nil && !appState.statusUnavailable
        let tone: SoftTone = pending ? .warning : (offline ? .danger : AirlockTheme.tone(for: appState.policy.mode))
        let label = connecting ? "Connecting…" : (pending ? "Approval pending" : (offline ? "Offline" : appState.policy.mode.displayName))
        return HStack(spacing: SidebarMetrics.gap) {
            icon(pending ? "shield.lefthalf.filled" : "checkmark.shield")
                .foregroundStyle(connecting ? SidebarMetrics.secondary : tone.ink)
            Text(label)
                .font(.system(size: 11.5))
                .lineLimit(1)
                .minimumScaleFactor(0.9)
        }
        .padding(.horizontal, SidebarMetrics.inset)
        .frame(height: 30)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .help("tokenmaxx \(appState.status?.version ?? "") · \(label)")
    }
}

private struct SidebarRowStyle: ButtonStyle {
    var selected = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.75 : 1)
            .modifier(SidebarHighlight(selected: selected))
    }
}

private struct SidebarHighlight: ViewModifier {
    let selected: Bool
    @State private var hovered = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content
            .foregroundStyle(selected ? Color.primary : SidebarMetrics.foreground)
            .background(
                selected ? SidebarMetrics.selection : (hovered ? Color.primary.opacity(0.055) : Color.clear),
                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
            )
            .animation(reduceMotion ? nil : AirlockMotion.hover, value: hovered)
            .onHover { hovered = $0 }
    }
}
