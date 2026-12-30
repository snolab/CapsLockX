// clx-ocr — takes a picture of windows or of the screen, and finds the texts in it.
//
// Usage: clx-ocr                            texts of the front window, one line per result
//        clx-ocr --texts <what> x y w h     texts and where they are, as a list in JSON
//        clx-ocr --picture <what> x y w h   a PNG in base64, one pixel for each point
//        clx-ocr --check                    exit 0 if it may see the screen, else 6
//
// <what> is `screen`, or the numbers of windows, as in `12,40`: then the picture has only
// these, whatever else lies on them. x y w h is the part to show, in points from the top
// left of the main screen, as `m x y` takes them.
//
// Exit status: 2 no such window, 6 no Screen Recording permission, 64 not called correctly.
import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit
import Vision

func fail(_ why: String, _ code: Int32) -> Never {
    FileHandle.standardError.write("clx-ocr: \(why)\n".data(using: .utf8)!)
    exit(code)
}
let noPermission: Int32 = 6

/// What is asked for. `windows` is nil for everything on the screen.
struct Sight {
    var windows: [CGWindowID]?
    var area: CGRect

    init(windows: [CGWindowID]?, area: CGRect) {
        self.windows = windows
        self.area = area
    }

    init?(_ words: [String]) {
        guard words.count == 5 else { return nil }
        let numbers = words.dropFirst().compactMap { Int($0) }
        guard numbers.count == 4, numbers[2] > 0, numbers[3] > 0 else { return nil }
        area = CGRect(x: numbers[0], y: numbers[1], width: numbers[2], height: numbers[3])
        if words[0] == "screen" { return }
        let ids = words[0].split(separator: ",").map { CGWindowID($0) }
        guard !ids.isEmpty, !ids.contains(nil) else { return nil }
        windows = ids.compactMap { $0 }
    }
}

/// The windows on the screen, from front to back.
func windowList() -> [[String: Any]] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    return CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
}

func number(_ window: [String: Any]) -> CGWindowID {
    window[kCGWindowNumber as String] as? CGWindowID ?? 0
}

func frame(_ window: [String: Any]) -> CGRect {
    let bounds = window[kCGWindowBounds as String] as? NSDictionary
    return bounds.flatMap { CGRect(dictionaryRepresentation: $0) } ?? .zero
}

/// The first big window of the active app, or else of any: a palette of another program can
/// lie in front of it.
func frontWindow() -> Sight? {
    let active = NSWorkspace.shared.frontmostApplication?.processIdentifier
    let big = windowList().filter {
        let size = frame($0).size
        return $0[kCGWindowLayer as String] as? Int == 0 && size.width >= 200 && size.height >= 150
    }
    let own = big.first { $0[kCGWindowOwnerPID as String] as? pid_t == active }
    return (own ?? big.first).map { Sight(windows: [number($0)], area: frame($0)) }
}

// ── The picture ──────────────────────────────────────────────────────────────

/// Pictures of parts are put together here, one for each screen or window.
final class Canvas {
    let area: CGRect
    let scale: CGFloat
    let context: CGContext

    /// Where nothing is, it is grey.
    static let ground = CGColor(srgbRed: 0.5, green: 0.5, blue: 0.5, alpha: 1)

    init(_ area: CGRect, _ scale: CGFloat) {
        let info = CGImageAlphaInfo.noneSkipLast.rawValue
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
            let context = CGContext(
                data: nil, width: Int(area.width * scale), height: Int(area.height * scale),
                bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: info)
        else { fail("the picture is too large", 1) }
        self.area = area
        self.scale = scale
        self.context = context
        context.interpolationQuality = .high
        context.setFillColor(Canvas.ground)
        context.fill(CGRect(x: 0, y: 0, width: context.width, height: context.height))
    }

    func put(_ image: CGImage, at part: CGRect) {
        // It counts from the bottom.
        let place = CGRect(
            x: (part.minX - area.minX) * scale, y: (area.maxY - part.maxY) * scale,
            width: part.width * scale, height: part.height * scale)
        context.draw(image, in: place)
    }

    func image() -> CGImage {
        guard let image = context.makeImage() else { fail("there is no picture", 1) }
        return image
    }
}

/// The result of a call that hands it to a callback later.
func waited<T>(_ call: (@escaping (T?, Error?) -> Void) -> Void) -> T {
    let done = DispatchSemaphore(value: 0)
    var result: T?
    var problem: Error?
    call {
        result = $0
        problem = $1
        done.signal()
    }
    // It can stay away for ever.
    if done.wait(timeout: .now() + 10) == .timedOut { fail("macOS gives no picture", 1) }
    if let result { return result }
    if (problem as NSError?)?.code == SCStreamError.userDeclined.rawValue {
        // Not for want of the permission, which is there. macOS asks again from time to time.
        fail("macOS refused the picture. If it asks for permission, the user has to allow it", 1)
    }
    let why = problem.map { "\($0.localizedDescription)" } ?? "nothing came"
    fail("the picture could not be taken: \(why)", 1)
}

/// `scale` is the number of pixels for a point, nil for all there are.
func picture(of sight: Sight, scale: CGFloat?) -> CGImage {
    #if !OLD
        if #available(macOS 14.0, *) { return screenCaptureKit(sight, scale) }
    #endif
    return screencapture(sight, scale)
}

