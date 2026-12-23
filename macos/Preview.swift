import AppKit

func writeSample(theme: Theme, path: String) throws {
    // Use sample text so the preview never includes the user's pane contents.
    let size = NSSize(width: 472, height: 116)
    let view = HintView(size: size, cell: NSSize(width: 8.5, height: 16.5), scale: 2, theme: theme)
    view.update("16 1 21 6 20 a 16 1 21;16 3 37 6 2 s 16 3 37;16 5 17 6 15 d 16 5 17;")
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 944, pixelsHigh: 232, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = size
    let bitmap = NSGraphicsContext(bitmapImageRep: rep)!
    let ctx = bitmap.cgContext
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    let rect = NSRect(origin: .zero, size: size)
    NSColor(srgbRed: 0.063, green: 0.075, blue: 0.118, alpha: 1).setFill()
    rect.fill()
    ctx.translateBy(x: 0, y: size.height)
    ctx.scaleBy(x: 1, y: -1)
    for (i, s) in ["Preview", "PR", "File"].enumerated() {
        let y = CGFloat(1 + 2 * i) * 16.5
        s.draw(
            at: NSPoint(x: 17, y: y),
            withAttributes: [
                .font: terminalFont(size: 14, bold: false), .foregroundColor: NSColor.lightGray,
            ])
        let t = ["http://localhost:3000", "https://github.com/atlas/web/pull/128", "src/search.tsx:42"][
            i]
        let attrs: [NSAttributedString.Key: Any] = [
            .font: terminalFont(size: 14, bold: false),
            .foregroundColor: NSColor(srgbRed: 0.59, green: 0.80, blue: 1, alpha: 1),
        ]
        for (column, char) in t.enumerated() {
            String(char).draw(
                at: NSPoint(x: 136 + CGFloat(column) * view.cell.width, y: y), withAttributes: attrs)
        }
    }
    ctx.beginTransparencyLayer(auxiliaryInfo: nil)
    view.draw(rect)
    ctx.endTransparencyLayer()
    try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}
