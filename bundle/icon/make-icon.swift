// 画 1024×1024 的 App 图标 PNG：深色圆角方块、上边和左边的刻度、红色十字参考线。
// 和官网 favicon（website/assets/favicon.svg）同一个造型。用法：swift make-icon.swift out.png
import AppKit

let size = 1024.0
let out = CommandLine.arguments[1]
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(data: nil, width: Int(size), height: Int(size), bitsPerComponent: 8, bytesPerRow: 0,
                    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
// 翻成左上原点，和设计稿坐标一致
ctx.translateBy(x: 0, y: size)
ctx.scaleBy(x: 1, y: -1)

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
  CGColor(srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
          blue: CGFloat(hex & 0xFF) / 255, alpha: a)
}

// Apple 图标模板：824 的圆角方块居中，留出投影的位置
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
let shape = CGPath(roundedRect: body, cornerWidth: 185, cornerHeight: 185, transform: nil)

ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 12), blur: 28, color: rgb(0x000000, 0.35))
ctx.addPath(shape)
ctx.setFillColor(rgb(0x0E0E10))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(shape)
ctx.clip()
let gradient = CGGradient(colorsSpace: space, colors: [rgb(0x2A2A2F), rgb(0x0E0E10)] as CFArray, locations: [0, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: 100), end: CGPoint(x: 0, y: 924), options: [])

// 刻度：每 48 一格，每 4 格一根长的
ctx.setStrokeColor(rgb(0xE8E8EA, 0.72))
ctx.setLineWidth(8)
ctx.setLineCap(.butt)
var i = 0
var t = 196.0
while t <= 860 {
  let long = i % 4 == 0
  let len = long ? 76.0 : 40.0
  ctx.move(to: CGPoint(x: t, y: 100)); ctx.addLine(to: CGPoint(x: t, y: 100 + len))
  ctx.move(to: CGPoint(x: 100, y: t)); ctx.addLine(to: CGPoint(x: 100 + len, y: t))
  i += 1
  t += 48
}
ctx.strokePath()

// 红色十字参考线和交点
let cross = 580.0
ctx.setStrokeColor(rgb(0xFF3B30))
ctx.setLineWidth(18)
ctx.move(to: CGPoint(x: cross, y: 230)); ctx.addLine(to: CGPoint(x: cross, y: 924))
ctx.move(to: CGPoint(x: 230, y: cross)); ctx.addLine(to: CGPoint(x: 924, y: cross))
ctx.strokePath()
ctx.setFillColor(rgb(0xFF3B30))
ctx.fillEllipse(in: CGRect(x: cross - 44, y: cross - 44, width: 88, height: 88))
ctx.setFillColor(rgb(0x0E0E10))
ctx.fillEllipse(in: CGRect(x: cross - 18, y: cross - 18, width: 36, height: 36))
ctx.restoreGState()

// 边缘一圈很淡的高光，深色桌面上也看得出轮廓
ctx.addPath(shape)
ctx.setStrokeColor(rgb(0xFFFFFF, 0.10))
ctx.setLineWidth(3)
ctx.strokePath()

let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
