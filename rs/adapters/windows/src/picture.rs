//! A picture of a window or of a part of the screen. Points are pixels.

use std::mem::{size_of, MaybeUninit};

use crate::screen_read::BUSY;
use capslockx_core::access::Access;
use capslockx_core::platform::Area;
use windows::core::{Error, Result as ComResult};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC,
    MonitorFromRect, MonitorFromWindow, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt,
    BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC, HGDIOBJ,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowRect, IsIconic, SendMessageTimeoutW, PW_RENDERFULLCONTENT,
    SMTO_ABORTIFHUNG, WDA_NONE, WM_NULL,
};

/// Whether its program takes messages now. Many calls would wait for that for ever.
pub fn answers(window: HWND) -> bool {
    let (none, nothing, wait) = (WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG);
    let answer = unsafe { SendMessageTimeoutW(window, WM_NULL, none, nothing, wait, 1000, None) };
    answer.0 != 0
}

pub fn area_of(rect: RECT) -> Area {
    let RECT {
        left,
        top,
        right,
        bottom,
    } = rect;
    (left, top, right - left, bottom - top)
}

/// Where one can see it. Around most windows there is room for dragging their borders, which
/// belongs to them as well.
pub fn visible_frame(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe {
        let into = (&mut rect as *mut RECT).cast();
        let size = size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, into, size).is_err() {
            GetWindowRect(window, &mut rect).ok()?;
        }
        if IsIconic(window).as_bool() {
            return None;
        }
    }
    Some(area_of(rect)).filter(|(_, _, w, h)| *w > 0 && *h > 0)
}

const GONE: &str = "no_window: the window is gone";

/// `area` of a window with what is open on it, or else of the screen.
pub fn take(window: Option<u64>, area: Area) -> Result<Picture, String> {
    let (x, y, width, height) = area;
    let failed = |e: Error| format!("cannot take a picture: {e}");
    crate::output::able(Access::Capture)?;
    let Some(window) = window else {
        let (right, bottom) = (x.saturating_add(width), y.saturating_add(height));
        let place = RECT {
            left: x,
            top: y,
            right,
            bottom,
        };
        if unsafe { MonitorFromRect(&place, MONITOR_DEFAULTTONULL) }.is_invalid() {
            return Err("not_found: that is on no screen".into());
        }
        crate::sign::hide();
        return Picture::of_screen(area).map_err(failed);
    };
    let window = HWND(window as *mut _);
    let picture = Picture::new(width, height).map_err(failed)?;
    // Only a menu can be open on one that is hidden.
    if crate::screen_read::is_seen(window) {
        picture.add(window, x, y)?;
    }
    // The lowest first.
    for popup in crate::screen_read::popups_of(window).into_iter().rev() {
        match picture.add(popup, x, y) {
            // It has just closed.
            Err(why) if why == GONE => {}
            drawn => drawn?,
        }
    }
    Ok(picture)
}

