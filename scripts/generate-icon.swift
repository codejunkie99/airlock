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

    // 1. Native macOS squircle inset (~8.5% padding)
    let inset = size * 0.085
    let rect = CGRect(x: inset, y: inset, width: size - inset * 2, height: size - inset * 2)
    let cornerRadius = rect.width * 0.225
    let squircle = CGPath(roundedRect: rect, cornerWidth: cornerRadius, cornerHeight: cornerRadius, transform: nil)

    // Subtle grounded drop shadow
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -size * 0.016),
        blur: size * 0.036,
        color: CGColor(colorSpace: colorSpace, components: [0, 0, 0, 0.42])
    )
    ctx.addPath(squircle)
    ctx.setFillColor(CGColor(colorSpace: colorSpace, components: [0.06, 0.06, 0.065, 1.0])!)
    ctx.fillPath()
    ctx.restoreGState()

    // 2. Clip inside squircle for pure-neutral charcoal obsidian body (zero blue cast)
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.clip()

    let bgColors = [
        CGColor(colorSpace: colorSpace, components: [0.155, 0.155, 0.165, 1.0])!, // #27272A
        CGColor(colorSpace: colorSpace, components: [0.085, 0.085, 0.092, 1.0])!, // #161618
        CGColor(colorSpace: colorSpace, components: [0.047, 0.047, 0.051, 1.0])!, // #0C0C0D
    ] as CFArray
    if let bgGrad = CGGradient(colorsSpace: colorSpace, colors: bgColors, locations: [0.0, 0.54, 1.0]) {
        ctx.drawLinearGradient(
            bgGrad,
            start: CGPoint(x: rect.midX, y: rect.maxY),
            end: CGPoint(x: rect.midX, y: rect.minY),
            options: []
        )
    }

    let center = CGPoint(x: size * 0.5, y: size * 0.5)

    // Restrained AffectUI emerald ambient wash behind center jewel
    let glowColors = [
        CGColor(colorSpace: colorSpace, components: [0.373, 0.784, 0.541, 0.22])!, // #5FC88A
        CGColor(colorSpace: colorSpace, components: [0.490, 0.812, 0.624, 0.06])!, // #7DCF9F
        CGColor(colorSpace: colorSpace, components: [0.0, 0.0, 0.0, 0.0])!,
    ] as CFArray
    if let glowGrad = CGGradient(colorsSpace: colorSpace, colors: glowColors, locations: [0.0, 0.45, 1.0]) {
        ctx.drawRadialGradient(
            glowGrad,
            startCenter: center,
            startRadius: 0,
            endCenter: center,
            endRadius: rect.width * 0.44,
            options: []
        )
    }

    // 3. Machined pure-neutral titanium aperture ring
    let outerR = rect.width * 0.345
    let innerR = rect.width * 0.252
    ctx.saveGState()
    let ringPath = CGMutablePath()
    ringPath.addArc(center: center, radius: outerR, startAngle: 0, endAngle: .pi * 2, clockwise: false)
    ringPath.addArc(center: center, radius: innerR, startAngle: 0, endAngle: .pi * 2, clockwise: true)
    ctx.addPath(ringPath)
    ctx.clip(using: .evenOdd)

    let metalColors = [
        CGColor(colorSpace: colorSpace, components: [0.929, 0.929, 0.933, 0.96])!, // #EDEDEE
        CGColor(colorSpace: colorSpace, components: [0.561, 0.561, 0.573, 0.96])!, // #8F8F92
        CGColor(colorSpace: colorSpace, components: [0.165, 0.165, 0.180, 0.98])!, // #2A2A2E
        CGColor(colorSpace: colorSpace, components: [0.680, 0.680, 0.695, 0.94])!, // #ADADB1
    ] as CFArray
    if let metalGrad = CGGradient(colorsSpace: colorSpace, colors: metalColors, locations: [0.0, 0.36, 0.72, 1.0]) {
        ctx.drawLinearGradient(
            metalGrad,
            start: CGPoint(x: center.x - outerR * 0.7, y: center.y + outerR),
            end: CGPoint(x: center.x + outerR * 0.7, y: center.y - outerR),
            options: []
        )
    }
    ctx.restoreGState()

    // 4. Six recessed mechanical locking notches around the bezel
    ctx.saveGState()
    ctx.setStrokeColor(CGColor(colorSpace: colorSpace, components: [0.05, 0.05, 0.055, 0.88])!)
    ctx.setLineWidth(max(1.1, size * 0.014))
    for k in 0..<6 {
        let angle = CGFloat(k) * (.pi / 3.0) + (.pi / 6.0)
        let p1 = CGPoint(
            x: center.x + cos(angle) * (innerR - size * 0.004),
            y: center.y + sin(angle) * (innerR - size * 0.004)
        )
        let p2 = CGPoint(
            x: center.x + cos(angle) * (outerR + size * 0.004),
            y: center.y + sin(angle) * (outerR + size * 0.004)
        )
        ctx.move(to: p1)
        ctx.addLine(to: p2)
    }
    ctx.strokePath()
    ctx.restoreGState()

    // 5. Six crisp monochrome silver-titanium iris aperture blades
    let bladeR = innerR * 0.94
    let coreR = rect.width * 0.112
    for k in 0..<6 {
        let a0 = CGFloat(k) * (.pi / 3.0)
        let a1 = a0 + (.pi / 2.25)
        let pStart = CGPoint(x: center.x + cos(a0) * coreR, y: center.y + sin(a0) * coreR)
        let pEnd = CGPoint(x: center.x + cos(a1) * bladeR, y: center.y + sin(a1) * bladeR)
        ctx.saveGState()
        ctx.setStrokeColor(CGColor(colorSpace: colorSpace, components: [0.929, 0.929, 0.929, 0.44])!)
        ctx.setLineWidth(max(1.0, size * 0.013))
        ctx.setLineCap(.round)
        ctx.move(to: pStart)
        ctx.addLine(to: pEnd)
        ctx.strokePath()
        ctx.restoreGState()
    }

    // 6. Hairline inner seal ring + restrained AffectUI Success core jewel
    ctx.saveGState()
    ctx.setStrokeColor(CGColor(colorSpace: colorSpace, components: [0.929, 0.929, 0.929, 0.32])!)
    ctx.setLineWidth(max(1.0, size * 0.014))
    ctx.addArc(center: center, radius: coreR * 1.18, startAngle: 0, endAngle: .pi * 2, clockwise: false)
    ctx.strokePath()
    ctx.restoreGState()

    let orbColors = [
        CGColor(colorSpace: colorSpace, components: [0.76, 0.94, 0.83, 1.0])!,     // soft specular highlight
        CGColor(colorSpace: colorSpace, components: [0.490, 0.812, 0.624, 1.0])!, // #7DCF9F
        CGColor(colorSpace: colorSpace, components: [0.118, 0.541, 0.310, 1.0])!, // #1E8A4F
    ] as CFArray
    if let orbGrad = CGGradient(colorsSpace: colorSpace, colors: orbColors, locations: [0.0, 0.52, 1.0]) {
        ctx.saveGState()
        ctx.addArc(center: center, radius: coreR * 0.74, startAngle: 0, endAngle: .pi * 2, clockwise: false)
        ctx.clip()
        ctx.drawRadialGradient(
            orbGrad,
            startCenter: CGPoint(x: center.x - coreR * 0.2, y: center.y + coreR * 0.22),
            startRadius: 0,
            endCenter: center,
            endRadius: coreR * 0.78,
            options: []
        )
        ctx.restoreGState()
    }

    // Subtle top bevel highlight along inner squircle rim
    ctx.restoreGState()
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.setStrokeColor(CGColor(colorSpace: colorSpace, components: [1.0, 1.0, 1.0, 0.14])!)
    ctx.setLineWidth(max(1.0, size * 0.009))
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
