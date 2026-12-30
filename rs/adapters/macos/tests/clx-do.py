#!/usr/bin/env python3
"""Can a program use this Mac through clx-do, and only as far as the user allows it?

usage: python3 clx-do.py <folder with capslockx and clx-do>

Opens a small window, starts a clx that has settings of its own, and lets clx-do read the
window and fill it in. It needs the screen for itself, because it types and clicks, and
whatever starts it needs the Accessibility permission. Quit your own clx first: two of them
cannot run.
"""

import ctypes
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

WINDOW = """
import AppKit

// The colours at points of a picture: colour <file> <x> <y> …
if CommandLine.arguments[1] == "colour" {
    let data = try! Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[2]))
    let picture = NSBitmapImageRep(data: data)!
    print(picture.pixelsWide, picture.pixelsHigh)
    let numbers = CommandLine.arguments[3...].map { Int($0)! }
    for i in stride(from: 0, to: numbers.count, by: 2) {
        var parts = [Int](repeating: 0, count: 4)
        picture.getPixel(&parts, atX: numbers[i], y: numbers[i + 1])
        print(parts[0], parts[1], parts[2])
    }
    exit(0)
}
// The windows on top of everything, as clx shows them for a moment.
if CommandLine.arguments[1] == "signs" {
    let all = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as! [[String: Any]]
    for window in all where window["kCGWindowLayer"] as! Int == 1000 {
        let place = window["kCGWindowBounds"] as! [String: Double]
        print(place["X"]!, place["Y"]!, place["Width"]!, place["Height"]!)
    }
    exit(0)
}
// Something of another program that lies on the window.
if CommandLine.arguments[1] == "patch" {
    let place = NSRect(x: 280, y: NSScreen.main!.frame.maxY - 434, width: 40, height: 10)
    let patch = NSWindow(
        contentRect: place, styleMask: .borderless, backing: .buffered, defer: false)
    patch.backgroundColor = NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    patch.level = .statusBar
    NSApplication.shared.setActivationPolicy(.accessory)
    patch.orderFrontRegardless()
    NSApp.run()
}

final class Main: NSObject, NSApplicationDelegate {
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 420, height: 330), styleMask: [.titled, .closable],
        backing: .buffered, defer: false)
    let name = NSTextField(string: "")
    let notes = NSTextView(frame: NSRect(x: 0, y: 0, width: 380, height: 80))
    let remember = NSButton(checkboxWithTitle: "Remember me", target: nil, action: nil)
    let size = NSPopUpButton(frame: NSRect(x: 220, y: 20, width: 180, height: 26))
    let status = NSTextField(labelWithString: "Nothing yet")

    func put(_ view: NSView, _ top: CGFloat, _ height: CGFloat) {
        view.frame = NSRect(x: 20, y: 330 - top - height, width: 380, height: height)
        window.contentView!.addSubview(view)
    }

    func applicationDidFinishLaunching(_ note: Notification) {
        // Cmd+A works only with this in a menu.
        let edit = NSMenu(title: "Edit")
        edit.addItem(
            withTitle: "Select All", action: #selector(NSText.selectAll), keyEquivalent: "a")
        let bar = NSMenu()
        bar.addItem(withTitle: "Test", action: nil, keyEquivalent: "").submenu = NSMenu()
        bar.addItem(withTitle: "Edit", action: nil, keyEquivalent: "").submenu = edit
        NSApp.mainMenu = bar
        name.setAccessibilityLabel("Name")
        put(name, 20, 24)
        let scroll = NSScrollView()
        notes.setAccessibilityLabel("Notes")
        notes.isAutomaticQuoteSubstitutionEnabled = false
        scroll.documentView = notes
        put(scroll, 55, 80)
        put(remember, 145, 24)
        let later = NSButton(title: "Later", target: nil, action: nil)
        later.isEnabled = false
        put(later, 175, 28)
        put(NSButton(title: "Save", target: self, action: #selector(save)), 210, 28)
        put(NSButton(title: "More", target: self, action: #selector(more)), 245, 28)
        put(status, 285, 24)
        status.setFrameSize(NSSize(width: 190, height: 24))
        size.addItems(withTitles: ["Small", "Medium", "Large"])
        size.setAccessibilityLabel("Size")
        window.contentView!.addSubview(size)
        window.title = "clx-do test"
        window.level = .floating
        window.setFrameTopLeftPoint(NSPoint(x: 80, y: NSScreen.main!.frame.maxY - 80))
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc func save() {
        let all: [String: Any] = [
            "name": name.stringValue, "notes": notes.string, "remember": remember.state == .on,
            "size": size.titleOfSelectedItem!,
        ]
        let data = try! JSONSerialization.data(withJSONObject: all)
        try! data.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
        status.stringValue = "Saved"
    }

    @objc func more(_ button: NSButton) {
        let menu = NSMenu()
        menu.addItem(withTitle: "Details", action: #selector(details), keyEquivalent: "")
            .target = self
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: button.bounds.height), in: button)
    }

    @objc func details() { status.stringValue = "Details" }
}

let main = Main()
NSApplication.shared.setActivationPolicy(.regular)
NSApplication.shared.delegate = main
NSApplication.shared.run()
"""