/// Blue, green, red and one more for each pixel, from the top row down.
pub struct Picture {
    dc: HDC,
    bitmap: HBITMAP,
    /// What the context had before.
    before: HGDIOBJ,
    pixels: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Picture {
    /// Where nothing is, it is grey.
    fn new(width: i32, height: i32) -> ComResult<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the top row first.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = MaybeUninit::uninit();
        // SAFETY: a bitmap of its own, with room for the pixels until it is deleted. Where they
        // are is written by the time that there is a bitmap.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let to = pixels.as_mut_ptr();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, to, None, 0);
            let bitmap = bitmap.inspect_err(|_| {
                let _ = DeleteDC(dc);
            })?;
            let picture = Self {
                dc,
                bitmap,
                before: SelectObject(dc, bitmap),
                pixels: pixels.assume_init().cast(),
                width,
                height,
            };
            picture.pixels.write_bytes(0x80, picture.size());
            Ok(picture)
        }
    }

    fn of_screen((x, y, width, height): Area) -> ComResult<Self> {
        let picture = Self::new(width, height)?;
        unsafe {
            let screen = GetDC(None);
            let how = SRCCOPY | CAPTUREBLT;
            let copied = BitBlt(picture.dc, 0, 0, width, height, screen, x, y, how);
            ReleaseDC(None, screen);
            copied?;
        }
        Ok(picture)
    }

    /// Lets a window draw itself where it is, whatever else lies on it. The picture begins at
    /// (x, y) of the screen.
    fn add(&self, window: HWND, x: i32, y: i32) -> Result<(), String> {
        const PRIVATE: &str = "not_supported: this program keeps its window out of pictures";
        let failed = |e: Error| format!("cannot take a picture of this window: {e}");
        let seen = visible_frame(window).ok_or(GONE)?;
        let mut whole = RECT::default();
        unsafe {
            GetWindowRect(window, &mut whole).map_err(|_| GONE)?;
            // It would be black, and nobody would know why.
            let mut kept_private = 0;
            let known = GetWindowDisplayAffinity(window, &mut kept_private);
            if known.is_ok() && kept_private != WDA_NONE.0 {
                return Err(PRIVATE.into());
            }
        }
        if !answers(window) {
            return Err(BUSY.into());
        }
        let whole = area_of(whole);
        let scale = scale_of(window);
        let own = |n: i32| (f64::from(n) / scale).round() as i32;
        let drawn = Self::new(own(whole.2).max(1), own(whole.3).max(1)).map_err(failed)?;
        let how = PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT);
        unsafe {
            let is_drawn = PrintWindow(window, drawn.dc, how).as_bool();
            if !is_drawn {
                return Err(failed(Error::from_win32()));
            }
        }
        let from = (
            own(seen.0 - whole.0),
            own(seen.1 - whole.1),
            own(seen.2),
            own(seen.3),
        );
        let to = (seen.0 - x, seen.1 - y, seen.2, seen.3);
        drawn.copy(from, self, to).map_err(failed)
    }

    fn copy(&self, from: Area, to: &Self, (x, y, w, h): Area) -> ComResult<()> {
        let copied = unsafe {
            SetStretchBltMode(to.dc, HALFTONE);
            let (left, top, width, height) = from;
            StretchBlt(
                to.dc, x, y, w, h, self.dc, left, top, width, height, SRCCOPY,
            )
        };
        copied.ok()
    }

    pub fn enlarged(&self, times: i32) -> ComResult<Self> {
        let large = Self::new(self.width * times, self.height * times)?;
        let all = |picture: &Self| (0, 0, picture.width, picture.height);
        self.copy(all(self), &large, all(&large))?;
        Ok(large)
    }

    fn size(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    pub fn pixels(&self) -> &[u8] {
        // SAFETY: the bitmap has so many, and lives as long as this.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.pixels, self.size())
        }
    }

    pub fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let (pixels, _) = self.pixels().as_chunks();
        let colours = pixels.iter().flat_map(|[b, g, r, _]| [*r, *g, *b]);
        let colours: Vec<u8> = colours.collect();
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&colours)?;
        writer.finish()?;
        Ok(file)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: both are its own.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A program that does not know about the scale of the display draws small, and Windows
/// enlarges it so many times.
fn scale_of(window: HWND) -> f64 {
    let (mut display, mut same) = (0, 0);
    let own = unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut display, &mut same);
        GetDpiForWindow(window)
    };
    match (display, own) {
        (0, _) | (_, 0) => 1.0,
        (display, own) => f64::from(display) / f64::from(own),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_becomes_a_file() {
        let picture = Picture::new(3, 2).unwrap();
        assert_eq!(picture.pixels(), [0x80; 24]);
        // SAFETY: the first of six pixels.
        unsafe { picture.pixels.copy_from([1, 2, 3, 0].as_ptr(), 4) };
        let large = picture.enlarged(2).unwrap();
        assert_eq!((large.width, large.height), (6, 4));
        assert_eq!(large.pixels()[..3], [1, 2, 3]);
        let file = picture.png().unwrap();
        let mut reader = png::Decoder::new(&file[..]).read_info().unwrap();
        let mut colours = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut colours).unwrap();
        assert_eq!(colours[..6], [3, 2, 1, 0x80, 0x80, 0x80]);
    }
}
