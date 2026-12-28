//! Accessibility: reads and presses what other programs show.
//!
//! Without the permission these calls can hang in the kernel, beyond any kill. Check
//! `permission::may_control` first.

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::geometry::{CGPoint, CGSize};
use std::ffi::c_void;

const MAX_TEXT: usize = 200;

type AXUIElementRef = *mut c_void;

extern "C" {
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> i32;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> i32;
    fn _AXUIElementGetWindow(element: AXUIElementRef, id: *mut u32) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
}

unsafe fn owned(raw: *mut c_void) -> Option<CFType> {
    (!raw.is_null()).then(|| CFType::wrap_under_create_rule(raw as CFTypeRef))
}

pub fn raw(element: &CFType) -> AXUIElementRef {
    element.as_CFTypeRef() as AXUIElementRef
}

/// An app that has stopped answering must not hold us for long.
pub fn hurry(element: &CFType) {
    unsafe { AXUIElementSetMessagingTimeout(raw(element), 0.5) };
}

pub fn app(pid: i32) -> Option<CFType> {
    unsafe { owned(AXUIElementCreateApplication(pid)) }
}

pub fn front_app() -> Option<CFType> {
    let system = unsafe { owned(AXUIElementCreateSystemWide()) }?;
    // Not `attribute`: a limit on this element would count for every call of clx.
    copy(&system, "AXFocusedApplication").or_else(|| app(crate::output::frontmost_window_pid()?))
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

pub fn press(element: &CFType) -> bool {
    let action = CFString::new("AXPress");
    hurry(element);
    unsafe { AXUIElementPerformAction(raw(element), action.as_concrete_TypeRef()) == 0 }
}

/// The first element whose attribute `name` has this text, at most `depth` levels below the
/// children.
pub fn find(parent: &CFType, name: &str, text: &str, depth: usize) -> Option<CFType> {
    let children = attribute(parent, "AXChildren")?.downcast::<CFArray>()?;
    let children: Vec<CFType> = children
        .iter()
        .map(|child| unsafe { CFType::wrap_under_get_rule(*child as CFTypeRef) })
        .collect();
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

pub fn text_of(value: &CFType) -> String {
    value
        .downcast::<CFString>()
        .map(|s| s.to_string().chars().take(MAX_TEXT).collect())
        .unwrap_or_default()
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

/// `out` must point at the struct `kind` stands for: 1 CGPoint, 2 CGSize.
unsafe fn ax_value(value: &CFType, kind: u32, out: *mut c_void) -> bool {
    value.type_of() == AXValueGetTypeID() && AXValueGetValue(value.as_CFTypeRef(), kind, out)
}
