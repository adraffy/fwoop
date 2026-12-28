import AppKit

extension NSMenuItem {
    /// Gives the item a picture that shows. From macOS 27, menus hide pictures unless the app asks for them.
    /// Set by name, so Fwoop still builds with older tools that don't know the setting.
    func show(_ picture: NSImage?) {
        image = picture
        if responds(to: Selector(("setPreferredImageVisibility:"))) { setValue(1, forKey: "preferredImageVisibility") }
    }
}

extension NSAttributedString {
    /// A menu item's words, then something small beside them. The right edge belongs to shortcuts and badges, and a
    /// badge looks like something new.
    static func menu(_ title: String, aside: String, _ color: NSColor = .secondaryLabelColor) -> NSAttributedString {
        let s = NSMutableAttributedString(string: title, attributes: [.font: NSFont.menuFont(ofSize: 0)])
        s.append(NSAttributedString(string: aside, attributes: [.font: NSFont.menuFont(ofSize: NSFont.smallSystemFontSize), .foregroundColor: color]))
        return s
    }
}

/// The menu bar icon: a leaning F cut from a sheet of paper. It's striped until a computer is paired,
/// then solid. Speed lines stream off it while something is moving, and "!" means something's wrong.
final class MenuIcon {
    enum Look: Hashable { case alone, paired, moving(Int), problem }
    static let frames = 9

    var paired = false { didSet { update() } }
    var problem = false { didSet { update() } }
    var moving = false { didSet { update() } }
    private(set) var look = Look.alone
    private let show: (NSImage) -> Void
    private var timer: Timer?, frame = 0, burstEnds = Date.distantPast

    init(show: @escaping (NSImage) -> Void) {
        self.show = show
        show(Self.image(look))
    }

    /// Streams for a moment, for things that arrive all at once.
    func burst(_ seconds: Double = 1) {
        burstEnds = Date() + seconds
        update()
    }

    private func update() {
        let busy = moving || burstEnds > Date()
        if busy, timer == nil {
            frame = 0
            let t = Timer(timeInterval: 0.07, repeats: true) { [weak self] _ in
                guard let self else { return }
                if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion { self.frame = (self.frame + 1) % Self.frames }
                self.update()
            }
            RunLoop.main.add(t, forMode: .common) // Keeps going while the menu is open.
            timer = t
        } else if !busy {
            timer?.invalidate()
            timer = nil
        }
        let next: Look = busy ? .moving(frame) : problem ? .problem : paired ? .paired : .alone
        guard next != look else { return }
        look = next
        show(Self.image(next))
    }

    // MARK: Drawing, on an 18 by 18 grid with y going down

    private static var drawn: [Look: NSImage] = [:]

    static func image(_ look: Look) -> NSImage {
        if let done = drawn[look] { return done }
        let i = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { _ in
            NSColor.black.setFill()
            NSColor.black.setStroke()
            draw(look)
            return true
        }
        i.isTemplate = true // macOS colors it to suit the menu bar.
        switch look {
        case .alone: i.accessibilityDescription = "Fwoop, no computers paired"
        case .paired: i.accessibilityDescription = "Fwoop"
        case .moving: i.accessibilityDescription = "Fwoop, transferring"
        case .problem: i.accessibilityDescription = "Fwoop, needs attention"
        }
        drawn[look] = i
        return i
    }

    private static func shape(_ points: [(CGFloat, CGFloat)], shift: CGFloat) -> NSBezierPath {
        let p = NSBezierPath()
        for (i, (x, y)) in points.enumerated() {
            let at = NSPoint(x: x + shift - y * tan(10 * .pi / 180), y: y) // The lean.
            if i == 0 { p.move(to: at) } else { p.line(to: at) }
        }
        p.close()
        return p
    }
    private static func bar(_ x: CGFloat, _ y: CGFloat, _ right: CGFloat, _ bottom: CGFloat, shift: CGFloat) -> NSBezierPath {
        shape([(x, y), (right, y), (right, bottom), (x, bottom)], shift: shift)
    }
    private static func letter(shift: CGFloat) -> NSBezierPath {
        shape([(4, 2), (11, 2), (14, 5), (14, 7), (7.5, 7), (7.5, 9), (12, 9), (12, 12), (7.5, 12), (7.5, 16), (4, 16)], shift: shift)
    }

    private static func draw(_ look: Look) {
        switch look {
        case .paired: letter(shift: 1.6).fill()
        case .alone:
            // Thick stripes with thin gaps. Any thinner and it stops looking like an F at this size.
            letter(shift: 1.6).addClip()
            let thick: CGFloat = 1.9, step: CGFloat = 2.7, r = CGFloat(0.5).squareRoot()
            for k in -8...8 {
                let c = 0.3 + CGFloat(k) * step, x = 9 + r * c, y = 9 + r * c
                let line = NSBezierPath()
                line.lineWidth = thick
                line.move(to: NSPoint(x: x - 20, y: y + 20))
                line.line(to: NSPoint(x: x + 20, y: y - 20))
                line.stroke()
            }
        case .moving(let frame):
            letter(shift: 3.9).fill()
            for (i, (x, y)) in [(2.5, 3.7), (1.0, 8.2), (3.0, 12.7)].enumerated() {
                // Each line slides back and fades, a little out of step with the others.
                let t = CGFloat((frame + i * 3) % frames) / CGFloat(frames)
                NSColor.black.withAlphaComponent(0.3 + 0.7 * sin(t * .pi)).setFill()
                let slide = 0.9 - 1.6 * t
                bar(CGFloat(x) + slide, CGFloat(y), 5.2 + min(slide, 0.2), CGFloat(y) + 1.6, shift: 1.7).fill()
            }
        case .problem:
            letter(shift: 0.3).fill()
            bar(14.3, 9.2, 16.1, 13, shift: 0.3).fill()
            bar(14.3, 14.2, 16.1, 16, shift: 0.3).fill()
        }
    }
}