@available(macOS 14.0, *)
func screenCaptureKit(_ sight: Sight, _ scale: CGFloat?) -> CGImage {
    let all: SCShareableContent = waited {
        SCShareableContent.getExcludingDesktopWindows(
            false, onScreenWindowsOnly: true, completionHandler: $0)
    }
    let shown = sight.windows.map { ids in all.windows.filter { ids.contains($0.windowID) } }
    if shown?.isEmpty == true { fail("the window is gone", 2) }

    let displays = all.displays.filter { !$0.frame.intersection(sight.area).isEmpty }
    let filters = displays.map { display in
        shown.map { SCContentFilter(display: display, including: $0) }
            ?? SCContentFilter(display: display, excludingWindows: [])
    }
    let sharpest = filters.map { CGFloat($0.pointPixelScale) }.max() ?? 1
    let canvas = Canvas(sight.area, scale ?? sharpest)
    for (display, filter) in zip(displays, filters) {
        let part = display.frame.intersection(sight.area)
        let how = SCStreamConfiguration()
        how.sourceRect = part.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
        how.width = Int((part.width * canvas.scale).rounded())
        how.height = Int((part.height * canvas.scale).rounded())
        how.showsCursor = false
        how.ignoreShadowsDisplay = true
        how.backgroundColor = Canvas.ground
        how.colorSpaceName = CGColorSpace.sRGB
        let image: CGImage = waited {
            SCScreenshotManager.captureImage(
                contentFilter: filter, configuration: how, completionHandler: $0)
        }
        canvas.put(image, at: part)
    }
    return canvas.image()
}

/// Before macOS 14: with the program that comes with it.
func screencapture(_ sight: Sight, _ scale: CGFloat?) -> CGImage {
    func take(_ arguments: [String]) -> CGImage? {
        let path = NSTemporaryDirectory() + "clx-ocr-\(UUID().uuidString).png"
        defer { try? FileManager.default.removeItem(atPath: path) }
        let program = Process()
        program.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        program.arguments = ["-x"] + arguments + [path]
        guard (try? program.run()) != nil else { return nil }
        program.waitUntilExit()
        guard program.terminationStatus == 0, let file = NSData(contentsOfFile: path),
            let source = CGImageSourceCreateWithData(file, nil)
        else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }
    let sharpest = NSScreen.screens.map(\.backingScaleFactor).max() ?? 1
    let canvas = Canvas(sight.area, scale ?? sharpest)
    guard let ids = sight.windows else {
        let area = sight.area
        let numbers = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }
        guard let image = take(["-R", numbers.joined(separator: ",")]) else {
            fail("the picture could not be taken", 1)
        }
        canvas.put(image, at: area)
        return canvas.image()
    }
    var found = false
    for window in windowList().reversed() where ids.contains(number(window)) {
        // -o leaves out the shadow, so that the picture is exactly the frame.
        guard let image = take(["-o", "-l", String(number(window))]) else { continue }
        canvas.put(image, at: frame(window))
        found = true
    }
    if !found { fail("the window is gone", 2) }
    return canvas.image()
}

// ── What is in it ────────────────────────────────────────────────────────────

func texts(in image: CGImage) -> [VNRecognizedTextObservation] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    let supported = (try? request.supportedRecognitionLanguages()) ?? []
    // The first language decides: with English first, Vision reads no Chinese or
    // Japanese at all, while with Chinese first it still reads the others.
    let wanted = ["zh-Hans", "zh-Hant", "ja-JP", "en-US"]
    request.recognitionLanguages = wanted.filter { supported.contains($0) }
    request.usesLanguageCorrection = true
    do {
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    } catch {
        fail("the texts could not be read: \(error.localizedDescription)", 5)
    }
    return request.results ?? []
}

func item(_ text: VNRecognizedTextObservation, in area: CGRect) -> [String: Any]? {
    guard let best = text.topCandidates(1).first else { return nil }
    // Vision counts in fractions of the picture, from the bottom left.
    let box = text.boundingBox
    let (w, h) = (box.width * area.width, box.height * area.height)
    let (x, y) = (area.minX + box.minX * area.width, area.minY + (1 - box.maxY) * area.height)
    return [
        "text": best.string,
        "confidence": (Double(best.confidence) * 100).rounded() / 100,
        "x": Int(x.rounded()), "y": Int(y.rounded()),
        "w": Int(w.rounded()), "h": Int(h.rounded()),
        "cx": Int((x + w / 2).rounded()), "cy": Int((y + h / 2).rounded()),
    ]
}

let words = Array(CommandLine.arguments.dropFirst())
let mayLook = CGPreflightScreenCaptureAccess()
switch words.first {
case "--check":
    exit(mayLook ? 0 : noPermission)
case "--texts", "--picture":
    guard let sight = Sight(Array(words.dropFirst())) else {
        fail("a sight is `screen x y w h` or `<window>,<window> x y w h`", 64)
    }
    // Without the permission there is a picture, but of nothing except the wallpaper.
    if !mayLook { fail("clx has no Screen Recording permission", noPermission) }
    if words[0] == "--texts" {
        let items = texts(in: picture(of: sight, scale: nil)).compactMap { item($0, in: sight.area) }
        FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: items))
    } else {
        let bitmap = NSBitmapImageRep(cgImage: picture(of: sight, scale: 1))
        guard let png = bitmap.representation(using: .png, properties: [:]) else {
            fail("the picture could not be written", 1)
        }
        FileHandle.standardOutput.write(png.base64EncodedData())
    }
case nil:
    // For voice input, which looks up how names on the screen are written.
    guard let sight = frontWindow() else { fail("no window is in front", 2) }
    for text in texts(in: picture(of: sight, scale: nil)) {
        if let best = text.topCandidates(1).first { print(best.string) }
    }
default:
    fail("there is no `\(words[0])`", 64)
}
