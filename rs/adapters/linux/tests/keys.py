#!/usr/bin/env python3
"""Does every key of a keyboard come through clx, and what may programs do with clx-do?

usage: sudo python3 keys.py <folder with capslockx and clx-do>

Makes a keyboard of software, starts clx, which grabs it, and reads what the virtual device
of clx gives to the system. Needs /dev/uinput and /dev/input. Nothing is typed anywhere else,
but meanwhile clx has grabbed the real keyboards too, so for these seconds they do nothing.
"""

import fcntl
import glob
import json
import os
import select
import struct
import subprocess
import sys
import tempfile
import threading
import time

PROGRAMS = os.path.abspath(sys.argv[1])
EV_KEY, EV_REL = 1, 2
EVENT = "llHHi"
UI_SET_EVBIT, UI_SET_KEYBIT, UI_DEV_CREATE = 0x40045564, 0x40045565, 0x5501
UI_DEV_SETUP, EVIOCGNAME, EVIOCGRAB = 0x405C5503, 0x81004506, 0x40044590

home = tempfile.TemporaryDirectory()
env = {"PATH": os.environ["PATH"], "HOME": home.name}
failed = []


def check(what, got, want):
    print("ok  " if got == want else "BAD ", what)
    if got != want:
        print(f"      got  {got}\n      want {want}")
        failed.append(what)


def keyboard(name, keys):
    fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
    fcntl.ioctl(fd, UI_SET_EVBIT, EV_KEY)
    for key in keys:
        fcntl.ioctl(fd, UI_SET_KEYBIT, key)
    fcntl.ioctl(fd, UI_DEV_SETUP, struct.pack("HHHH80sI", 3, 1, 1, 1, name.encode(), 0))
    fcntl.ioctl(fd, UI_DEV_CREATE)
    return fd


def tap(fd, key):
    for value in (1, 0):
        now = struct.pack(EVENT, 0, 0, EV_KEY, key, value) + struct.pack(EVENT, 0, 0, 0, 0, 0)
        os.write(fd, now)
        time.sleep(0.02)


def listen(name):
    """Opens the device of that name, once it is there."""
    for _ in range(100):
        for path in glob.glob("/dev/input/event*"):
            fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
            found = fcntl.ioctl(fd, EVIOCGNAME, bytes(256)).split(b"\0")[0]
            if found == name.encode():
                return fd
            os.close(fd)
        time.sleep(0.05)
    sys.exit(f"there is no device `{name}`")


def heard(fd, wait=0.4):
    events, size = [], struct.calcsize(EVENT)
    while select.select([fd], [], [], wait)[0]:
        data = os.read(fd, size * 64)
        for at in range(0, len(data), size):
            _, _, kind, code, value = struct.unpack(EVENT, data[at : at + size])
            if kind:
                events.append((kind, code, value))
    return events


def taps(*keys):
    return [(EV_KEY, key, value) for key in keys for value in (1, 0)]


def do(*lines, stdin=None):
    command = [f"{PROGRAMS}/clx-do", "--json", *lines]
    ended = subprocess.run(command, input=stdin, capture_output=True, text=True, env=env, timeout=30)
    return ended.returncode, [json.loads(line) for line in ended.stdout.splitlines()]


def codes(*lines, stdin=None):
    return [answer.get("code", "ok") for answer in do(*lines, stdin=stdin)[1]]


ESC, ONE, TWO, FOUR, MINUS, CTRL, A, SEMICOLON, SHIFT, C, SLASH = 1, 2, 3, 5, 12, 29, 30, 39, 42, 46, 53

real = keyboard("a real keyboard", range(1, 128))
os.close(listen("a real keyboard"))
with tempfile.TemporaryFile("w+") as log:
    clx = subprocess.Popen([f"{PROGRAMS}/capslockx"], stdout=log, stderr=log, env=env)
    try:
        system = listen("CapsLockX")
        fcntl.ioctl(system, EVIOCGRAB, 1)
        time.sleep(1)
        heard(system, 0.1)

        for key in (ONE, ESC, SEMICOLON, SLASH, A):
            tap(real, key)
        check("the keys of the user come through", heard(system), taps(ONE, ESC, SEMICOLON, SLASH, A))

        check("programs may do nothing at first", (codes("k 1"), heard(system)), (["not_allowed"], []))
        os.makedirs(f"{home.name}/.config/CapsLockX")
        with open(f"{home.name}/.config/CapsLockX/config.json", "w") as settings:
            settings.write('{"clx_do_act": true}')
        check("a key", (codes("k 1"), heard(system)), (["ok"], taps(ONE)))
        combo = [(EV_KEY, CTRL, 1), *taps(C), (EV_KEY, CTRL, 0)]
        check("a combo", (codes("k c-c"), heard(system)), (["ok"], combo))
        text = [(EV_KEY, SHIFT, 1), *taps(A), (EV_KEY, SHIFT, 0), *taps(MINUS, ONE, SLASH)]
        check("a text", (codes('k "A-1/"'), heard(system)), (["ok"], text))
        # All of it, also what is longer than the memory of the kernel for one reader.
        letters = "qwertyuiop" * 40
        seen = []
        reader = threading.Thread(target=lambda: seen.extend(heard(system, 1)))
        reader.start()
        ways = codes(f'k "{letters}"')
        reader.join()
        check("a long text", (ways, len(seen)), (["ok"], 2 * len(letters)))
        check("in its order", seen, taps(*[16 + "qwertyuiop".index(c) for c in letters]))
        moved = [(EV_REL, 0, 5), (EV_REL, 1, -3)]
        check("the pointer", (codes("m +5 -3"), heard(system)), (["ok"], moved))
        check("the wheel, in notches", (codes("scroll down 3"), heard(system)), (["ok"], [(EV_REL, 8, -1)]))
        for line in ('k "a é"', "m 5 5", "drag 1 1 -> 5 5", 'click button "Save"', "? tree", "? pos"):
            check(f"not here: {line}", (codes(line), heard(system, 0.1)), (["not_supported"], []))
        ways = codes("-", stdin="k 2\nfrobnicate\nk 3\nresume\nk 4\n")
        check("a stream", ways, ["ok", "bad_line", "skipped", "ok", "ok"])
        check("and what it typed", heard(system), taps(TWO, FOUR))
    finally:
        clx.terminate()
        clx.wait()
        log.seek(0)
        print(log.read())
check("without clx", (do("k 1")[0], codes("k 1")), (2, ["not_running"]))
sys.exit(f"{len(failed)} failed" if failed else 0)
