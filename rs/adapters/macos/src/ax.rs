//! Accessibility: reads and presses what other programs show.
//!
//! Without the permission these calls can hang in the kernel, beyond any kill. Check
//! `permission::may_control` first.

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::CFRange;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use objc2_app_kit::NSWorkspace;
use std::ffi::c_void;

/// A text can be a whole book. Who gets only the beginning is told so.
pub const MAX_TEXT: usize = 10_000;

type AXUIElementRef = *mut c_void;

extern "C" {
    fn CFHash(of: CFTypeRef) -> usize;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        parameter: CFTypeRef,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(
        element: AXUIElementRef,
        attributes: CFArrayRef,
        options: u32,
        values: *mut CFArrayRef,
    ) -> i32;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> i32;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXUIElementIsAttributeSettable(
        element: AXUIElementRef,
        attribute: CFStringRef,
        can: *mut u8,
    ) -> i32;
    fn AXUIElementCopyElementAtPosition(
        app: AXUIElementRef,
        x: f32,
        y: f32,
        element: *mut AXUIElementRef,
    ) -> i32;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> i32;
    fn _AXUIElementGetWindow(element: AXUIElementRef, id: *mut u32) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> *mut c_void;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
}

unsafe fn owned(raw: *mut c_void) -> Option<CFType> {
    (!raw.is_null()).then(|| CFType::wrap_under_create_rule(raw as CFTypeRef))
}

fn raw(element: &CFType) -> AXUIElementRef {
    element.as_CFTypeRef() as AXUIElementRef
}

/// An app that has stopped answering must not hold us for long.
fn hurry(element: &CFType) {
    unsafe { AXUIElementSetMessagingTimeout(raw(element), 0.5) };
}

pub fn app(pid: i32) -> Option<CFType> {
    unsafe { owned(AXUIElementCreateApplication(pid)) }
}

/// The one that gets the keys. It can be without a window, and then another one has the window
/// that is on top.
pub fn front_app() -> Option<CFType> {
    let system = unsafe { owned(AXUIElementCreateSystemWide()) }?;
    // Not `attribute`: a limit on this element would count for every call of clx. On some Macs
    // it never answers.
    copy(&system, "AXFocusedApplication")
        .or_else(|| {
            let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            app(front.processIdentifier())
        })
        .or_else(|| app(crate::output::frontmost_window_pid()?))
}

pub fn attribute(element: &CFType, name: &str) -> Option<CFType> {
    hurry(element);
    copy(element, name)
}

fn copy(element: &CFType, name: &str) -> Option<CFType> {
    let name = CFString::new(name);
    let mut value: *mut c_void = std::ptr::null_mut();
    let rc = unsafe {
        AXUIElementCopyAttributeValue(raw(element), name.as_concrete_TypeRef(), &mut value)
    };
    let value = unsafe { owned(value) };
    value.filter(|_| rc == 0)
}

/// The values of several at once, in the same order. `Err` with the code of the system.
pub fn attributes(element: &CFType, names: &[&str]) -> Result<CFArray<CFType>, i32> {
    let names: Vec<CFString> = names.iter().map(|name| CFString::new(name)).collect();
    let names = CFArray::from_CFTypes(&names);
    let mut values: CFArrayRef = std::ptr::null();
    hurry(element);
    let code = unsafe {
        AXUIElementCopyMultipleAttributeValues(
            raw(element),
            names.as_concrete_TypeRef(),
            0,
            &mut values,
        )
    };
    if values.is_null() {
        return Err(code);
    }
    let values: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(values) };
    match code == 0 && values.len() == names.len() {
        true => Ok(values),
        false => Err(code),
    }
}

/// Where a text of that `length` is, also where it is out of view: x, y, width, height.
pub fn place_of_text(element: &CFType, length: usize) -> Option<(f64, f64, f64, f64)> {
    let all = CFRange::init(0, length as isize);
    let all = unsafe { owned(AXValueCreate(4, (&all as *const CFRange).cast())) }?;
    let name = CFString::new("AXBoundsForRange");
    let mut value: *mut c_void = std::ptr::null_mut();
    hurry(element);
    let rc = unsafe {
        AXUIElementCopyParameterizedAttributeValue(
            raw(element),
            name.as_concrete_TypeRef(),
            all.as_CFTypeRef(),
            &mut value,
        )
    };
    let value = unsafe { owned(value) }.filter(|_| rc == 0)?;
    let mut place = CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(0.0, 0.0));
    let is_told = unsafe { ax_value(&value, 3, (&mut place as *mut CGRect).cast()) };
    let (at, size) = (place.origin, place.size);
    (is_told && size.width > 0.0 && size.height > 0.0).then_some((
        at.x,
        at.y,
        size.width,
        size.height,
    ))
}

