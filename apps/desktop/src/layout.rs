// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Video rectangle math. The page sends CSS pixels once; on a window resize the plane follows the
//! 1920x1080 stage, which the page letterboxes in the viewport.

const BASE_WIDTH: f64 = 1920.0;
const BASE_HEIGHT: f64 = 1080.0;

/// A rectangle in the coordinates of the page stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn stage(viewport_width: f64, viewport_height: f64) -> (f64, f64, f64) {
    let scale = (viewport_width / BASE_WIDTH).min(viewport_height / BASE_HEIGHT);
    let scale = if scale > 0.0 { scale } else { 1.0 };
    (scale, (viewport_width - BASE_WIDTH * scale) / 2.0, (viewport_height - BASE_HEIGHT * scale) / 2.0)
}

/// From viewport pixels (CSS or physical, the unit of `viewport_*`) to stage coordinates.
pub fn to_stage(x: f64, y: f64, width: f64, height: f64, viewport_width: f64, viewport_height: f64) -> StageRect {
    let (scale, left, top) = stage(viewport_width, viewport_height);
    StageRect { x: (x - left) / scale, y: (y - top) / scale, width: width / scale, height: height / scale }
}

/// From stage coordinates to whole viewport pixels.
pub fn from_stage(rect: StageRect, viewport_width: f64, viewport_height: f64) -> (i32, i32, i32, i32) {
    let (scale, left, top) = stage(viewport_width, viewport_height);
    (
        (rect.x * scale + left).round() as i32,
        (rect.y * scale + top).round() as i32,
        (rect.width * scale).round() as i32,
        (rect.height * scale).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_screen_video_stays_full_screen_after_a_resize() {
        let rect = to_stage(0.0, 0.0, 1280.0, 720.0, 1280.0, 720.0);
        assert_eq!(from_stage(rect, 1920.0, 1080.0), (0, 0, 1920, 1080));
    }

    #[test]
    fn a_preview_follows_the_letterboxed_stage() {
        // quarter-size preview at the top right of a 16:9 viewport, then the window gets taller
        let rect = to_stage(640.0, 0.0, 640.0, 360.0, 1280.0, 720.0);
        assert_eq!(from_stage(rect, 1280.0, 920.0), (640, 100, 640, 360));
    }
}
