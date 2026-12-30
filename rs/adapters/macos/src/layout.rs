//! Which key gives which character in the keyboard layout of the user.
//!
//! macOS sends a key by its place, and the program in front asks the layout what that means.
//! Where a US keyboard has A, a French one has Q, so Cmd+A sent to the place of A quits the
//! program there. Where the symbols are also differs between the keyboards of Japan, Europe
//! and America.
//!
//! On newer systems it is a crash to ask for the layout anywhere but on the main thread. So
//! that one writes down what all the keys give, at the start and after every change, and
//! whoever sends a key reads that.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{PoisonError, RwLock};

use capslockx_core::platform::typed_key;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::data::{CFData, CFDataRef};
use core_foundation::string::CFStringRef;
use core_graphics::event::CGEventFlags;
use objc2::MainThreadMarker;

use crate::key_map::keycode_to_cg_keycode;

const NOTHING: CGEventFlags = CGEventFlags::CGEventFlagNull;
const SHIFT: CGEventFlags = CGEventFlags::CGEventFlagShift;
const OPTION: CGEventFlags = CGEventFlags::CGEventFlagAlternate;
const COMMAND: CGEventFlags = CGEventFlags::CGEventFlagCommand;
const CONTROL: CGEventFlags = CGEventFlags::CGEventFlagControl;

/// A key to send.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub code: u16,
    /// All that is held with it.
    pub flags: CGEventFlags,
    /// The type of keyboard on which `code` means what is wanted. `None`: on every one.
    pub keyboard: Option<i64>,
}

/// The key for a character, and what it takes besides.
type Keys = HashMap<char, (u16, CGEventFlags)>;

struct Layout {
    typed: Keys,
    /// While Cmd is held. Russian has the Latin letters there, and a Dvorak layout those of
    /// QWERTY.
    command: Keys,
    keyboard: i64,
}

static LAYOUT: RwLock<Option<Layout>> = RwLock::new(None);

/// The key that gives `c` while `held` is held, with Shift or Option if it takes that. `None` if
/// there is none, also if something else would come out of all that together.
pub fn find(c: char, held: CGEventFlags) -> Option<Stroke> {
    if let Some(layout) = &*LAYOUT.read().unwrap_or_else(PoisonError::into_inner) {
        return layout.find(c, held);
    }
    let (key, shift) = typed_key(c)?;
    Some(Stroke {
        code: keycode_to_cg_keycode(key)?,
        flags: if shift { held | SHIFT } else { held },
        keyboard: None,
    })
}

/// Read the layout of the user, now and whenever it changes. On the main thread.
pub fn follow() {
    extern "C" fn changed(
        _: *const c_void,
        _: *const c_void,
        _: CFStringRef,
        _: *const c_void,
        _: *const c_void,
    ) {
        // Not at once: macOS hears of the change in the same way, and may be next.
        crate::permission::on_main(read);
    }
    // Or they come only while clx is the program in front, which it never is.
    const IMMEDIATELY: isize = 4;
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    read(main);
    unsafe {
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDistributedCenter(),
            std::ptr::null(),
            changed,
            kTISNotifySelectedKeyboardInputSourceChanged,
            std::ptr::null(),
            IMMEDIATELY,
        );
    }
}

fn read(_: MainThreadMarker) {
    let keyboard = unsafe { LMGetKbdType() };
    // An input method can have no layout of its own. It works with the second one then.
    let sources: [unsafe extern "C" fn() -> CFTypeRef; 2] = [
        TISCopyCurrentKeyboardLayoutInputSource,
        TISCopyCurrentASCIICapableKeyboardLayoutInputSource,
    ];
    let layout = sources.into_iter().find_map(|copy| {
        let table = unsafe { table_of(copy()) }?;
        Some(Layout::read(keyboard.into(), |code, held| {
            give(&table, code, held, keyboard)
        }))
    });
    if layout.is_none() {
        eprintln!("[CLX] macOS does not tell the keyboard layout, so it counts as a US one");
    }
    *LAYOUT.write().unwrap_or_else(PoisonError::into_inner) = layout;
}

impl Layout {
    /// `give`: what comes of a key, by its code and what is held.
    fn read(keyboard: i64, give: impl Fn(u16, CGEventFlags) -> Option<char>) -> Self {
        // Without Return, Tab, Space and the keypad.
        let everywhere = (0..=0x32).filter(|code| ![0x24, 0x30, 0x31].contains(code));
        let everywhere: Vec<u16> = everywhere.collect();
        let only_in_japan = [0x5D, 0x5E];
        // The first key that is found counts.
        let keys = |held: CGEventFlags, more: &[CGEventFlags]| {
            let mut keys = Keys::new();
            for codes in [&everywhere[..], &only_in_japan] {
                for more in more {
                    for code in codes {
                        if let Some(c) = give(*code, held | *more) {
                            keys.entry(c).or_insert((*code, *more));
                        }
                    }
                }
            }
            keys
        };
        Self {
            typed: keys(NOTHING, &[NOTHING, SHIFT, OPTION, SHIFT | OPTION]),
            command: keys(COMMAND, &[NOTHING, SHIFT]),
            keyboard,
        }
    }

