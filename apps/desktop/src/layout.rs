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

/// A rectangle in CSS or physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }
}

/// Whole-pixel `(x, y, width, height)` rectangles for the clipping box and the video inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClippedPixels {
    pub clip: (i32, i32, i32, i32),
    pub video: (i32, i32, i32, i32),
}

/// Video surface rectangle and the visible clip box it may not draw outside of, both as client shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clipped {
    pub surface: Share,
    pub clip: Share,
}

/// From viewport pixels (CSS or physical, the unit of `viewport_*`) to shares of the viewport.
pub fn to_share(x: f64, y: f64, width: f64, height: f64, viewport_width: f64, viewport_height: f64) -> Share {
    let (across, down) = (viewport_width.max(1.0), viewport_height.max(1.0));
    Share { x: x / across, y: y / down, width: width / across, height: height / down }
}

/// From CSS surface and clip rectangles in a `css_width` wide viewport to shares of a
/// `(client_width, client_height)` physical viewport (handles DPI scale automatically).
pub fn clipped_shares(surface: Rect, clip: Rect, css_width: f64, client_width: f64, client_height: f64) -> Clipped {
    let factor = client_width / css_width.max(1.0);
    Clipped {
        surface: to_share(
            surface.x * factor,
            surface.y * factor,
            surface.width * factor,
            surface.height * factor,
            client_width,
            client_height,
        ),
        clip: to_share(
            clip.x * factor,
            clip.y * factor,
            clip.width * factor,
            clip.height * factor,
            client_width,
            client_height,
        ),
    }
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

/// `(clip_in_backdrop, video_in_clip)` in whole viewport pixels.
pub fn place_clipped(placed: Clipped, viewport_width: f64, viewport_height: f64) -> ClippedPixels {
    let clip = from_share(placed.clip, viewport_width, viewport_height);
    let (sx, sy, sw, sh) = from_share(placed.surface, viewport_width, viewport_height);
    ClippedPixels { clip, video: (sx - clip.0, sy - clip.1, sw, sh) }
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

    #[test]
    fn zoomed_fullscreen_video_clips_to_box_across_resizes_and_dpi() {
        // 4:3 zoomed inside 16:9 at 1280x720 CSS on a 150% DPI display (1920x1080 physical)
        let placed = clipped_shares(
            Rect::new(0.0, -120.0, 1280.0, 960.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            1280.0,
            1920.0,
            1080.0,
        );
        assert_eq!(
            place_clipped(placed, 1920.0, 1080.0),
            ClippedPixels { clip: (0, 0, 1920, 1080), video: (0, -180, 1920, 1440) }
        );
        assert_eq!(
            place_clipped(placed, 2560.0, 1440.0),
            ClippedPixels { clip: (0, 0, 2560, 1440), video: (0, -240, 2560, 1920) }
        );
    }

    #[test]
    fn zoomed_live_preview_never_expands_clip_box_and_unzooms_cleanly() {
        // 16:9 zoomed inside a 4:3 live preview box at (100, 50, 400, 300) CSS on a 1280x720 viewport
        let zoomed = clipped_shares(
            Rect::new(33.0, 50.0, 533.0, 300.0),
            Rect::new(100.0, 50.0, 400.0, 300.0),
            1280.0,
            1280.0,
            720.0,
        );
        assert_eq!(
            place_clipped(zoomed, 1280.0, 720.0),
            ClippedPixels { clip: (100, 50, 400, 300), video: (-67, 0, 533, 300) }
        );
        // returning to auto puts the video back at (0, 0) inside the box
        let normal = clipped_shares(
            Rect::new(100.0, 87.5, 400.0, 225.0),
            Rect::new(100.0, 87.5, 400.0, 225.0),
            1280.0,
            2560.0,
            1440.0,
        );
        assert_eq!(
            place_clipped(normal, 2560.0, 1440.0),
            ClippedPixels { clip: (200, 175, 800, 450), video: (0, 0, 800, 450) }
        );
    }
}
