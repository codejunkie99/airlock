import AppKit

/// The pixel mascot drawn in the menu bar. Its face shows the protection mode.
/// The grid matches assets/tray/tray-*.svg: one cell is one point (two pixels on Retina).
enum TrayMascotIcon {
    enum Face: Hashable {
        case active, strict, readOnly, paused, approval
    }

    private static let body = [
        "......######......",
        "....##########....",
        "...############...",
        "..##############..",
        "..##############..",
        "..##############..",
        "..##############..",
        "##################",
        "##################",
        "##.############.##",
        "...############...",
        "...##..####..##...",
        "...##..####..##...",
    ]

    private struct Cell: Hashable {
        let x: Int
        let y: Int
    }

    private static func rect(_ x: Int, _ y: Int, _ w: Int, _ h: Int) -> [Cell] {
        (x..<(x + w)).flatMap { i in (y..<(y + h)).map { Cell(x: i, y: $0) } }
    }

    /// Cells cut out of the body (eyes, mouth) and cells put back (eye shine, brows).
    private static func features(_ face: Face) -> (cut: [Cell], fill: [Cell]) {
        let l = 4, r = 11
        switch face {
        case .active:
            return (rect(l, 3, 3, 3) + rect(r, 3, 3, 3) + [Cell(x: 7, y: 7), Cell(x: 10, y: 7), Cell(x: 8, y: 8), Cell(x: 9, y: 8)],
                    [Cell(x: l + 2, y: 3), Cell(x: r + 2, y: 3)])
        case .strict:
            return (rect(l, 4, 3, 2) + rect(r, 4, 3, 2) + rect(7, 8, 4, 1),
                    [Cell(x: l + 2, y: 4), Cell(x: r, y: 4)])
        case .readOnly:
            return (rect(l, 3, 3, 3) + rect(r, 3, 3, 3) + rect(7, 8, 4, 1),
                    [Cell(x: l + 2, y: 3), Cell(x: r + 2, y: 3)])
        case .paused:
            return (rect(l, 5, 3, 1) + rect(r, 5, 3, 1) + [Cell(x: 8, y: 8), Cell(x: 9, y: 8)], [])
        case .approval:
            return (rect(l, 2, 3, 4) + rect(r, 2, 3, 4) + rect(8, 7, 2, 2),
                    [Cell(x: l + 2, y: 2), Cell(x: r + 2, y: 2)])
        }
    }

    @MainActor private static var cache: [Face: NSImage] = [:]

    /// A template image for every mode, so macOS tints it for the menu bar.
    /// The approval face is amber instead, so a waiting command stands out.
    @MainActor
    static func image(_ face: Face) -> NSImage {
        if let cached = cache[face] { return cached }
        let rows = body.map { Array($0) }
        var filled = Set<Cell>()
        for (y, row) in rows.enumerated() {
            for (x, char) in row.enumerated() where char == "#" { filled.insert(Cell(x: x, y: y)) }
        }
        let (cut, fill) = features(face)
        filled.subtract(cut)
        filled.formUnion(fill)

        let width = rows[0].count, height = rows.count
        let template = face != .approval
        let image = NSImage(size: NSSize(width: width, height: height), flipped: true) { _ in
            (template ? NSColor.black : NSColor(srgbRed: 0.961, green: 0.620, blue: 0.043, alpha: 1)).setFill()
            for cell in filled {
                NSRect(x: cell.x, y: cell.y, width: 1, height: 1).fill()
            }
            return true
        }
        image.isTemplate = template
        image.accessibilityDescription = "tokenmaxx"
        cache[face] = image
        return image
    }
}
