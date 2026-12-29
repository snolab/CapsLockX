//! Reads the frame of a window or a screen.
//!
//! Also compiled into the `clx-prompt` binary, so it uses nothing from clx.

use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NSRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

extern "C" {
    fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
}

/// `[object frame]`. Main thread.
pub unsafe fn frame(object: *mut c_void) -> NSRect {
    rect(object, c"frame")
}

/// Send a message that returns a rectangle. Apple processors return it in
/// registers; Intel ones write it to a place that the caller passes, through a
/// function of its own.
unsafe fn rect(object: *mut c_void, message: &std::ffi::CStr) -> NSRect {
    let sel = sel_registerName(message.as_ptr());
    #[cfg(target_arch = "aarch64")]
    {
        extern "C" {
            fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void, ...) -> *mut c_void;
        }
        let f: extern "C" fn(*mut c_void, *mut c_void) -> NSRect =
            std::mem::transmute(objc_msgSend as *const ());
        f(object, sel)
    }
    #[cfg(target_arch = "x86_64")]
    {
        extern "C" {
            fn objc_msgSend_stret(ret: *mut NSRect, receiver: *mut c_void, sel: *mut c_void);
        }
        let mut result = NSRect::default();
        objc_msgSend_stret(&mut result, object, sel);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rectangle_arrives_whole() {
        extern "C" {
            fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
            fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void, ...) -> *mut c_void;
        }
        let sent = NSRect {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        };
        let got = unsafe {
            let make: extern "C" fn(*mut c_void, *mut c_void, NSRect) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let value = make(
                objc_getClass(c"NSValue".as_ptr()),
                sel_registerName(c"valueWithRect:".as_ptr()),
                sent,
            );
            rect(value, c"rectValue")
        };
        assert_eq!(got, sent);
    }
}
