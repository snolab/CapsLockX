// clx-ocr — capture the frontmost normal-layer window and print OCR text.
//
// Usage: clx-ocr                    text of the window, one line per result
//        clx-ocr --json             the same with positions, as one JSON object
//        clx-ocr --json x y w h     a screen region instead of the window
//        clx-ocr --check            exit 0 if it may capture the screen, else 6
// Prints Vision .accurate results (en+ja+zh) to stdout. Positions are global
// points with the origin at the top left, as `m x y` takes them.
//
// Uses the `screencapture` CLI to grab the frontmost window by CGWindowID —
// `CGWindowListCreateImage` was removed in macOS 15 in favor of the async
// ScreenCaptureKit API. Shelling out keeps this a simple synchronous binary.
//
// Requires Screen Recording permission (already required by CLX's agent).
import AppKit
import CoreGraphics
import Foundation
import Vision

func fail(_ why: String, _ code: Int32) -> Never {
    FileHandle.standardError.write("clx-ocr: \(why)\n".data(using: .utf8)!)
    exit(code)
}
let args = Array(CommandLine.arguments.dropFirst())
if args.first == "--check" { exit(CGPreflightScreenCaptureAccess() ? 0 : 6) }
let asJSON = args.first == "--json"
var region: CGRect? = nil
if asJSON {
    let n = args.dropFirst().compactMap { Int($0) }
    if n.count == 4 {
        region = CGRect(x: n[0], y: n[1], width: n[2], height: n[3])
    } else if args.count > 1 {
        fail("a region is x y w h", 64)
    }
    // Without the grant the capture succeeds and shows only the wallpaper.
    if !CGPreflightScreenCaptureAccess() { fail("clx has no Screen Recording permission", 6) }
}

// ── 1. Find the active window ─────────────────────────────────────────
// Strategy: z-order enumerate on-screen layer-0 windows, but only accept
// the first one owned by NSWorkspace's frontmost application. This lines
// up the OCR target with the user's focused app even when a helper
// palette from another process sits in front.
let frontPid: pid_t = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
guard let arr = CGWindowListCopyWindowInfo(
    [.optionOnScreenOnly, .excludeDesktopElements],
    kCGNullWindowID
) as? [[String: Any]] else {
    FileHandle.standardError.write("clx-ocr: CGWindowListCopyWindowInfo nil\n".data(using: .utf8)!)
    exit(1)
}
var frontWid: CGWindowID = 0
var fallbackWid: CGWindowID = 0  // first size-ok layer-0 window, any owner
var frames: [CGWindowID: CGRect] = [:]
for w in arr {
    guard let layer = w[kCGWindowLayer as String] as? Int, layer == 0 else { continue }
    let b = w[kCGWindowBounds as String] as? [String: CGFloat] ?? [:]
    let wi = Int(b["Width"] ?? 0), hi = Int(b["Height"] ?? 0)
    if wi < 200 || hi < 150 { continue }
    guard let id = w[kCGWindowNumber as String] as? CGWindowID else { continue }
    frames[id] = CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0)
    if fallbackWid == 0 { fallbackWid = id }
    let ownerPid = (w[kCGWindowOwnerPID as String] as? pid_t) ?? 0
    if frontPid != 0 && ownerPid == frontPid {
        frontWid = id
        break
    }
}
// If frontmostApplication gave us nothing usable (e.g. Finder desktop),
// fall back to the plain z-order heuristic so we still OCR *something*.
if frontWid == 0 { frontWid = fallbackWid }
if frontWid == 0 && region == nil {
    FileHandle.standardError.write("clx-ocr: no frontmost window found\n".data(using: .utf8)!)
    exit(2)
}

// ── 2. Capture window pixels via `screencapture -l <wid>` ──────────────
let tmpPath = NSTemporaryDirectory() + "clx-ocr-\(getpid()).png"
defer { try? FileManager.default.removeItem(atPath: tmpPath) }
let proc = Process()
proc.launchPath = "/usr/sbin/screencapture"
if let r = region {
    proc.arguments = ["-x", "-R", "\(Int(r.minX)),\(Int(r.minY)),\(Int(r.width)),\(Int(r.height))", tmpPath]
} else if asJSON {
    // -o leaves out the shadow, so that the image is exactly the window's frame.
    proc.arguments = ["-x", "-o", "-l", String(frontWid), tmpPath]
} else {
    proc.arguments = ["-x", "-l", String(frontWid), tmpPath]
}
do {
    try proc.run()
    proc.waitUntilExit()
} catch {
    FileHandle.standardError.write("clx-ocr: screencapture failed: \(error)\n".data(using: .utf8)!)
    exit(3)
}
guard proc.terminationStatus == 0,
      let img = NSImage(contentsOfFile: tmpPath),
      let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    FileHandle.standardError.write("clx-ocr: could not load captured image\n".data(using: .utf8)!)
    exit(4)
}

// ── 3. Vision OCR .accurate (CJK-capable) ─────────────────────────────
let req = VNRecognizeTextRequest()
req.recognitionLevel = .accurate
let supported = (try? req.supportedRecognitionLanguages()) ?? []
// The first language decides: with English first, Vision reads no Chinese or
// Japanese at all, while with Chinese first it still reads the others.
let wanted = ["zh-Hans", "zh-Hant", "ja-JP", "en-US"]
req.recognitionLanguages = wanted.filter { supported.contains($0) }
req.usesLanguageCorrection = true

let handler = VNImageRequestHandler(cgImage: cg, options: [:])
do {
    try handler.perform([req])
} catch {
    FileHandle.standardError.write("clx-ocr: vision error: \(error)\n".data(using: .utf8)!)
    exit(5)
}
if asJSON {
    let area = region ?? frames[frontWid] ?? .zero
    var items: [[String: Any]] = []
    for obs in req.results ?? [] {
        guard let top = obs.topCandidates(1).first else { continue }
        // Vision counts in fractions of the image, from the bottom left.
        let b = obs.boundingBox
        let w = b.width * area.width, h = b.height * area.height
        let x = area.minX + b.minX * area.width, y = area.minY + (1 - b.maxY) * area.height
        items.append([
            "text": top.string,
            "confidence": (Double(top.confidence) * 100).rounded() / 100,
            "x": Int(x.rounded()), "y": Int(y.rounded()),
            "w": Int(w.rounded()), "h": Int(h.rounded()),
            "cx": Int((x + w / 2).rounded()), "cy": Int((y + h / 2).rounded()),
        ])
    }
    let app = region == nil ? NSWorkspace.shared.frontmostApplication?.localizedName ?? "" : ""
    let answer: [String: Any] = ["app": app, "items": items]
    FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: answer))
    try? FileManager.default.removeItem(atPath: tmpPath)
    exit(0)
}
for obs in (req.results ?? []) {
    if let top = obs.topCandidates(1).first {
        print(top.string)
    }
}