    fn find(&self, c: char, held: CGEventFlags) -> Option<Stroke> {
        let typed = self.typed.get(&c);
        // Together with something else, Option would not only give the character.
        let simple = typed.filter(|(_, more)| !more.contains(OPTION));
        let (code, more) = if held.contains(COMMAND) {
            // A key that gives it alone, but not here, is another one while Cmd is held.
            let shifted = simple.filter(|(_, more)| more.contains(SHIFT));
            self.command.get(&c).or(shifted)
        } else if held.intersects(CONTROL | OPTION) {
            simple.or(self.command.get(&c))
        } else if held.contains(SHIFT) {
            simple
        } else {
            typed
        }?;
        Some(Stroke {
            code: *code,
            flags: held | *more,
            keyboard: Some(self.keyboard),
        })
    }
}

/// What macOS has written down about an input source, which is released here.
unsafe fn table_of(source: CFTypeRef) -> Option<CFData> {
    if source.is_null() {
        return None;
    }
    let source = CFType::wrap_under_create_rule(source);
    let table = TISGetInputSourceProperty(
        source.as_concrete_TypeRef(),
        kTISPropertyUnicodeKeyLayoutData,
    );
    (!table.is_null()).then(|| CFData::wrap_under_get_rule(table as CFDataRef))
}

/// What one key gives. Nothing if it is a dead one, which puts an accent on the next letter.
fn give(table: &CFData, code: u16, held: CGEventFlags, keyboard: u8) -> Option<char> {
    let bits = [(COMMAND, 1), (SHIFT, 2), (OPTION, 8)];
    let held = bits.iter().filter(|(flag, _)| held.contains(*flag));
    let held = held.map(|(_, bit)| bit).sum();
    const DOWN: u16 = 0;
    let (mut dead, mut length, mut text) = (0, 0, [0; 4]);
    let status = unsafe {
        UCKeyTranslate(
            table.bytes().as_ptr().cast(),
            code,
            DOWN,
            held,
            keyboard.into(),
            0,
            &mut dead,
            text.len(),
            &mut length,
            text.as_mut_ptr(),
        )
    };
    if status != 0 || dead != 0 {
        return None;
    }
    let mut chars = char::decode_utf16(text.into_iter().take(length));
    let one = chars.next()?.ok()?;
    chars.next().is_none().then_some(one)
}