PROGRAMS = os.path.abspath(sys.argv[1])
# A short path: the name of a socket has a limit.
home = tempfile.mkdtemp(prefix="clx-do-", dir="/tmp")
settings = f"{home}/Library/Application Support/CapsLockX/config.json"
saved = f"{home}/saved.json"
env = {**os.environ, "HOME": home}
env.pop("CLX_IPC", None)
failed = []


def check(what, got, want):
    print("ok  " if got == want else "BAD ", what, flush=True)
    if got != want:
        print(f"      got  {got}\n      want {want}")
        failed.append(what)


def do(lines):
    """Performs the lines, and gives an object for each, and how clx-do ended."""
    file = f"{home}/lines.clx"
    with open(file, "w") as script:
        script.write(lines)
    command = [f"{PROGRAMS}/clx-do", "--json", "-f", file]
    ended = subprocess.run(command, capture_output=True, text=True, env=env, timeout=60)
    return [json.loads(line) for line in ended.stdout.split("\n") if line], ended.returncode


def end(lines):
    """What came of the last line: ok, or the code of its failure."""
    last = do(lines)[0][-1]
    return "ok" if last["ok"] else last["code"]


def goes_well(what, lines):
    """All of it has to. If not, tells what is in the window."""
    last = do(lines)[0][-1]
    check(what, "ok" if last["ok"] else f"{last['code']}: {last['why']}", "ok")
    if not last["ok"]:
        seen = do("find")[0][-1]
        print("      in front:", seen.get("app"), "/", seen.get("window"), seen.get("why", ""))
        for element in seen.get("elements", []):
            print("     ", json.dumps(element, ensure_ascii=False))


def allow(**switches):
    """As the user does it in the preferences."""
    os.makedirs(os.path.dirname(settings), exist_ok=True)
    with open(settings + ".new", "w") as file:
        json.dump({f"clx_do_{name}": on for name, on in switches.items()}, file)
    os.rename(settings + ".new", settings)


def colours(picture, frame, *points):
    """The size of a picture, and its colours at these points of the screen."""
    x, y = frame[:2]
    numbers = [str(n) for (px, py) in points for n in (px - x, py - y)]
    command = [f"{home}/window", "colour", picture, *numbers]
    said = subprocess.run(command, capture_output=True, text=True, check=True).stdout
    return [tuple(map(int, line.split())) for line in said.splitlines()]


def signs():
    """The places of what clx shows on top of everything now."""
    said = subprocess.run([f"{home}/window", "signs"], capture_output=True, text=True, check=True)
    return [tuple(map(float, line.split())) for line in said.stdout.splitlines()]


def press_m(shift=False):
    """As by hand: CapsLock, which comes to clx as F18, and M while it is down."""
    quartz = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    make = quartz.CGEventCreateKeyboardEvent
    make.restype = ctypes.c_void_p
    make.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_bool]
    quartz.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
    quartz.CGEventSetFlags.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
    caps, m, shift_key = 79, 46, 56
    keys = [(caps, True), (m, True), (m, False), (caps, False)]
    if shift:
        keys = [(shift_key, True), *keys, (shift_key, False)]
    for key, down in keys:
        event = make(None, key, down)
        quartz.CGEventSetFlags(event, 0x20000 if shift and (key, down) != (shift_key, False) else 0)
        quartz.CGEventPost(0, event)
        time.sleep(0.06)


