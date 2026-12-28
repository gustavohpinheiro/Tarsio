// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! The native video plane. On Windows three child windows sit below the transparent web view: a
//! black backdrop over the whole client area (so nothing behind the app ever shows through), a
//! clipping box inside it sized to the target video box, and the window libmpv draws into inside
//! that box (so zoom never bleeds outside the box). On Linux and macOS there is no plane yet:
//! libmpv uses a window of its own (see the README for why).
//!
//! Every function here must run on the thread that owns the main window.

/// Handles of the three windows.
#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub backdrop: isize,
    pub clip: isize,
    pub video: isize,
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, RegisterClassW, SetWindowPos, ShowWindow, HWND_BOTTOM,
        SWP_NOACTIVATE, SW_HIDE, SW_SHOWNA, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_VISIBLE,
    };

    pub(super) fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    // No `WS_CLIPSIBLINGS` here on purpose: with it, the web view above clips away everything these
    // windows draw, and the page shows black instead of the video.
    fn child(class: &[u16], parent: isize, style: u32) -> Option<isize> {
        // SAFETY: `class` is a registered, NUL terminated name; `parent` is a live window.
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                style | WS_CHILD | WS_CLIPCHILDREN,
                0,
                0,
                16,
                16,
                parent as HWND,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            (!window.is_null()).then_some(window as isize)
        }
    }

    /// Creates the plane inside `parent`, with the video window hidden.
    pub fn create(parent: isize) -> Option<super::Plane> {
        let class = wide("TarsioVideo");
        // SAFETY: the class name lives across the call; registering twice only fails.
        unsafe {
            let mut definition: WNDCLASSW = std::mem::zeroed();
            definition.lpfnWndProc = Some(DefWindowProcW);
            definition.hInstance = GetModuleHandleW(std::ptr::null());
            definition.hbrBackground = GetStockObject(BLACK_BRUSH);
            definition.lpszClassName = class.as_ptr();
            RegisterClassW(&definition);
        }
        let backdrop = child(&class, parent, WS_VISIBLE)?;
        let clip = child(&class, backdrop, WS_VISIBLE)?;
        let video = child(&class, clip, 0)?;
        Some(super::Plane { backdrop, clip, video })
    }

    /// Moves a window (physical pixels of its parent) to the bottom of the sibling order, which keeps
    /// the backdrop under the web view and the video clipped to its box.
    pub fn place(window: isize, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: handle created by `create`.
        unsafe {
            SetWindowPos(window as HWND, HWND_BOTTOM, x, y, width.max(1), height.max(1), SWP_NOACTIVATE);
        }
    }

    pub fn show(window: isize, visible: bool) {
        // SAFETY: handle created by `create`.
        unsafe {
            ShowWindow(window as HWND, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn create(_parent: isize) -> Option<super::Plane> {
        None
    }
    pub fn place(_window: isize, _x: i32, _y: i32, _width: i32, _height: i32) {}
    pub fn show(_window: isize, _visible: bool) {}
}

pub use platform::{create, place, show};

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetParent, GetWindowRect, WS_POPUP,
    };

    #[test]
    fn zoomed_video_sits_inside_the_clip_window_which_bounds_it() {
        let class = platform::wide("TarsioVideo");
        // SAFETY: hidden top-level host created and destroyed within this test.
        unsafe {
            let _ = create(0);
            let host = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                1280,
                720,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            assert!(!host.is_null());
            let plane = create(host as isize).expect("plane");
            assert_eq!(GetParent(plane.clip as HWND), plane.backdrop as HWND);
            assert_eq!(GetParent(plane.video as HWND), plane.clip as HWND);

            place(plane.backdrop, 0, 0, 1280, 720);
            place(plane.clip, 800, 40, 400, 225);
            place(plane.video, 0, -38, 400, 300);

            let mut host_rect: RECT = std::mem::zeroed();
            let mut clip_rect: RECT = std::mem::zeroed();
            let mut video_rect: RECT = std::mem::zeroed();
            assert_ne!(GetWindowRect(host, &mut host_rect), 0);
            assert_ne!(GetWindowRect(plane.clip as HWND, &mut clip_rect), 0);
            assert_ne!(GetWindowRect(plane.video as HWND, &mut video_rect), 0);

            assert_eq!(clip_rect.left - host_rect.left, 800);
            assert_eq!(clip_rect.top - host_rect.top, 40);
            assert_eq!(clip_rect.right - clip_rect.left, 400);
            assert_eq!(clip_rect.bottom - clip_rect.top, 225);
            assert_eq!(video_rect.top - clip_rect.top, -38);
            assert_eq!(video_rect.bottom - video_rect.top, 300);

            DestroyWindow(host);
        }
    }
}