#[allow(non_upper_case_globals)]
extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
    static kTISNotifySelectedKeyboardInputSourceChanged: CFStringRef;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> CFTypeRef;
    fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const c_void,
        code: u16,
        action: u16,
        held: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        most: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
    fn CFNotificationCenterGetDistributedCenter() -> *const c_void;
    fn CFNotificationCenterAddObserver(
        center: *const c_void,
        observer: *const c_void,
        callback: extern "C" fn(
            *const c_void,
            *const c_void,
            CFStringRef,
            *const c_void,
            *const c_void,
        ),
        name: CFStringRef,
        object: *const c_void,
        behavior: isize,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the keys give, as macOS has it for a US keyboard: from the place of A on in the order
    /// of their codes, where a space means nothing or a dead key. With nothing held, Shift, Option,
    /// both, Cmd, and Cmd and Shift.
    type Rows = [&'static str; 6];

    const US: Rows = [
        "asdfhgzxcv§bqweryt123465=97-80]ou[iplj'k;\\,/nm.`",
        "ASDFHGZXCV±BQWERYT!@#$^%+(&_*)}OU{IPLJ\"K:|<?NM>~",
        "åß∂ƒ˙©Ω≈ç√§∫œ∑ ®¥†¡™£¢§∞≠ª¶–•º‘ø “ π¬∆æ˚…«≤÷ µ≥ ",
        "ÅÍÎÏÓ˝¸˛Ç◊±ıŒ„´‰Áˇ⁄€‹›ﬂﬁ±·‡—°‚’Ø¨”ˆ∏ÒÔ\u{f8ff}ÆÚ»¯¿˜Â˘`",
        "asdfhgzxcv§bqweryt123465=97-80]ou[iplj'k;\\,/nm.`",
        "asdfhgzxcv§bqweryt123465=97-80]ou[iplj'k;\\,/nm.`",
    ];
    const FRENCH: Rows = [
        "qsdfhgwxcv@bazeryt&é\"'§(-çè)!à$ou ipljùkm ;=n,:<",
        "QSDFHGWXCV#BAZERYT123465_97°80*OU IPLJ%KM£.+N?/>",
        "‡Ò∂ƒÌﬁ‹≈©◊•ßæÂê®Ú†\u{f8ff}ë“‘¶{—Ç«}¡ø€œºôîπ¬ÏÙÈµ@…≠ ∞÷≤",
        "Ω∑∆·Îﬂ›⁄¢√Ÿ∫ÆÅÊ‚Ÿ™ „”’å[–Á»]ÛØ¥ŒªÔï∏|Í‰ËÓ#•±ı¿\\≥",
        "qsdfhgwxcv@bazeryt&é\"'§(-çè)!à$ou ipljùkm ;=n,:<",
        "QSDFHGWXCV#BAZERYT123465_97°80*OU IPLJ%KM£.+N?/>",
    ];
    const GERMAN: Rows = [
        "asdfhgyxcv bqwerzt123465 97ß80+ouüipljäkö#,-nm.<",
        "ASDFHGYXCV°BQWERZT!\"§$&% )/?(=*OUÜIPLJÄKÖ';_NM:>",
        "å‚∂ƒª©¥≈ç√„∫«∑€®Ω†¡“¶¢]['}|¿{≠±ø •⁄π@ºæ∆œ‘∞– µ…≤",
        "ÅÍ™ÏÓÌ‡ÙÇ◊“‹»„‰¸ˇ˝¬”#£ ﬁ˚·\\˙˜¯ØÁ°Û∏ﬂıÆˆŒ’˛—›˘÷≥",
        "asdfhgyxcv^bqwerzt123465´97ß80+ouüipljäkö#,-nm.<",
        "asdfhgyxcv°bqwerzt123465`97/80*ouüipljäkö^;_nm:>",
    ];
    /// QWERTY while Cmd is held.
    const DVORAK: Rows = [
        "aoeudi;qjk§x',.pfy123465]97[80=rg/clnh-ts\\wzbmv`",
        "AOEUDI:QJK±X\"<>PFY!@#$^%}(&{*)+RG?CLNH_TS|WZBMV~",
        "åø  ∂ …œ∆˚§≈æ≤≥πƒ¥¡™£¢§∞‘ª¶“•º≠®©÷ç¬ ˙–†ß«∑Ω∫µ√ ",
        "ÅØ´¨ÎˆÚŒÔ±˛Æ¯˘∏ÏÁ⁄€‹›ﬂﬁ’·‡”°‚±‰˝¿ÇÒ˜Ó—ˇÍ»„¸ıÂ◊` ",
        "asdfhgzxcv§bqweryt123465=97-80]ou[iplj'k;\\,/nm.`",
        "asdfhgzxcv±bqweryt!@#$^%+(&_*)}ou{iplj\"k:|<?nm>~",
    ];
    const RUSSIAN: Rows = [
        "фыварпячсм>ийцукне123465=97-80ъщгхшздоэлжёб/тью]",
        "ФЫВАРПЯЧСМ<ИЙЦУКНЕ!\"№%,:+(._;)ЪЩГХШЗДОЭЛЖЁБ?ТЬЮ[",
        "ƒыћ÷₽©ђ≈≠µ§ијџќ®њ†!@#$^%»{&–*}ъўѓ“ѕ‘∆°эљ…ё≤“™~≥]",
        "ƒЫЋ÷₽©Ђ≈≠µ±ИЈЏЌ®Њ†|\"£€¬∞«'¶—√`ЪЎЃ”Ѕ’∆•ЭЉ…Ё<„™~>[",
        "asdfhgzxcv§bqweryt123465=97-80]ou[iplj'k;\\,/nm.`",
        "ASDFHGZXCV±BQWERYT!@#$^%+(&_*)}OU{IPLJ\"K:|<?NM>~",
    ];

    fn layout(rows: Rows) -> Layout {
        let codes = (0..=0x32u16).filter(|code| ![0x24, 0x30, 0x31].contains(code));
        let codes: Vec<u16> = codes.collect();
        Layout::read(40, |code, held| {
            let row = match held.contains(COMMAND) {
                true => 4,
                false => 2 * usize::from(held.contains(OPTION)),
            };
            let row = rows[row + usize::from(held.contains(SHIFT))];
            let nth = codes.iter().position(|one| *one == code)?;
            row.chars().nth(nth).filter(|c| *c != ' ')
        })
    }

    #[test]
    fn a_character_is_where_the_layout_has_it() {
        let shift_option = SHIFT | OPTION;
        let everything = SHIFT | COMMAND;
        for (rows, c, held, code, flags) in [
            (US, 'a', COMMAND, 0x00, COMMAND),
            (US, ';', NOTHING, 0x29, NOTHING),
            (US, '?', NOTHING, 0x2C, SHIFT),
            (US, '-', CONTROL, 0x1B, CONTROL),
            (US, '+', COMMAND, 0x18, everything),
            (US, '+', everything, 0x18, everything),
            (US, 't', everything, 0x11, everything),
            (US, 'x', OPTION, 0x07, OPTION),
            (US, 'é', NOTHING, 0, NOTHING),
            (FRENCH, 'a', COMMAND, 0x0C, COMMAND),
            (FRENCH, 'q', COMMAND, 0x00, COMMAND),
            (FRENCH, 'w', COMMAND, 0x06, COMMAND),
            (FRENCH, 'z', everything, 0x0D, everything),
            (FRENCH, 'a', CONTROL, 0x0C, CONTROL),
            (FRENCH, 'a', NOTHING, 0x0C, NOTHING),
            (FRENCH, '1', NOTHING, 0x12, SHIFT),
            (FRENCH, '1', COMMAND, 0x12, everything),
            (FRENCH, '.', NOTHING, 0x2B, SHIFT),
            (FRENCH, ';', NOTHING, 0x2B, NOTHING),
            (FRENCH, 'é', NOTHING, 0x13, NOTHING),
            (FRENCH, '{', NOTHING, 0x17, OPTION),
            (FRENCH, '[', NOTHING, 0x17, shift_option),
            (GERMAN, 'z', COMMAND, 0x10, COMMAND),
            (GERMAN, 'y', CONTROL, 0x06, CONTROL),
            (GERMAN, '+', COMMAND, 0x1E, COMMAND),
            (GERMAN, '@', NOTHING, 0x25, OPTION),
            (GERMAN, '\\', NOTHING, 0x1A, shift_option),
            (DVORAK, 'c', NOTHING, 0x22, NOTHING),
            (DVORAK, 'c', COMMAND, 0x08, COMMAND),
            (DVORAK, 'c', CONTROL, 0x22, CONTROL),
            (DVORAK, 'c', OPTION, 0x22, OPTION),
            (RUSSIAN, 'ф', NOTHING, 0x00, NOTHING),
            (RUSSIAN, 'a', COMMAND, 0x00, COMMAND),
            (RUSSIAN, 'c', CONTROL, 0x08, CONTROL),
            (RUSSIAN, 'c', OPTION, 0x08, OPTION),
            (RUSSIAN, '@', COMMAND, 0x13, everything),
        ] {
            let keyboard = Some(40);
            let wanted = (c, code) != ('é', 0);
            let wanted = wanted.then_some(Stroke {
                code,
                flags,
                keyboard,
            });
            assert_eq!(layout(rows).find(c, held), wanted, "{c} {held:?}");
        }
    }

    #[test]
    fn what_no_key_gives_is_not_guessed() {
        for (rows, c, held) in [
            // `^` puts an accent on the next letter, and Option would be a part of the others.
            (FRENCH, '^', NOTHING),
            (FRENCH, '^', COMMAND),
            (GERMAN, '[', COMMAND),
            (GERMAN, '[', SHIFT),
            (GERMAN, '@', CONTROL),
            // It is A with Cmd, and nobody has asked for that.
            (RUSSIAN, 'ф', COMMAND),
            (RUSSIAN, 'a', NOTHING),
            (RUSSIAN, 'a', SHIFT),
            (US, '水', NOTHING),
        ] {
            assert_eq!(layout(rows).find(c, held), None, "{c} {held:?}");
        }
    }

    #[test]
    fn every_keyboard_gives_what_can_be_written() {
        let ascii = '!'..='~';
        for c in ascii.filter(|c| !c.is_ascii_uppercase()) {
            for held in [NOTHING, COMMAND, CONTROL, OPTION] {
                assert!(layout(US).find(c, held).is_some(), "{c} {held:?}");
                assert!(layout(DVORAK).find(c, held).is_some(), "{c} {held:?}");
            }
            let dead = "^`~".contains(c);
            for rows in [FRENCH, GERMAN] {
                assert_eq!(layout(rows).find(c, NOTHING).is_some(), !dead, "{c}");
            }
        }
    }

    /// Without what macOS says, for example in this test.
    #[test]
    fn a_us_keyboard_is_known_anyway() {
        let us = layout(US);
        for c in ('!'..='~').filter(|c| !c.is_ascii_uppercase()) {
            for held in [NOTHING, SHIFT, COMMAND, CONTROL, OPTION | COMMAND] {
                let known = find(c, held).expect("a key");
                let wanted = us.find(c, held).expect("a key");
                assert_eq!(
                    (known.code, known.flags),
                    (wanted.code, wanted.flags),
                    "{c}"
                );
            }
        }
    }
}
