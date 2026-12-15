// Produce a full-bleed 1024x1024 PNG for macOS icon.icns generation.
//
// macOS Tahoe wraps any .icns with transparent corners or margins in a gray
// "squircle jail" container, while an opaque full-bleed square is masked cleanly
// into the system squircle at every size.
//
//   swift scripts/bleed-icon.swift <in.png> <out.png>
import AppKit

let args = CommandLine.arguments
guard args.count == 3,
      let data = try? Data(contentsOf: URL(fileURLWithPath: args[1])),
      let rep = NSBitmapImageRep(data: data),
      let image = NSImage(data: data)
else {
    FileHandle.standardError.write(Data("usage: bleed-icon.swift in.png out.png\n".utf8))
    exit(2)
}

let w = rep.pixelsWide
let h = rep.pixelsHigh

func pixel(_ x: Int, _ y: Int) -> NSColor? {
    rep.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB)
}

func sampleEdge(startX: Int, startY: Int, stepX: Int, stepY: Int, maxSteps: Int) -> NSColor? {
    for i in 0..<maxSteps {
        let x = startX + i * stepX
        let y = startY + i * stepY
        if let c = pixel(x, y), c.alphaComponent >= 0.95 {
            let ix = min(max(x + stepX * 4, 0), w - 1)
            let iy = min(max(y + stepY * 4, 0), h - 1)
            if let inner = pixel(ix, iy), inner.alphaComponent >= 0.95 {
                return inner
            }
            return c
        }
    }
    return nil
}

let cornersTransparent = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].contains {
    (pixel($0.0, $0.1)?.alphaComponent ?? 0) < 0.99
}

var fillColor: NSColor?
if cornersTransparent {
    let maxX = max(w / 6, 1)
    let maxY = max(h / 6, 1)
    let samples = [
        sampleEdge(startX: w / 2, startY: 0, stepX: 0, stepY: 1, maxSteps: maxY),
        sampleEdge(startX: w / 2, startY: h - 1, stepX: 0, stepY: -1, maxSteps: maxY),
        sampleEdge(startX: 0, startY: h / 2, stepX: 1, stepY: 0, maxSteps: maxX),
        sampleEdge(startX: w - 1, startY: h / 2, stepX: -1, stepY: 0, maxSteps: maxX),
    ].compactMap { $0 }

    if samples.count == 4 {
        let count = CGFloat(samples.count)
        let r = samples.reduce(0) { $0 + $1.redComponent } / count
        let g = samples.reduce(0) { $0 + $1.greenComponent } / count
        let b = samples.reduce(0) { $0 + $1.blueComponent } / count
        fillColor = NSColor(deviceRed: r, green: g, blue: b, alpha: 1.0)
    }
}

let side = 1024
let out = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: side,
    pixelsHigh: side,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: out)
NSGraphicsContext.current?.imageInterpolation = .high
if let fillColor {
    fillColor.setFill()
    NSRect(x: 0, y: 0, width: side, height: side).fill()
}
image.draw(in: NSRect(x: 0, y: 0, width: side, height: side), from: .zero, operation: .sourceOver, fraction: 1)
NSGraphicsContext.restoreGraphicsState()

try! out.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[2]))