pub fn children(element: &CFType) -> Vec<CFType> {
    attribute(element, "AXChildren").map_or_else(Vec::new, |children| list(&children))
}

/// What is in an array. Nothing if it is none.
pub fn list(array: &CFType) -> Vec<CFType> {
    let array = array.downcast::<CFArray>();
    let all = array.iter().flat_map(|array| array.iter());
    all.map(|one| unsafe { CFType::wrap_under_get_rule(*one as CFTypeRef) })
        .collect()
}

/// The same for equal ones, but not only for those.
pub fn hash(element: &CFType) -> usize {
    unsafe { CFHash(element.as_CFTypeRef()) }
}

/// What a program has at this place of the screen.
pub fn at_point(app: &CFType, (x, y): (f64, f64)) -> Option<CFType> {
    let mut found: AXUIElementRef = std::ptr::null_mut();
    hurry(app);
    let rc = unsafe { AXUIElementCopyElementAtPosition(raw(app), x as f32, y as f32, &mut found) };
    let found = unsafe { owned(found) };
    found.filter(|_| rc == 0)
}

pub fn press(element: &CFType) -> bool {
    perform(element, "AXPress")
}

pub fn perform(element: &CFType, action: &str) -> bool {
    let action = CFString::new(action);
    hurry(element);
    unsafe { AXUIElementPerformAction(raw(element), action.as_concrete_TypeRef()) == 0 }
}

pub fn set(element: &CFType, name: &str, value: &CFType) -> bool {
    let name = CFString::new(name);
    let value = value.as_CFTypeRef();
    hurry(element);
    unsafe { AXUIElementSetAttributeValue(raw(element), name.as_concrete_TypeRef(), value) == 0 }
}

pub fn can_set(element: &CFType, name: &str) -> bool {
    let name = CFString::new(name);
    let mut can = 0;
    hurry(element);
    let rc = unsafe {
        AXUIElementIsAttributeSettable(raw(element), name.as_concrete_TypeRef(), &mut can)
    };
    rc == 0 && can != 0
}

/// The first element whose attribute `name` has this text, at most `depth` levels below the
/// children.
pub fn find(parent: &CFType, name: &str, text: &str, depth: usize) -> Option<CFType> {
    let children = children(parent);
    let is_it =
        |child: &&CFType| attribute(child, name).is_some_and(|value| text_of(&value) == text);
    children.iter().find(is_it).cloned().or_else(|| {
        let below = depth.checked_sub(1)?;
        children
            .iter()
            .find_map(|child| find(child, name, text, below))
    })
}

/// The process an element belongs to.
pub fn pid(element: &CFType) -> Option<i32> {
    let mut pid = 0;
    (unsafe { AXUIElementGetPid(raw(element), &mut pid) } == 0).then_some(pid)
}

/// The number of a window in the lists of the system.
pub fn window_id(window: &CFType) -> Option<u32> {
    let mut id = 0;
    (unsafe { _AXUIElementGetWindow(raw(window), &mut id) } == 0).then_some(id)
}

/// At most the first [`MAX_TEXT`] characters.
pub fn text_of(value: &CFType) -> String {
    value
        .downcast::<CFString>()
        .map(|s| s.to_string().chars().take(MAX_TEXT).collect())
        .unwrap_or_default()
}

/// How many characters it has, if `text_of` leaves some out.
pub fn length_of(value: &CFType) -> Option<usize> {
    let text = value.downcast::<CFString>()?;
    // It counts some characters twice, so this is never too small.
    (text.char_len() as usize > MAX_TEXT)
        .then(|| text.to_string().chars().count())
        .filter(|length| *length > MAX_TEXT)
}

pub fn point_of(value: &CFType) -> Option<(f64, f64)> {
    let mut out = CGPoint::new(0.0, 0.0);
    unsafe { ax_value(value, 1, (&mut out as *mut CGPoint).cast()) }.then_some((out.x, out.y))
}

pub fn size_of(value: &CFType) -> Option<(f64, f64)> {
    let mut out = CGSize::new(0.0, 0.0);
    unsafe { ax_value(value, 2, (&mut out as *mut CGSize).cast()) }
        .then_some((out.width, out.height))
}

/// `out` must point at the struct `kind` stands for: 1 CGPoint, 2 CGSize, 3 CGRect.
unsafe fn ax_value(value: &CFType, kind: u32, out: *mut c_void) -> bool {
    value.type_of() == AXValueGetTypeID() && AXValueGetValue(value.as_CFTypeRef(), kind, out)
}