def notes():
    """The heights of those with words. A frame can still be there, from the last picture."""
    return [height for *_, height in signs() if height < 80]


def comes(what, seconds=10):
    """The first answer that is not empty."""
    until = time.time() + seconds
    while not (got := what()) and time.time() < until:
        time.sleep(0.05)
    return got


def agents():
    return do("? caps")[0][-1]["data"]["agents"]


def visible():
    """What one can read in the window in front, and where. Those of clx have no names."""
    items = do("? ocr")[0][-1].get("data", {}).get("items", [])
    return {it["text"]: (it["cx"], it["cy"]) for it in items}


def shows(what, text):
    check(what, comes(lambda: any(text in it for it in visible()), 15) or visible(), True)


class Stream:
    """`clx-do --json -`: write a line, read an object."""

    def __init__(self):
        pipe = subprocess.PIPE
        command = [f"{PROGRAMS}/clx-do", "--json", "-"]
        self.program = subprocess.Popen(command, stdin=pipe, stdout=pipe, text=True, env=env)

    def ask(self, line):
        self.program.stdin.write(line + "\n")
        self.program.stdin.flush()
        answer = json.loads(self.program.stdout.readline())
        return "ok" if answer["ok"] else answer["code"]


if subprocess.run(["pgrep", "-x", "clx|capslockx"], stdout=subprocess.DEVNULL).returncode == 0:
    sys.exit("another clx is running, and starting this one would end it: quit it first")

with open(f"{home}/window.swift", "w") as source:
    source.write(WINDOW)
subprocess.run(["xcrun", "swiftc", "-o", f"{home}/window", f"{home}/window.swift"], check=True)

