import AppKit

func stop(_ panel: NSPanel) -> Never {
    panel.orderOut(nil)
    exit(0)
}

let args = Array(CommandLine.arguments.dropFirst())
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let spec = ProcessInfo.processInfo.environment["TMUX_JUMP_THEME"] ?? ""
guard let theme = Theme(spec) else {
    OverlayError.theme.report()
}
if args.first == "--sample", args.count == 2 {
    try writeSample(theme: theme, path: args[1])
    exit(0)
}
guard let pid = ProcessInfo.processInfo.environment["TMUX_JUMP_CLIENT_PID"].flatMap(Int32.init),
    let owner = NSWorkspace.shared.frontmostApplication?.processIdentifier,
    Geometry.client(pid, belongsTo: owner)
else { OverlayError.focus.report() }
let pixels = args.compactMap(Double.init).map { CGFloat($0) }
let g: Geometry
switch Geometry.front(pixels, owner: owner) {
case .success(let geometry): g = geometry
case .failure(let problem): problem.report()
}
if args.contains("--probe") {
    print("grid", g.frame, "cell", g.cell)
    exit(0)
}
guard let initial = readLine() else { exit(0) }
let panel = NSPanel(
    contentRect: g.frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false
)
panel.isReleasedWhenClosed = false
panel.isOpaque = false
panel.backgroundColor = .clear
panel.hasShadow = false
panel.hidesOnDeactivate = false
panel.ignoresMouseEvents = true
panel.level = .floating
panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
panel.animationBehavior = .none
panel.setFrame(g.frame, display: false)
let view = HintView(size: g.frame.size, cell: g.cell, scale: g.scale, theme: theme)
panel.contentView = view
view.update(initial)
guard !view.badges.isEmpty else { OverlayError.empty.report() }
panel.display()
panel.orderFrontRegardless()
print("ready")
fflush(stdout)
DispatchQueue.global().async {
    while let line = readLine() {
        DispatchQueue.main.async { view.update(line) }
    }
    DispatchQueue.main.async { stop(panel) }
}
let check = Timer.scheduledTimer(withTimeInterval: 0.18, repeats: true) { _ in
    if !g.valid(pixels) { stop(panel) }
}
app.run()
