//! Where a click on an element goes.

/// The part of an element that a click has to hit, in its middle. Frames are x, y, width and
/// height.
///
/// That is all of it, except for a checkbox on macOS: it can be much wider than its words, and
/// in the empty rest nothing happens. Not so a radio button, because the tabs of a window are
/// some too, and at their left end is what closes them.
pub fn clicked_part<T: PartialOrd + Copy>(role: &str, frame: [T; 4]) -> [T; 4] {
    match cfg!(target_os = "macos") {
        true => on_macos(role, frame),
        false => frame,
    }
}

fn on_macos<T: PartialOrd + Copy>(role: &str, frame: [T; 4]) -> [T; 4] {
    let [x, y, w, h] = frame;
    match role == "CheckBox" && w > h {
        true => [x, y, h, h],
        false => frame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_hits_the_box_of_a_wide_checkbox() {
        let wide = [100, 50, 380, 24];
        assert_eq!(on_macos("CheckBox", wide), [100, 50, 24, 24]);
        for other in ["Button", "RadioButton"] {
            assert_eq!(on_macos(other, wide), wide);
        }
        // Only the box itself, as in a page.
        let small = [1.0, 2.0, 13.0, 16.0];
        assert_eq!(on_macos("CheckBox", small), small);
        let expected = match cfg!(target_os = "macos") {
            true => [100, 50, 24, 24],
            false => wide,
        };
        assert_eq!(clicked_part("CheckBox", wide), expected);
    }
}
