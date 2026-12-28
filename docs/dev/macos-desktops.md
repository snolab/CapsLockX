# Desktops (Spaces) on a Mac

macOS has no public API for desktops. The code in `rs/adapters/macos/src/spaces.rs` reads them
through SkyLight and does the rest with things that a user could do too. This note says why it
does it this way, because Apple closes some of the other ways with each version.

## What the code does

| Task | How | Time on macOS 27.0.1 |
|---|---|---|
| Read the desktops | `SLSCopyManagedDisplaySpaces` | |
| Go to desktop N, one display | the system shortcut "Switch to Desktop N" (symbolic hot key 117 + N, up to 16) | 0.3 to 0.4 s, for any distance |
| The same, several displays, or to a full-screen app | Ctrl+← and Ctrl+→, one desktop at a time, with the pointer on that display | 1 to 1.2 s for each desktop |
| Take a window along | `CoreDockSendDragWindowMessage`: the Dock believes that the window is being dragged and takes it along | 0.5 to 1.2 s together with the switch |
| Add a desktop | open Mission Control, press its "+" through Accessibility, close it with Escape | about 1 s for one |

- "Switch to Desktop N" is off for most people. It is turned on for one press and then off
  again. The settings file did not change in our tests. If CapsLockX dies in this moment, the
  shortcut stays on until the user logs out.
- A posted arrow key needs the flags Control, SecondaryFn and NumericPad. With Control alone
  nothing happens.
- After a shortcut one more key-up with the real modifiers is posted, see `tap_with_flags`.
  Otherwise macOS can go on counting Control as held.
- Mission Control belongs to the process WindowManager on macOS 27, and to the Dock before.
- The Dock must be told that the drag is over, or the swipes of the trackpad stop working.
  CapsLockX also says so when it starts, for one that was killed in this moment.
- The window gets the focus only when it has arrived. Earlier, macOS would jump back to it.
- When the app in use has no window, macOS names no app in use at all (`AXFocusedApplication`
  answers "no value"). The code then finds the app with the window on top, asks it for
  `AXFrontmost`, and takes nothing along if the answer is no.
- A window of CapsLockX itself is never taken along. Accessibility asks its own process on the
  calling thread, and AppKit ends a program that touches a window outside the main thread.

## What it does not do

- **`SLSBridged…` operations** move windows and switch desktops without any key, but
  WindowManager refuses them from macOS 27.3.
- **A made-up swipe of the trackpad** is faster (0.05 to 0.2 s), but its data changed in
  macOS 27.0 and a wrong value can leave the screen black. The Dock also ignores it while it
  takes a window along.
- **Holding the window by its title bar** with the mouse button works too. But it takes the
  pointer away from the user, and where the title bar has tabs or buttons it can press one.
- **`SLSManagedDisplaySetCurrentSpace`** changes the number of the desktop but not what is on
  the screen.

## Not tried

Several displays, desktops that all displays share, and every macOS version other than 27.0.1.
On 27.3 other programs take windows along in the same way. Whether the settings of System
Integrity Protection make a difference is not known either.
