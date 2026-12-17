import SwiftUI

enum WorkspaceRoute: Identifiable {
    case all
    case project(ProjectRow)

    var id: String {
        switch self {
        case .all: return "list"
        case .project(let row): return "project:\(row.id)"
        }
    }
}

struct WorkspaceRowButton: View {
    let row: ProjectRow
    var historical = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: "folder")
                    .font(.system(size: 13))
                    .foregroundStyle(SoftTone.info.ink)
                    .frame(width: 26, height: 26)
                    .background(AirlockTheme.hoverBg, in: RoundedRectangle(cornerRadius: 7))
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: historical ? row.project : row.displayTitle)
                        .font(AirlockType.bodyMedium.font)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Text(row.events == 0 ? "No commands in this period" : "\(AirlockFormat.compactCount(row.commands)) cmds · \(row.avgMs) ms avg")
                        .font(AirlockType.detail.font)
                        .foregroundStyle(AirlockTheme.muted)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(Formatters.compactBytes(row.bytesSaved))
                    .font(.system(size: 12, weight: .semibold))
                    .monospacedDigit()
                    .fixedSize()
                Image(systemName: "chevron.right")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(AirlockTheme.muted)
            }
            .tactileRow(horizontal: 4, vertical: 8, interactive: true)
        }
        .buttonStyle(TactilePressButtonStyle())
        .help("View \(row.project) activity")
    }
}

struct WorkspaceBrowser: View {
    @ObservedObject var appState: AppState
    let route: WorkspaceRoute
    let openFence: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var query = ""
    @State private var selection: ProjectRow?
    @State private var historical = false

    private var rows: [ProjectRow] {
        historical ? appState.workspaceHistory : appState.projects
    }

    private var filteredProjects: [ProjectRow] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return rows.filter { $0.matches(term) }
    }

    private var project: ProjectRow? {
        let selected: ProjectRow?
        switch route {
        case .all: selected = selection
        case .project(let row): selected = row
        }
        guard let selected else { return nil }
        return rows.first { $0.id == selected.id } ?? selected
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                if selection != nil {
                    Button { selection = nil } label: {
                        Image(systemName: "chevron.left")
                    }
                    .accessibilityLabel("All workspaces")
                    .buttonStyle(QuietSecondaryButtonStyle(ghost: true, iconOnly: true))
                }
                Text(project.map { historical ? $0.project : $0.displayTitle } ?? "Workspaces")
                    .airlockType(.panelTitle)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(project?.project ?? "Workspaces")
                Spacer()
                if let project, !historical {
                    let pinned = appState.pinnedProjects.contains(project.id)
                    let title = pinned ? "Unpin project" : "Pin project"
                    Button { appState.togglePin(project.id) } label: {
                        Image(systemName: pinned ? "pin.fill" : "pin")
                            .frame(width: 22, height: 22)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(title)
                    .help(title)
                }
                SoftBadge(appState.windowLabel, tone: .neutral, bordered: true)
                    .fixedSize()
            }
            if let project {
                VStack(spacing: 10) {
                    detail("Commands", AirlockFormat.groupedInt(project.commands))
                    detail("Trimmed", Formatters.compactBytes(project.bytesSaved))
                    detail("Sent", Formatters.compactBytes(project.sentB))
                    detail("Average time", "\(project.avgMs) ms")
                    detail("Failure rate", String(format: "%.1f%%", project.failPct))
                }
                .padding(12)
                .background(AirlockTheme.surface, in: RoundedRectangle(cornerRadius: 12))
                Text("Usage is grouped by the recorded folder name. Check the full path in Workspace Fence before changing access.")
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                TraySegmentedControl(
                    options: [
                        TraySegmentedOption(value: false, label: "Workspaces (\(appState.projects.count))"),
                        TraySegmentedOption(value: true, label: "History (\(appState.workspaceHistory.count))")
                    ],
                    selection: historical,
                    controlHeight: 24,
                    equalWidth: true
                ) { tab in
                    historical = tab
                    query = ""
                }
                searchField
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(Array(filteredProjects.enumerated()), id: \.element.id) { index, row in
                            if index > 0 { GroupDivider(leadingInset: 39) }
                            WorkspaceRowButton(row: row, historical: historical) { selection = row }
                        }
                        if filteredProjects.isEmpty {
                            let empty = historical ? "No activity for this period" : appState.workspaceMessage
                            Text(rows.isEmpty ? empty : "No matching workspaces")
                                .airlockType(.detail)
                                .padding(.vertical, 32)
                        }
                    }
                    .padding(.horizontal, 6)
                }
                .frame(height: 184)
            }
            HStack(spacing: 8) {
                Button("Manage Workspace Fence", action: openFence)
                    .buttonStyle(.link)
                Spacer()
                if let project, !historical, appState.isAddedWorkspace(project.id) {
                    Button("Remove") {
                        appState.removeWorkspace(project.id)
                        if case .project = route { dismiss() } else { selection = nil }
                    }
                    .buttonStyle(QuietSecondaryButtonStyle(destructive: true))
                    .fixedSize()
                } else if project == nil {
                    Button(action: appState.chooseWorkspaceFolders) {
                        Label("Add Folder…", systemImage: "plus")
                    }
                    .buttonStyle(QuietSecondaryButtonStyle())
                    .fixedSize()
                    .help("Add a project folder your agents work in")
                }
                Button("Done") { dismiss() }
                    .buttonStyle(BeveledPrimaryButtonStyle())
                    .keyboardShortcut(.defaultAction)
                    .fixedSize()
            }
        }
        .animation(reduceMotion ? nil : AirlockMotion.quick, value: selection?.id)
        .controlSize(.small)
        .padding(18)
        .frame(width: 416)
        .background(AirlockTheme.windowBg)
        .onExitCommand { dismiss() }
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(AirlockTheme.placeholder)
            TextField(historical ? "Filter recorded folders" : "Filter workspaces", text: $query)
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .foregroundStyle(AirlockTheme.ink)
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(AirlockTheme.placeholder)
                }
                .buttonStyle(TactilePressButtonStyle())
                .help("Clear filter")
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(AirlockTheme.surface)
                .shadow(color: AirlockTheme.cardShadow, radius: 1.5, x: 0, y: 0.75)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
        )
    }

    private func detail(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label).airlockType(.detail)
            Spacer()
            Text(value).font(AirlockType.bodyMedium.font).monospacedDigit()
        }
    }
}
