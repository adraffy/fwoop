// Draws social.png, the picture that shows up when someone shares a link to Fwoop. It's the app icon's F, with its lines
// reaching in from the edge. Someone has to upload it by hand, in the project's settings on GitHub.
import AppKit

func rgb(_ hex: Int) -> CGColor { CGColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1) }
let grape = rgb(0x3B1A78), lilac = rgb(0xC79BFF), white = rgb(0xFFFFFF)
// GitHub's size. No transparency, because the picture goes on pages of any color.
let c = CGContext(data: nil, width: 1280, height: 640, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
c.translateBy(x: 0, y: 640); c.scaleBy(x: 1, y: -1)
c.setFillColor(grape); c.fill(CGRect(x: 0, y: 0, width: 1280, height: 640))

func shape(_ color: CGColor, _ points: [(CGFloat, CGFloat)]) {
    c.addLines(between: points.map { CGPoint(x: $0.0, y: $0.1) }); c.closePath(); c.setFillColor(color); c.fillPath()
}
// The same numbers as AppIcon.svg, 5.5 times as big. The lines are the only thing that's longer.
c.saveGState()
c.translateBy(x: 88, y: 39.5); c.scaleBy(x: 5.5, y: 5.5)
c.concatenate(CGAffineTransform(a: 1, b: 0, c: -tan(10 * .pi / 180), d: 1, tx: 9.5, ty: 0))
for (y, from) in [(32, 2), (48, -40), (64, 9)] as [(CGFloat, CGFloat)] { shape(lilac, [(from, y), (32, y), (32, y + 5.5), (from, y + 5.5)]) }
shape(white, [(38, 21), (66, 21), (81, 36), (81, 46), (54, 46), (54, 54), (72, 54), (72, 67), (54, 67), (54, 81), (38, 81)])
shape(lilac, [(66, 21), (81, 36), (66, 36)])
c.restoreGState()

NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: true)
/// `y` is where the letters stand.
func text(_ s: String, _ x: CGFloat, _ y: CGFloat, _ font: NSFont, _ color: CGColor, _ spacing: CGFloat) {
    (s as NSString).draw(at: NSPoint(x: x, y: y - font.ascender), withAttributes: [.font: font, .foregroundColor: NSColor(cgColor: color)!, .kern: spacing])
}
text("Fwoop", 598, 331, .systemFont(ofSize: 176, weight: .bold), white, -1.5)
text("Copy here, paste there", 608, 432, .systemFont(ofSize: 55, weight: .medium), rgb(0xDCC8FF), -0.5)

try! NSBitmapImageRep(cgImage: c.makeImage()!).representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