window = patch = agent = None
log = open(f"{home}/clx.log", "w+")
clx = subprocess.Popen([f"{PROGRAMS}/capslockx", "-f"], stdout=log, stderr=log, env=env)
try:
    until = time.time() + 60
    while do("? ping")[1] and time.time() < until and clx.poll() is None:
        time.sleep(0.3)
    hello, status = do("? ping")
    check("clx answers", status, 0)
    print("     ", hello[-1].get("data"))
    window = subprocess.Popen([f"{home}/window", saved])

    # -- Off until the user turns it on
    print("     ", json.dumps(do("? caps")[0][-1].get("data")))
    for line in ("find", "k a", "m 10 10", 'click button "Save"', "? tree", "? ocr"):
        check(f"off at first: {line}", end(line), "not_allowed")

    # -- Reading only
    allow(read=True)
    goes_well("reading is on at once", 'wait window "clx-do test" 30s')
    found = do('find button "Save"')[0][-1].get("elements", [])
    check("finds one button", [(it["role"], it["name"]) for it in found], [("Button", "Save")])
    for line in ("k a", "m 10 10", 'click button "Save"', 'fill inputbox "Name" with "x"'):
        check(f"still off: {line}", end(line), "not_allowed")
    check("nothing was clicked", os.path.exists(saved), False)

    # -- Both
    allow(read=True, act=True)
    odd = "你好 é % { 😀"
    goes_well(
        "fills in the window",
        f"""fill inputbox "Name" with "{odd}"
fill inputbox "Notes" with "one\\ntwo"
type ", three" into inputbox "Notes"
assert checkbox "Remember me" off
click checkbox "Remember me"
wait checkbox "Remember me" on 3s
turn on checkbox "Remember me"
choose "Large" in popupbutton "Size"
assert button "Later" disabled
click button "Save"
wait text "Saved" 5s""",
    )
    if os.path.exists(saved):
        with open(saved) as file:
            got = json.load(file)
        want = {"name": odd, "notes": "one\ntwo, three", "remember": True, "size": "Large"}
        check("all of it has arrived", got, want)
    check("does not click what is disabled", end('click button "Later"'), "disabled")
    check("nor chooses what is not there", end('choose "Huge" in popupbutton "Size"'), "not_found")
    last, status = do('click button "Nowhere" 300ms')
    ways = (last[-1].get("code"), last[-1].get("cause"), status)
    check("the time runs out", ways, ("timeout", "not_found", 3))
    goes_well(
        "keys go where the focus is",
        """click inputbox "Name"
k w-a
k "typed"
wait inputbox "Name" value "typed" 3s
k backspace
k "D"
wait inputbox "Name" value "typeD" 3s""",
    )
    goes_well(
        "like a hand",
        """mode=human
fill inputbox "Name" with "by hand"
assert inputbox "Name" value "by hand\"""",
    )
    goes_well(
        "an open menu belongs to the window",
        """click button "More"
click menuitem "Details" 5s
wait text "Details" 5s""",
    )
    check("the pointer goes to its point", do("m 300 200\n? pos")[0][-1].get("data"), "300 200")

    # -- Pictures
    patch = subprocess.Popen([f"{home}/window", "patch"])
    on_it = (300, 429)
    picture = f"{home}/a.png"
    take = f'capture to "{picture}"'
    check("no pictures yet", end(take), "not_allowed")
    check("nor a file", os.path.exists(picture), False)
    allow(read=True, capture=True)
    time.sleep(1)
    answer = do(take)[0][-1]
    seen = (answer.get("why"), answer.get("app"), answer.get("window"))
    check("a picture of the window", seen, (None, "window", "clx-do test"))
    if answer["ok"]:
        # Somebody else's picture of the screen, for as long as the sign is there.
        subprocess.run(["screencapture", "-x", f"{home}/screen.png"], check=True)
        frame = answer["frame"]
        x, y, w, h = frame
        red, orange = (255, 0, 0), (255, 149, 0)
        (width, height), *_ = colours(f"{home}/screen.png", (0, 0))
        points = json.loads(subprocess.run(
            ["osascript", "-l", "JavaScript", "-e", 'ObjC.import("AppKit"); JSON.stringify('
             "[$.NSScreen.mainScreen.frame.size.width, $.NSScreen.mainScreen.frame.size.height])"],
            capture_output=True, text=True, check=True).stdout)
        scale = width // int(points[0])
        print(f"      frame {frame}, screen {points}, {scale} pixels for a point")
        edge = (x + 1, y + h // 2)
        at = [(px * scale, py * scale) for px, py in (edge, on_it)]
        _, sign, lies_on_it = colours(f"{home}/screen.png", (0, 0), *at)
        near = lambda a, b: all(abs(m - n) < 40 for m, n in zip(a, b))
        check("the user sees it", near(sign, orange) or sign, True)
        check("something red lies on it", near(lies_on_it, red) or lies_on_it, True)
        size, inside, beside = colours(picture, frame, on_it, (on_it[0] + 60, on_it[1]))
        check("the picture is as large as the window", size, (w, h))
        check("without what lies on it", inside, beside)
        part = do(f'capture {x} {y} 60 40 to "{picture}"')[0][-1]
        check("a part of it", (part.get("why"), part.get("frame")), (None, [x, y, 60, 40]))
        button = do('find button "Save"')[0][-1]["elements"][0]["frame"]
        part = do(f'capture button "Save" to "{picture}"')[0][-1]
        check("one element", (part.get("why"), part.get("frame")), (None, button))
        texts = do("? ocr")[0][-1]
        words = " ".join(it["text"] for it in texts.get("data", {}).get("items", []))
        check("reads the texts in it", "Remember me" in words or (words, texts.get("why")), True)
        beyond = f"{x - 9} {y} 60 40"
        for line in (f'capture {beyond} to "{picture}"', f'capture screen to "{picture}"',
                     f"? ocr {beyond}", "? ocr screen"):
            check(f"not beyond it: {line.split(' to ')[0]}", end(line), "not_allowed")
        allow(read=True, capture=True, whole_screen=True)
        # The first one leaves its sign, which must not be in the second.
        whole = do(f'{take}\ncapture screen to "{picture}"')[0][-1]
        check("the whole screen", whole.get("why") or whole["frame"], [0, 0, *map(int, points)])
        if whole["ok"]:
            _, lies_on_it, sign = colours(picture, whole["frame"], on_it, edge)
            check("with what lies there", near(lies_on_it, red) or lies_on_it, True)
            check("but not the sign", not near(sign, orange) or sign, True)
    allow(read=True, act=True)

    # -- Line by line, and turned off meanwhile
    stream = Stream()
    check("an answer for a line", stream.ask('click checkbox "Remember me"'), "ok")
    allow(read=True)
    check("off at once", stream.ask('click checkbox "Remember me"'), "not_allowed")
    check("then nothing more", stream.ask('find button "Save"'), "skipped")
    check("until", stream.ask("resume"), "ok")
    check("reading goes on", stream.ask('find button "Save"'), "ok")
    stream.program.stdin.close()
    check("the stream ends", stream.program.wait(10), 1)

    # -- The user calls an agent
    calls = f"{home}/calls.log"

    def listen(*how):
        with open(calls, "a") as into:
            command = [f"{PROGRAMS}/clx-do", "--listen", *how, "Test agent"]
            return subprocess.Popen(command, stdout=into, env=env)

    def called():
        """What has come since the last look, without the time."""
        with open(calls) as file:
            lines = file.read().splitlines()
        open(calls, "w").close()
        return [re.sub(r"^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d  ", "", line) for line in lines]

    allow(read=True, act=True, capture=True)
    press_m()
    shows("without one, clx shows how to connect one", "No agent is connected yet")
    check("a window of clx itself is not for programs", end("find"), "no_window")
    taken = do(f'capture to "{picture}"')[0][-1]
    check("but one can see it", taken.get("window"), "Connect an agent")
    x, y = visible().get("Copy", (0, 0))
    goes_well("what to give to it can be copied", f"m {x} {y}\nclick")
    shows("and the button says so", "Copied")
    copied = subprocess.run(["pbpaste"], capture_output=True, text=True).stdout
    wanted = f'\n{PROGRAMS}/clx-do --listen --once "your name"\n'
    check("all of it", wanted in copied or copied, True)
    agent = listen()
    shows("it shows who has come", "Connected: Test agent")
    agent.kill()
    shows("and who has left", "Test agent does not listen now")
    press_m()
    goes_well("the same keys close it, and the last app goes on", 'wait button "Save" 10s')

    agent = listen()
    check("clx knows who listens", comes(agents), ["Test agent"])
    press_m()
    pressed = 'CLX+M pressed, in front: "window"'
    check("the agent hears it", comes(called), [pressed])
    check("and the user sees that", len(comes(notes, 2)), 1)
    allow()
    press_m()
    check("without a look at the screen", comes(called), ["CLX+M pressed"])
    agent.kill()
    check("it has left", comes(lambda: not agents()), True)
    agent = listen("--once")
    check("another one", comes(agents), ["Test agent"])
    allow(read=True, act=True)
    press_m()
    check("hears it too", comes(called), [pressed])
    check("and ends", agent.wait(10), 0)
    check("its note goes", comes(lambda: not notes()), True)
    press_m()
    check("it is at work now, and the user sees that", len(comes(notes, 2)), 1)
    check("and nothing else", do('assert window "clx-do test"')[1], 0)
    allow(read=True, act=True, capture=True)
    press_m(shift=True)
    shows("with Shift it always shows", "Connect")
    press_m(shift=True)
    goes_well("and goes again", 'wait button "Save" 10s')
    goes_well("a window has buttons of its own", 'click windowbutton "Close"')
    check("it is gone", do('wait not window "clx-do test" 5s')[1], 0)

    # -- The same page and the same lines as on Windows
    texts = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../ipc/tests")
    subprocess.run(["open", "-a", "Safari", shutil.copy(f"{texts}/shop.html", home)], check=True)
    goes_well("a page in a browser", 'wait window "Tea shop*" timeout 60s')
    goes_well("another program comes to the front", 'open app "finder"\nassert app "Finder"')
    goes_well("and then the page again", 'switch to window "Tea shop*"\nassert app "Safari"')
    with open(f"{texts}/shop.clx") as lines:
        goes_well("the same lines as on Windows", lines.read())
    goes_well("its tab closes", 'assert window "Tea shop*"\nk w-w')

    # -- Without clx
    clx.terminate()
    clx.wait(15)
    check("and clx-do says so", do("? ping")[1], 2)
finally:
    for program in (window, patch, agent, clx):
        if program and program.poll() is None:
            program.kill()
    log.seek(0)
    text = log.read()
    log.close()
    if failed or sys.exc_info()[0]:
        print("---- what clx said\n" + text)
    shutil.rmtree(home, ignore_errors=True)
sys.exit(f"{len(failed)} of these are wrong: {'; '.join(failed)}" if failed else print("all good"))
