//! Which key gives which character in the keyboard layout of the window in front.
//!
//! Every window can have its own, and clx has the one that it was started with. So the place of
//! a key has to be asked of the window's: where a US keyboard has A, a French one has Q.

use std::iter::once;

use capslockx_core::KeyCode;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, MapVirtualKeyExW, MapVirtualKeyW, ToUnicodeEx, VkKeyScanExW, HKL,
    MAPVK_VK_TO_VSC,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::vk::keycode_to_vk;

/// A key to send. Windows goes by `scan`, its place on the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub vk: u16,
    pub scan: u16,
}

impl Key {
    /// One that is at the same place in every layout.
    pub fn by_place(key: KeyCode) -> Self {
        let vk = keycode_to_vk(key);
        let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) } as u16;
        Self { vk, scan }
    }
}

/// How to send `key` with `mods`: the key, and all that is held with it. `None` if it is named
/// after a character that no key gives, also if something else would come out of all that
/// together.
pub fn find(key: KeyCode, mods: &[KeyCode]) -> Option<(Key, Vec<KeyCode>)> {
    match key.character() {
        Some(c) => find_character(c, mods, of_the_front()),
        None => Some((Key::by_place(key), mods.to_vec())),
    }
}

fn of_the_front() -> HKL {
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let layout = GetKeyboardLayout(thread);
        // A console does not tell.
        match layout.is_invalid() {
            true => GetKeyboardLayout(0),
            false => layout,
        }
    }
}

fn find_character(c: char, mods: &[KeyCode], layout: HKL) -> Option<(Key, Vec<KeyCode>)> {
    const SHIFT: u8 = 1;
    const ALT_GR: u8 = 6;
    let alone = mods.iter().all(|m| *m == KeyCode::LShift);
    let (vk, takes) = if !alone && c.is_ascii_alphanumeric() {
        // Programs know these keys by their names, with or without Shift.
        (c.to_ascii_uppercase() as u16, 0)
    } else {
        let one = u16::try_from(c as u32).ok()?;
        let [vk, takes] = unsafe { VkKeyScanExW(one, layout) }.to_le_bytes();
        (vk.into(), takes)
    };
    let more: &[KeyCode] = match takes {
        0 => &[],
        SHIFT => &[KeyCode::LShift],
        // Together with something else, AltGr would not only give the character.
        ALT_GR if mods.is_empty() => &[KeyCode::LCtrl, KeyCode::RAlt],
        7 if mods.is_empty() => &[KeyCode::LShift, KeyCode::LCtrl, KeyCode::RAlt],
        _ => return None,
    };
    let scan = unsafe { MapVirtualKeyExW(vk.into(), MAPVK_VK_TO_VSC, layout) } as u16;
    let key = Key { vk, scan };
    if scan == 0 || (alone && !gives(key, takes, c, layout)) {
        return None;
    }
    let more = more.iter().filter(|m| !mods.contains(m));
    Some((key, mods.iter().chain(more).copied().collect()))
}

/// Not if it is a dead key, which puts an accent on the next letter.
fn gives(key: Key, takes: u8, c: char, layout: HKL) -> bool {
    let mut held = [0; 256];
    for (nth, vk) in [0x10, 0x11, 0x12].into_iter().enumerate() {
        if takes >> nth & 1 == 1 {
            held[vk] = 0x80;
        }
    }
    const CHANGE_NOTHING: u32 = 4;
    let mut text = [0; 4];
    let (vk, scan) = (key.vk.into(), key.scan.into());
    let length = unsafe { ToUnicodeEx(vk, scan, &held, &mut text, CHANGE_NOTHING, layout) };
    length == 1 && once(text[0]).eq(c.encode_utf16(&mut [0; 2]).iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayoutList, LoadKeyboardLayoutW, UnloadKeyboardLayout, KLF_NOTELLSHELL,
    };
    use KeyCode::{LAlt, LCtrl, LShift, LWin, RAlt};

    fn loaded() -> Vec<HKL> {
        let mut all = vec![HKL::default(); 64];
        let count = unsafe { GetKeyboardLayoutList(Some(&mut all)) };
        all.truncate(count as usize);
        all
    }

    /// The place of the key and what is held, if Windows has this layout.
    fn found(layout: PCWSTR, c: char, mods: &[KeyCode]) -> Option<Option<(u16, Vec<KeyCode>)>> {
        let layout = unsafe { LoadKeyboardLayoutW(layout, KLF_NOTELLSHELL) }.ok()?;
        Some(find_character(c, mods, layout).map(|(key, held)| (key.scan, held)))
    }

    #[test]
    fn a_character_is_where_the_layout_has_it() {
        let before = loaded();
        let (us, french) = (w!("00000409"), w!("0000040C"));
        let (german, russian) = (w!("00000407"), w!("00000419"));
        for (layout, c, mods, wanted) in [
            (us, 'a', &[LCtrl][..], Some((0x1E, &[LCtrl][..]))),
            (us, ';', &[], Some((0x27, &[]))),
            (us, '?', &[], Some((0x35, &[LShift]))),
            (us, '+', &[LCtrl], Some((0x0D, &[LCtrl, LShift]))),
            (us, '+', &[LShift], Some((0x0D, &[LShift]))),
            (us, 'é', &[], None),
            (french, 'a', &[LCtrl], Some((0x10, &[LCtrl]))),
            (french, 'a', &[], Some((0x10, &[]))),
            (french, 'q', &[LWin, LAlt], Some((0x1E, &[LWin, LAlt]))),
            (french, '1', &[], Some((0x02, &[LShift]))),
            (french, '1', &[LCtrl], Some((0x02, &[LCtrl]))),
            (french, 'é', &[], Some((0x03, &[]))),
            (french, '@', &[], Some((0x0B, &[LCtrl, RAlt]))),
            (french, '@', &[LCtrl], None),
            (german, 'z', &[LCtrl], Some((0x15, &[LCtrl]))),
            // It puts an accent on the next letter.
            (german, '^', &[], None),
            (russian, 'a', &[], None),
            (russian, 'a', &[LCtrl], Some((0x1E, &[LCtrl]))),
            (russian, 'ф', &[], Some((0x1E, &[]))),
        ] {
            let Some(found) = found(layout, c, mods) else {
                eprintln!("skipped {c}: this Windows does not have the layout");
                continue;
            };
            let wanted = wanted.map(|(scan, held)| (scan, held.to_vec()));
            assert_eq!(found, wanted, "{c} {mods:?}");
        }
        // The keyboard menu of whoever runs this stays as it was.
        for layout in loaded().into_iter().filter(|one| !before.contains(one)) {
            let _ = unsafe { UnloadKeyboardLayout(layout) };
        }
    }

    #[test]
    fn other_keys_are_where_they_always_are() {
        let (key, held) = find(KeyCode::Enter, &[LCtrl]).unwrap();
        assert_eq!((key.vk, key.scan, held), (0x0D, 0x1C, vec![LCtrl]));
    }
}
