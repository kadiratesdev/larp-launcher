//! Best-effort Windows 11 window chrome for the frameless window: rounded corners,
//! a border colour matching the theme, and the DWM drop shadow. Every call is optional;
//! on Windows 10 or when a call fails the app simply keeps its square 1px border.

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    type Hwnd = isize;

    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            thread_id: u32,
            callback: unsafe extern "system" fn(Hwnd, isize) -> i32,
            lparam: isize,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: Hwnd, attr: u32, value: *const c_void, size: u32) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: Hwnd, margins: *const Margins) -> i32;
    }

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: u32 = 2;

    unsafe extern "system" fn apply(hwnd: Hwnd, _: isize) -> i32 {
        unsafe {
            let round = DWMWCP_ROUND;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const u32 as *const c_void,
                4,
            );
            // COLORREF is 0x00BBGGRR; theme BORDER_ACTIVE is #383C48.
            let border: u32 = 0x0048_3C38;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const u32 as *const c_void,
                4,
            );
            let m = Margins { left: 1, right: 1, top: 1, bottom: 1 };
            DwmExtendFrameIntoClientArea(hwnd, &m);
        }
        0 // stop after the first top-level window of the UI thread
    }

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> i32;
    }

    /// Primary monitor work area (x, y, w, h) in logical pixels, taskbar excluded.
    pub fn work_area() -> Option<(f32, f32, f32, f32)> {
        let mut r = Rect::default();
        let ok = unsafe { SystemParametersInfoW(0x0030, 0, &mut r as *mut Rect as *mut c_void, 0) };
        if ok == 0 || r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        Some((
            r.left as f32,
            r.top as f32,
            (r.right - r.left) as f32,
            (r.bottom - r.top) as f32,
        ))
    }

    pub fn apply_to_ui_thread_window() {
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), apply, 0);
        }
    }
}

#[cfg(windows)]
pub fn apply() {
    imp::apply_to_ui_thread_window();
}

#[cfg(not(windows))]
pub fn apply() {}

#[cfg(windows)]
pub fn work_area() -> Option<(f32, f32, f32, f32)> {
    imp::work_area()
}

#[cfg(not(windows))]
pub fn work_area() -> Option<(f32, f32, f32, f32)> {
    None
}
