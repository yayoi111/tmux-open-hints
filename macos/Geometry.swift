import AppKit
import Darwin

enum OverlayError: String, Error {
    case theme = "Invalid @jump-theme. Press prefix + Shift+t to choose a color."
    case focus = "The foreground window does not belong to this tmux client."
    case window = "No visible terminal window found."
    case size = "Could not locate the terminal grid. Check @jump-insets or use the tmux popup."
    case empty = "No hints fit in the visible area."

    func report() -> Never {
        print("error: " + rawValue)
        fflush(stdout)
        exit(2)
    }
}

// Match only the process tree of the client that pressed the prefix. No
// activation, screen contents, accessibility permission or app allowlist.
struct Geometry {
    static let maxChromeHeight: CGFloat = 125
    let window: CGWindowID
    let owner: pid_t
    let bounds: CGRect
    let frame: NSRect
    let cell: NSSize
    let scale: CGFloat

    static func client(_ clientPID: pid_t, belongsTo owner: pid_t) -> Bool {
        guard owner > 1 else { return false }
        var pid = clientPID
        for _ in 0..<32 {
            if pid <= 1 { break }
            if pid == owner { return true }
            // KERN_PROC_PID can also follow the system login process.
            var query = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid]
            var info = kinfo_proc()
            var size = MemoryLayout<kinfo_proc>.stride
            guard sysctl(&query, UInt32(query.count), &info, &size, nil, 0) == 0,
                  size == MemoryLayout<kinfo_proc>.size, info.kp_proc.p_pid == pid else { return false }
            pid = info.kp_eproc.e_ppid
        }
        return false
    }

    // A PTY reports size, not origin. Never infer a title bar from side padding.
    // Explicit insets are in window points, ordered top, right, bottom, left.
    static func fit(_ values: [CGFloat], in box: NSRect, scale: CGFloat,
                    insets: String = "") -> (NSRect, NSSize)? {
        guard values.count == 6, values.allSatisfy({ $0.isFinite && $0 > 0 }),
              scale.isFinite, scale >= 1 else { return nil }
        let spareX = values[0] - values[2] * values[4]
        let spareY = values[1] - values[3] * values[5]
        guard spareX >= 0, spareX < values[2], spareY >= 0, spareY < values[3] else { return nil }
        let parts = insets.split(whereSeparator: { $0.isWhitespace })
        let margins = parts.compactMap { Double($0) }.map { CGFloat($0) }
        guard parts.isEmpty || (parts.count == 4 && margins.count == 4 &&
            margins.allSatisfy({ $0.isFinite && $0 >= 0 })) else { return nil }
        for unit in [CGFloat(1), scale] {
            let width = values[0] / unit, height = values[1] / unit
            let cell = NSSize(width: values[2] / unit, height: values[3] / unit)
            let horizontal = box.width - width, vertical = box.height - height
            guard horizontal >= 0, vertical >= 0, cell.width >= 3, cell.height >= 6 else { continue }
            let left: CGFloat, bottom: CGFloat
            if margins.isEmpty {
                // Bound the worst case error to two points and a quarter cell.
                guard horizontal <= min(4, cell.width / 2),
                      vertical <= min(4, cell.height / 2) else { continue }
                left = horizontal / 2
                bottom = vertical / 2
            } else {
                guard abs(horizontal - margins[1] - margins[3]) < 1 / scale,
                      abs(vertical - margins[0] - margins[2]) < 1 / scale else { continue }
                left = margins[3]
                bottom = margins[2]
            }
            let rect = NSRect(x: box.minX + left, y: box.minY + bottom, width: width, height: height)
            return (rect, cell)
        }
        return nil
    }

    static func front(_ pixels: [CGFloat], owner: pid_t) -> Result<Geometry, OverlayError> {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == owner else { return .failure(.focus) }
        guard let main = NSScreen.screens.first,
              let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                       kCGNullWindowID) as? [[String: Any]]
              else { return .failure(.window) }
        for win in windows {
            guard win[kCGWindowOwnerPID as String] as? pid_t == owner,
                  win[kCGWindowLayer as String] as? Int == 0,
                  let number = win[kCGWindowNumber as String] as? CGWindowID,
                  let values = win[kCGWindowBounds as String] as? NSDictionary,
                  let box = CGRect(dictionaryRepresentation: values as CFDictionary),
                  box.width > 96, box.height > 64 else { continue }
            let frameBox = NSRect(x: box.minX, y: main.frame.maxY - box.maxY,
                                  width: box.width, height: box.height)
            // Don't guess how to map a window spanning different displays.
            guard let screen = NSScreen.screens.first(where: { $0.frame.contains(frameBox) })
                else { return .failure(.size) }
            let scale = screen.backingScaleFactor
            let insets = ProcessInfo.processInfo.environment["TMUX_JUMP_INSETS"] ?? ""
            if let (frame, cell) = fit(pixels, in: frameBox, scale: scale, insets: insets) {
                return .success(Geometry(window: number, owner: owner, bounds: box,
                                         frame: frame, cell: cell, scale: scale))
            }
            // Some window managers expose the tab strip as a separate window.
            // Never look past an actual foreground window to find a match.
            if box.height >= maxChromeHeight { return .failure(.size) }
        }
        return .failure(.window)
    }

    func valid(_ pixels: [CGFloat]) -> Bool {
        guard case let .success(current) = Self.front(pixels, owner: owner) else { return false }
        return window == current.window && bounds == current.bounds && frame == current.frame && scale == current.scale
    }
}
