import AppKit

struct Badge {
    let rect: NSRect
    let text: String
    let coversText: Bool
}

func terminalFont(size: CGFloat, bold: Bool) -> NSFont {
    NSFont.monospacedSystemFont(ofSize: size, weight: bold ? .bold : .regular)
}

final class HintView: NSView {
    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }
    var badges: [Badge] = []
    private(set) var underlines: [NSRect] = []
    let cell: NSSize
    let scale: CGFloat
    let theme: Theme
    init(size: NSSize, cell: NSSize, scale: CGFloat, theme: Theme) {
        self.cell = cell
        self.scale = scale
        self.theme = theme
        super.init(frame: NSRect(origin: .zero, size: size))
    }
    required init?(coder: NSCoder) { fatalError("Not a nib view") }

    func update(_ line: String) {
        var placed = [Badge]()
        var lines = [NSRect]()
        let w = cell.width
        let h = cell.height
        let thickness = max(1, scale.rounded()) / scale
        for item in line.split(separator: ";") {
            let p = item.split(separator: " ")
            guard p.count >= 6, (p.count - 6).isMultiple(of: 3),
                let x = Int(p[0]), let y = Int(p[1]), let count = Int(p[2]),
                let before = Int(p[3]), let after = Int(p[4])
            else { continue }
            let name = String(p[5])
            let n = name.count
            let left = CGFloat(x) * w
            let right = CGFloat(x + count) * w
            func place(_ origin: CGFloat, cells: Int, coversText: Bool = false) -> Bool {
                let rect = NSRect(
                    x: (origin * scale).rounded() / scale, y: CGFloat(y) * h,
                    width: CGFloat(cells) * w, height: h)
                guard bounds.contains(rect), !placed.contains(where: { $0.rect.intersects(rect) }) else {
                    return false
                }
                placed.append(Badge(rect: rect, text: name, coversText: coversText))
                // Only underline targets with a visible key. The badge's own
                // placement may include trailing punctuation or blank cells.
                for i in stride(from: 6, to: p.count, by: 3) {
                    guard let col = Int(p[i]), let row = Int(p[i + 1]), let length = Int(p[i + 2]),
                        col >= 0, row >= 0, length > 0
                    else { continue }
                    let bottom = (CGFloat(row) + 1) * h
                    lines.append(
                        NSRect(
                            x: CGFloat(col) * w, y: bottom - thickness,
                            width: CGFloat(length) * w, height: thickness))
                }
                return true
            }
            // Leave half a cell of air when there's room. In running text,
            // even a single blank cell can hold a one-letter hint.
            let width = CGFloat(n + 1) * w
            if before > n && place(left - width - (before > n + 1 ? w / 2 : 0), cells: n + 1) {
                continue
            }
            if after > n && place(right + (after > n + 1 ? w / 2 : 0), cells: n + 1) { continue }
            if before >= n && place(left - CGFloat(n) * w, cells: n) { continue }
            if after >= n && place(right, cells: n) { continue }

            // With no gap, cover only whole cells, using nearby blanks first.
            let start = x - min(before, n - 1)
            if place(CGFloat(start) * w, cells: n, coversText: true) { continue }
            _ = place(right - CGFloat(max(1, n - after)) * w, cells: n, coversText: true)
        }
        badges = placed
        underlines = lines
        needsDisplay = true
    }

    override func draw(_ dirty: NSRect) {
        NSColor.clear.setFill()
        dirty.fill(using: .copy)
        theme.underline.setFill()
        for line in underlines { line.fill() }
        let regular = terminalFont(size: (cell.height * 0.97).rounded(), bold: true)
        let compact = terminalFont(
            size: min(regular.pointSize, (cell.height * 0.85).rounded()), bold: true)
        for badge in badges {
            let r = badge.rect.insetBy(dx: 0, dy: 1 / scale)
            (badge.coversText ? theme.overlap : theme.fill).setFill()
            r.fill()
            let narrow = r.width <= CGFloat(badge.text.count) * cell.width
            // Center the actual ink, including descenders on j, g, p, q, y.
            var font = narrow ? compact : regular
            func label() -> NSAttributedString {
                NSAttributedString(
                    string: badge.text, attributes: [.font: font, .foregroundColor: theme.ink])
            }
            var text = label()
            var box = text.boundingRect(with: .zero, options: .usesDeviceMetrics)
            let fit = min((r.width - 1 / scale) / box.width, (r.height - 2) / box.height)
            if fit < 1 {
                font = terminalFont(
                    size: max(1, (font.pointSize * fit * scale).rounded(.down) / scale), bold: true)
                text = label()
                box = text.boundingRect(with: .zero, options: .usesDeviceMetrics)
            }
            let x = ((r.midX - box.midX) * scale).rounded() / scale
            let y = ((r.midY + box.midY - font.ascender.rounded()) * scale).rounded() / scale
            text.draw(at: NSPoint(x: x, y: y))
        }
    }
}
