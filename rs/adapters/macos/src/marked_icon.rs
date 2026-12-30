//! The icon with a dot in the menu bar, while programs may do something through `clx-do`.
//!
//! A template picture takes the colour that the menu bar needs, but then the dot has it too.
//! So this one draws itself, each time and wherever it is shown: the menu bars of two screens
//! can be a dark and a light one.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{msg_send, AnyThread};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBezierPath, NSColor,
    NSCompositingOperation, NSGraphicsContext, NSImage, NSRectFill,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSData};
use std::ffi::c_void;

/// As wide and high as the pictures in `Data`, where `XIconBlueMarked.png` has the same dot.
const PIXELS: f64 = 128.0;
/// The middle of the dot, from the left and from the top.
const DOT: f64 = 104.0;
const RADIUS: f64 = 23.0;
/// Around the dot there is nothing.
const CLEAR: f64 = 32.0;

/// An opaque `CGContext`, which `objc2` wants to know by its name.
#[repr(C)]
struct Context([u8; 0]);

// SAFETY: that is what `-[NSGraphicsContext CGContext]` gives.
unsafe impl objc2::RefEncode for Context {
    const ENCODING_REF: objc2::Encoding =
        objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGContext", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGContextBeginTransparencyLayer(context: *mut Context, more: *const c_void);
    fn CGContextEndTransparencyLayer(context: *mut Context);
}

/// `icon` is a PNG of one colour. The picture is `points` wide and high.
pub fn with_dot(icon: &[u8], points: f64) -> Option<Retained<NSImage>> {
    let icon = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(icon))?;
    let draw = RcBlock::new(move |all: CGRect| Bool::new(paint(&icon, all)));
    let size = CGSize::new(points, points);
    Some(NSImage::imageWithSize_flipped_drawingHandler(
        size, false, &draw,
    ))
}

fn paint(icon: &NSImage, all: CGRect) -> bool {
    let Some(context) = NSGraphicsContext::currentContext() else {
        return false;
    };
    let round = |radius: f64| {
        let unit = all.size.width / PIXELS;
        let (middle, wide) = (DOT * unit, 2.0 * radius * unit);
        let origin = CGPoint::new(
            all.origin.x + middle - wide / 2.0,
            all.origin.y + all.size.height - middle - wide / 2.0,
        );
        NSBezierPath::bezierPathWithOvalInRect(CGRect::new(origin, CGSize::new(wide, wide)))
    };
    // SAFETY: the context lives until the end of this function.
    let layer: *mut Context = unsafe { msg_send![&context, CGContext] };
    // Otherwise what is behind the icon would be cut out with it.
    unsafe { CGContextBeginTransparencyLayer(layer, std::ptr::null()) };
    match is_dark() {
        true => NSColor::whiteColor().set(),
        false => NSColor::blackColor().set(),
    }
    NSRectFill(all);
    let only_there = NSCompositingOperation::DestinationIn;
    icon.drawInRect_fromRect_operation_fraction(all, CGRect::ZERO, only_there, 1.0);
    context.setCompositingOperation(NSCompositingOperation::Clear);
    round(CLEAR).fill();
    context.setCompositingOperation(NSCompositingOperation::SourceOver);
    NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 149.0 / 255.0, 0.0, 1.0).set();
    round(RADIUS).fill();
    unsafe { CGContextEndTransparencyLayer(layer) };
    true
}

/// Where it is drawn now.
fn is_dark() -> bool {
    // SAFETY: both are constants of AppKit.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let now = NSAppearance::currentDrawingAppearance();
    let nearest = now.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]));
    nearest.is_some_and(|name| &*name == dark)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_graphics::base::kCGImageAlphaPremultipliedLast;
    use core_graphics::color_space::CGColorSpace;
    use core_graphics::context::CGContext;
    use foreign_types::ForeignType;
    use objc2_app_kit::{NSAppearanceNameVibrantDark, NSAppearanceNameVibrantLight};

    /// The colour at some pixels of the picture, on a green ground.
    fn colours(image: &NSImage, appearance: &NSAppearance, at: &[(usize, usize)]) -> Vec<[u8; 3]> {
        let wide = PIXELS as usize;
        let mut pixels = vec![0u8; wide * wide * 4];
        let space = CGColorSpace::create_device_rgb();
        let bitmap = CGContext::create_bitmap_context(
            Some(pixels.as_mut_ptr().cast()),
            wide,
            wide,
            8,
            wide * 4,
            &space,
            kCGImageAlphaPremultipliedLast,
        );
        let port = bitmap.as_ptr().cast::<Context>();
        let context: Retained<NSGraphicsContext> = unsafe {
            msg_send![objc2::class!(NSGraphicsContext), graphicsContextWithCGContext: port, flipped: false]
        };
        let all = CGRect::new(CGPoint::ZERO, CGSize::new(PIXELS, PIXELS));
        let draw = RcBlock::new(|| {
            NSGraphicsContext::setCurrentContext(Some(&context));
            NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 1.0, 0.0, 1.0).set();
            NSRectFill(all);
            let over = NSCompositingOperation::SourceOver;
            image.drawInRect_fromRect_operation_fraction(all, CGRect::ZERO, over, 1.0);
            NSGraphicsContext::setCurrentContext(None);
        });
        appearance.performAsCurrentDrawingAppearance(&draw);
        drop(bitmap);
        let pixel = |&(x, y): &(usize, usize)| {
            let start = (y * wide + x) * 4;
            [pixels[start], pixels[start + 1], pixels[start + 2]]
        };
        at.iter().map(pixel).collect()
    }

    #[test]
    fn the_dot_is_orange_in_a_dark_and_in_a_light_menu_bar() {
        let image = with_dot(include_bytes!("../../../../Data/XIconWhite.png"), 18.0).unwrap();
        // The line at the right of the icon, the ring around the dot, and the dot.
        let at = [(126, 40), (104, 76), (104, 104)];
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40);
        let (green, orange) = ([0, 255, 0], [255, 149, 0]);
        for (name, colour) in unsafe {
            [
                (NSAppearanceNameAqua, [0; 3]),
                (NSAppearanceNameVibrantLight, [0; 3]),
                (NSAppearanceNameDarkAqua, [255; 3]),
                (NSAppearanceNameVibrantDark, [255; 3]),
            ]
        } {
            let appearance = NSAppearance::appearanceNamed(name).unwrap();
            // The same picture each time, as in the menu bar.
            let found = colours(&image, &appearance, &at);
            for (found, want) in found.iter().zip([colour, green, orange]) {
                assert!(near(*found, want), "{name}: {found:?} is not {want:?}");
            }
        }
    }
}
