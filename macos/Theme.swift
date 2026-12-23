import AppKit

struct Theme {
    let fill: NSColor
    let overlap: NSColor
    let ink: NSColor
    let underline: NSColor

    // Accept RRGGBB or RRGGBBAA. A custom alpha overrides the usual
    // opacity difference between empty cells and overlapping text.
    private struct Color {
        let r, g, b: CGFloat
        let alpha: CGFloat?

        init?(_ value: Substring) {
            let hex = value.hasPrefix("#") ? value.dropFirst() : value
            guard hex.count == 6 || hex.count == 8, hex.allSatisfy({ $0.isHexDigit }),
                let bits = UInt32(hex, radix: 16)
            else { return nil }
            let rgb = hex.count == 8 ? bits >> 8 : bits
            r = CGFloat(rgb >> 16) / 255
            g = CGFloat((rgb >> 8) & 255) / 255
            b = CGFloat(rgb & 255) / 255
            alpha = hex.count == 8 ? CGFloat(bits & 255) / 255 : nil
        }

        func paint(_ opacity: CGFloat) -> NSColor {
            NSColor(srgbRed: r, green: g, blue: b, alpha: alpha ?? opacity)
        }
    }

    // Rust passes the resolved colors. Standalone previews read the same first preset.
    private static func defaultPreset() -> String? {
        guard let binary = Bundle.main.executableURL else { return nil }
        let file = binary.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("themes.txt")
        guard let presets = try? String(contentsOf: file, encoding: .utf8),
            let first = presets.split(whereSeparator: \.isNewline).first,
            let color = first.split(separator: " ").dropFirst().first
        else { return nil }
        return String(color)
    }

    init?(_ spec: String) {
        let value = spec.trimmingCharacters(in: .whitespacesAndNewlines)
        let fields = (value.isEmpty ? Self.defaultPreset() ?? "" : value)
            .split(whereSeparator: { $0.isWhitespace })
        let colors = fields.compactMap(Color.init)
        guard fields.count <= 3, colors.count == fields.count, let bg = colors.first else {
            return nil
        }
        fill = bg.paint(0.88)
        overlap = bg.paint(0.97)
        let dark = NSColor(srgbRed: 0.075, green: 0.067, blue: 0.05, alpha: 1)
        let autoInk = (0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b) >= 0.55 ? dark : NSColor.white
        ink = colors.count > 1 ? colors[1].paint(1) : autoInk
        underline = colors.count > 2 ? colors[2].paint(0.70) : fill.withAlphaComponent(0.70)
    }
}
