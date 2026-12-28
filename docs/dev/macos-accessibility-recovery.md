# When the keys do nothing on a Mac

CapsLockX needs the Accessibility permission for its keyboard hook, a `CGEventTap`. That it
is running does not mean that the hook works.

## Find out

1. Open the menu of the menu bar icon. The first line says whether the keys work, and
   "Troubleshooting…" what to do.
2. In the log, `CGEventTap installed` means that macOS gave us the hook, and
   `first event received` that keys arrive.
3. A build without a stable signature is a new app for macOS each time. The old entry in the
   list is still there and switched on, but does nothing for the new build. `build.sh` signs
   with a development certificate if there is one. "Open System Settings" in the
   Troubleshooting window removes the old entry, but only for the app. A CapsLockX that a
   terminal has started uses the permission of the terminal, and the window names it.

## What CapsLockX does

- Without the permission it asks for it, keeps its icon and goes on by itself as soon as the
  permission is there. The app also shows a guide.
- If macOS refuses the hook although the permission is there, it tries again every second. It
  no longer ends, because nothing would start it again.
- CapsLock stays a normal key until the permission is there, and becomes one again while macOS
  refuses the hook. If a CapsLockX that was killed has left it without a function, the next one
  repairs that, but only if CapsLock is one of its triggers. Otherwise the mapping to F18 can be
  the user's own, for another program.

## Rules for the code

- Ask `permission::may_control()` before every `CGEventTapCreate`. Without the permission the
  call can wait for ever.
- Never wait for the permission with a blocked main thread. macOS remembers the answer inside
  the process and corrects it with a notification, and that one arrives in the run loop of the
  main thread. In 2026 a build that slept there never saw the permission it had been given,
  until it was started again.
- Do not send the user to the list of permissions while the hook works, see below.

## Not solved

If the permission is taken away while CapsLockX runs, the keyboard can stop in every app until
CapsLockX ends or gets the permission back. The mouse still works, so quit it in the menu. We
know this from the code of macOS 27.0.1 and from reports about other programs, and have not
tried it.
