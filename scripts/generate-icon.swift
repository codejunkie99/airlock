#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

guard CommandLine.arguments.count >= 2 else {
    fputs("Usage: generate-icon.swift <output-icns-path>\n", stderr)
    exit(1)
}

let outputIcns = URL(fileURLWithPath: CommandLine.arguments[1])
let tmpDir = FileManager.default.temporaryDirectory
    .appendingPathComponent("AirlockIcon_\(ProcessInfo.processInfo.processIdentifier).iconset", isDirectory: true)
try? FileManager.default.removeItem(at: tmpDir)
try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)

func renderIcon(pixels: Int) -> Data {
    let size = CGFloat(pixels)
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    guard let ctx = CGContext(
        data: nil,
        width: pixels,
        height: pixels,
        bitsPerComponent: 8,
        bytesPerRow: pixels * 4,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        fatalError("Failed to create CGContext")
    }

    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high

    func hex(_ rgb: UInt32, _ alpha: CGFloat = 1) -> CGColor {
        CGColor(colorSpace: colorSpace, components: [
            CGFloat((rgb >> 16) & 0xFF) / 255, CGFloat((rgb >> 8) & 0xFF) / 255, CGFloat(rgb & 0xFF) / 255, alpha,
        ])!
    }

    // 1. Native macOS squircle inset (~8.5% padding)
    let inset = size * 0.085
    let rect = CGRect(x: inset, y: inset, width: size - inset * 2, height: size - inset * 2)
    let cornerRadius = rect.width * 0.225
    let squircle = CGPath(roundedRect: rect, cornerWidth: cornerRadius, cornerHeight: cornerRadius, transform: nil)

    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -size * 0.012), blur: size * 0.03, color: hex(0x254681, 0.28))
    ctx.addPath(squircle)
    ctx.setFillColor(hex(0xEEF4FD))
    ctx.fillPath()
    ctx.restoreGState()

    // 2. The website's pale blue field.
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.clip()
    let field = [hex(0xF7FAFF), hex(0xE6EFFD), hex(0xD9E7FC)] as CFArray
    if let gradient = CGGradient(colorsSpace: colorSpace, colors: field, locations: [0, 0.55, 1]) {
        ctx.drawLinearGradient(gradient, start: CGPoint(x: rect.minX, y: rect.maxY), end: CGPoint(x: rect.maxX, y: rect.minY), options: [])
    }

    // 3. Sparkles around the mascot, as on the website hero. Too small to read below 64 px.
    if pixels >= 64 {
        func plus(_ x: CGFloat, _ y: CGFloat, _ arm: CGFloat, _ color: CGColor) {
            let c = CGPoint(x: rect.minX + rect.width * x, y: rect.maxY - rect.height * y)
            let a = rect.width * arm, t = a * 0.34
            ctx.setFillColor(color)
            ctx.fill(CGRect(x: c.x - a, y: c.y - t / 2, width: a * 2, height: t))
            ctx.fill(CGRect(x: c.x - t / 2, y: c.y - a, width: t, height: a * 2))
        }
        plus(0.17, 0.27, 0.052, hex(0x5B95F7, 0.85))
        plus(0.85, 0.24, 0.026, hex(0x8DB8FA, 0.8))
        plus(0.82, 0.76, 0.034, hex(0x8DB8FA, 0.85))
    }

    // 4. The mascot from website/mark.svg, on its 24 x 20 pixel grid.
    let unit = rect.width * 0.58 / 24
    let origin = CGPoint(x: rect.midX - 12 * unit, y: rect.midY - 10.6 * unit)
    func shape(_ points: [(CGFloat, CGFloat)], _ color: CGColor) {
        let path = CGMutablePath()
        path.addLines(between: points.map { CGPoint(x: origin.x + $0.0 * unit, y: origin.y + (20 - $0.1) * unit) })
        path.closeSubpath()
        ctx.addPath(path)
        ctx.setFillColor(color)
        ctx.fillPath()
    }
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -unit * 0.7), blur: unit * 1.6, color: hex(0x0049D2, 0.28))
    shape([(8, 1), (16, 1), (16, 3), (19, 3), (19, 6), (21, 6), (21, 10), (24, 10), (24, 15), (21, 15), (21, 13),
           (20, 13), (20, 18), (16, 18), (16, 16), (14, 16), (14, 19), (10, 19), (10, 16), (8, 16), (8, 18), (4, 18),
           (4, 13), (3, 13), (3, 15), (0, 15), (0, 10), (3, 10), (3, 6), (5, 6), (5, 3), (8, 3)], hex(0x1260FA))
    ctx.restoreGState()
    shape([(8, 2), (15, 2), (15, 3), (8, 3), (8, 5), (6, 5), (6, 7), (5, 7), (5, 4), (8, 4)], hex(0x69AEFF))
    shape([(7, 7), (10, 7), (10, 12), (7, 12)], hex(0xFFFFFF))
    shape([(14, 7), (17, 7), (17, 12), (14, 12)], hex(0xFFFFFF))
    ctx.restoreGState()

    // Hairline rim so the light tile holds its edge on a white Dock or Finder.
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.setStrokeColor(hex(0x254681, 0.14))
    ctx.setLineWidth(max(1.0, size * 0.006))
    ctx.strokePath()
    ctx.restoreGState()

    guard let cgImage = ctx.makeImage() else { fatalError("makeImage failed") }
    let rep = NSBitmapImageRep(cgImage: cgImage)
    guard let png = rep.representation(using: .png, properties: [:]) else {
        fatalError("PNG encoding failed")
    }
    return png
}

let specs: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]

for (name, px) in specs {
    let data = renderIcon(pixels: px)
    try data.write(to: tmpDir.appendingPathComponent(name))
}

try FileManager.default.createDirectory(
    at: outputIcns.deletingLastPathComponent(),
    withIntermediateDirectories: true
)

let proc = Process()
proc.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
proc.arguments = ["-c", "icns", tmpDir.path, "-o", outputIcns.path]
try proc.run()
proc.waitUntilExit()
try? FileManager.default.removeItem(at: tmpDir)

if proc.terminationStatus != 0 {
    fputs("iconutil failed with exit code \(proc.terminationStatus)\n", stderr)
    exit(proc.terminationStatus)
}
print("Generated \(outputIcns.path)")
