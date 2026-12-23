// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Size and position of the main window between runs.

use std::path::Path;

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

pub fn parse(text: &str) -> Option<Geometry> {
    let value: Value = serde_json::from_str(text).ok()?;
    Some(Geometry {
        x: i32::try_from(value["x"].as_i64()?).ok()?,
        y: i32::try_from(value["y"].as_i64()?).ok()?,
        width: u32::try_from(value["width"].as_u64()?).ok().filter(|w| *w >= 320)?,
        height: u32::try_from(value["height"].as_u64()?).ok().filter(|h| *h >= 240)?,
        maximized: value["maximized"].as_bool().unwrap_or(false),
    })
}

pub fn load(path: &Path) -> Option<Geometry> {
    parse(&std::fs::read_to_string(path).ok()?)
}

pub fn save(path: &Path, g: Geometry) {
    let text = json!({"x": g.x, "y": g.y, "width": g.width, "height": g.height, "maximized": g.maximized});
    // losing the window position is harmless
    let _ = std::fs::write(path, text.to_string());
}

/// What to write on close: the window as it is, or, when it is maximized, the size and position it
/// goes back to. Without knowing them nothing is written, rather than the size of the screen.
pub fn to_save(current: Geometry, restored: Option<Geometry>) -> Option<Geometry> {
    if !current.maximized {
        return Some(current);
    }
    restored.map(|g| Geometry { maximized: true, ..g })
}

/// Whether the title bar would be reachable on a monitor given as (x, y, width, height).
pub fn visible_on(g: Geometry, monitor: (i32, i32, u32, u32)) -> bool {
    let (x, y, width, height) = monitor;
    let center = i64::from(g.x) + i64::from(g.width) / 2;
    center >= i64::from(x)
        && center < i64::from(x) + i64::from(width)
        && g.y >= y - 16
        && i64::from(g.y) < i64::from(y) + i64::from(height) - 32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: Geometry = Geometry { x: 100, y: 50, width: 1280, height: 720, maximized: false };

    #[test]
    fn reads_what_it_wrote() {
        let path = std::env::temp_dir().join(format!("tarsio-window-{}.json", std::process::id()));
        save(&path, SAVED);
        assert_eq!(load(&path), Some(SAVED));
        let _ = std::fs::remove_file(path);
        assert_eq!(parse(r#"{"x":0,"y":0,"width":1,"height":1}"#), None);
    }

    #[test]
    fn closing_maximized_keeps_the_restored_size() {
        let screen = Geometry { x: 0, y: 0, width: 1920, height: 1080, maximized: true };
        assert_eq!(to_save(screen, Some(SAVED)), Some(Geometry { maximized: true, ..SAVED }));
        assert_eq!(to_save(screen, None), None);
        assert_eq!(to_save(SAVED, None), Some(SAVED));
    }

    #[test]
    fn a_window_of_a_removed_monitor_is_not_restored() {
        assert!(visible_on(SAVED, (0, 0, 1920, 1080)));
        assert!(!visible_on(Geometry { x: 4000, ..SAVED }, (0, 0, 1920, 1080)));
    }
}
