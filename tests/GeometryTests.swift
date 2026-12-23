import AppKit
import Darwin

@main
struct GeometryTests {
    static func main() {
        precondition(Geometry.client(getpid(), belongsTo: getppid()))
        precondition(!Geometry.client(getpid(), belongsTo: 1))
        precondition(!Geometry.client(0, belongsTo: getppid()))

        // The tty uses points on a Retina screen.
        let points: [CGFloat] = [1492, 933, 9, 17, 165, 54]
        let window = NSRect(x: 0, y: 0, width: 1512, height: 949)
        for scale: CGFloat in [1, 2] {
            precondition(Geometry.fit(points, in: window, scale: scale) == nil)
            let (frame, cell) = Geometry.fit(points, in: window, scale: scale, insets: "8 10 8 10")!
            precondition(frame == NSRect(x: 10, y: 8, width: 1492, height: 933))
            precondition(cell == NSSize(width: 9, height: 17))
        }
        // Identical outer dimensions can hide different toolbar positions.
        let offset = Geometry.fit(points, in: window, scale: 2, insets: "13 16 3 4")!
        precondition(offset.0.origin == NSPoint(x: 4, y: 3))
        for invalid in ["8 10 8", "8 10 8 9", "8 nan 8 10", "-1 10 17 10", "8 10 ? 8 10"] {
            precondition(Geometry.fit(points, in: window, scale: 2, insets: invalid) == nil)
        }

        // A backing-pixel tty with a tab bar on a second display.
        let pixels: [CGFloat] = [3016, 1818, 17, 33, 177, 55]
        let other = NSRect(x: -1512, y: 90, width: 1512, height: 913)
        let (frame, cell) = Geometry.fit(pixels, in: other, scale: 2)!
        precondition(frame == NSRect(x: -1510, y: 92, width: 1508, height: 909))
        precondition(cell == NSSize(width: 8.5, height: 16.5))
        precondition(Geometry.fit(pixels, in: other, scale: 1) == nil)
        let taller = NSRect(x: 0, y: 0, width: 1512, height: 949)
        precondition(Geometry.fit(pixels, in: taller, scale: 2) == nil)
        let calibrated = Geometry.fit(pixels, in: taller, scale: 2, insets: "38 2 2 2")!
        precondition(calibrated.0.origin == NSPoint(x: 2, y: 2))

        // A missing, cropped, split, or inconsistent grid must fall back.
        for invalid: [CGFloat] in [[], [0,0,9,17,165,54], [1492,933,9,17,166,54],
                                   [740,933,9,17,82,54], [1492,933,9,17,165,30]] {
            precondition(Geometry.fit(invalid, in: window, scale: 2) == nil)
        }
        print("Client ownership and terminal geometry passed.")
    }
}
