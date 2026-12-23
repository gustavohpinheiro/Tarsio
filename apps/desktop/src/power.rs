// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

//! Keeps the computer and the screen awake while a video plays. Windows keeps this per thread, so
//! call it always from the same one (the window thread). Elsewhere libmpv's `stop-screensaver`
//! does the job.

pub fn keep_awake(awake: bool) {
    #[cfg(windows)]
    // SAFETY: no pointers involved.
    unsafe {
        use windows_sys::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        let flags = if awake { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
        SetThreadExecutionState(flags);
    }
    #[cfg(not(windows))]
    let _ = awake;
}
