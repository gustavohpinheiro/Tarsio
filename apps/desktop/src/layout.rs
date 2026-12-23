// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Video rectangle math. The page fills the window and sends CSS pixels; while the window is being
//! resized the plane keeps its share of the client area, until the page sends the new rectangle.

/// A rectangle as fractions of the client area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Share {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// From viewport pixels (CSS or physical, the unit of `viewport_*`) to shares of the viewport.
pub fn to_share(x: f64, y: f64, width: f64, height: f64, viewport_width: f64, viewport_height: f64) -> Share {
    let (across, down) = (viewport_width.max(1.0), viewport_height.max(1.0));
    Share { x: x / across, y: y / down, width: width / across, height: height / down }
}

/// From shares to whole viewport pixels.
pub fn from_share(share: Share, viewport_width: f64, viewport_height: f64) -> (i32, i32, i32, i32) {
    (
        (share.x * viewport_width).round() as i32,
        (share.y * viewport_height).round() as i32,
        (share.width * viewport_width).round() as i32,
        (share.height * viewport_height).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_screen_video_stays_full_screen_after_a_resize() {
        let share = to_share(0.0, 0.0, 1280.0, 720.0, 1280.0, 720.0);
        assert_eq!(from_share(share, 900.0, 1400.0), (0, 0, 900, 1400));
    }

    #[test]
    fn a_preview_keeps_its_place_in_the_window() {
        let share = to_share(640.0, 0.0, 640.0, 360.0, 1280.0, 720.0);
        assert_eq!(from_share(share, 2560.0, 1440.0), (1280, 0, 1280, 720));
    }

    #[test]
    fn the_page_rectangle_is_the_window_rectangle() {
        let share = to_share(100.0, 50.0, 400.0, 225.0, 1500.0, 950.0);
        assert_eq!(from_share(share, 1500.0, 950.0), (100, 50, 400, 225));
    }
}
