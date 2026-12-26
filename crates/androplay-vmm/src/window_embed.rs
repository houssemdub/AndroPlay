//! Win32 window discovery, borderless styling, and multi-instance grid arrangement.

use anyhow::Result;
#[cfg(not(windows))]
use anyhow::bail;

/// Screen-space rectangle used for positioning emulator windows in a grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    /// Left coordinate in pixels.
    pub x: i32,
    /// Top coordinate in pixels.
    pub y: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

/// Computes non-overlapping grid rectangles for `count` windows across `screen_w` × `screen_h`.
pub fn compute_grid_rects(count: usize, screen_w: i32, screen_h: i32) -> Vec<WindowRect> {
    if count == 0 || screen_w <= 0 || screen_h <= 0 {
        return Vec::new();
    }

    let cols = (count as f64).sqrt().ceil() as i32;
    let rows = ((count as i32) + cols - 1) / cols;
    let cell_w = (screen_w / cols).max(1);
    let cell_h = (screen_h / rows).max(1);

    (0..count)
        .map(|idx| {
            let i = idx as i32;
            let col = i % cols;
            let row = i / cols;
            WindowRect {
                x: col * cell_w,
                y: row * cell_h,
                width: cell_w,
                height: cell_h,
            }
        })
        .collect()
}

/// Finds the first visible top-level window (`HWND` as `isize`) belonging to `pid`.
pub fn find_main_window_by_pid(pid: u32) -> Option<isize> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
        };

        struct SearchState {
            target_pid: u32,
            hwnd: isize,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let state = &mut *(lparam as *mut SearchState);
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut window_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut window_pid);
            if window_pid == state.target_pid {
                state.hwnd = hwnd as isize;
                return 0;
            }
            1
        }

        let mut state = SearchState {
            target_pid: pid,
            hwnd: 0,
        };
        unsafe {
            EnumWindows(Some(enum_proc), (&mut state as *mut SearchState) as LPARAM);
        }
        if state.hwnd != 0 {
            Some(state.hwnd)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Toggles `WS_CAPTION | WS_THICKFRAME` on the given `HWND` (`hwnd_raw`) and refreshes its frame.
pub fn toggle_borderless_window(hwnd_raw: isize, borderless: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use anyhow::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_THICKFRAME,
        };

        if hwnd_raw == 0 {
            bail!("invalid null HWND");
        }
        let hwnd = hwnd_raw as HWND;
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
        let frame_bits = (WS_CAPTION | WS_THICKFRAME) as i32;
        let new_style = if borderless {
            style & !frame_bits
        } else {
            style | frame_bits
        };
        unsafe {
            SetWindowLongW(hwnd, GWL_STYLE, new_style);
        }
        let ok = unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos failed while updating frame for HWND {hwnd_raw}");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd_raw, borderless);
        bail!("borderless window toggling is only supported on Windows")
    }
}

/// Arranges all visible main windows for `pids` into a non-overlapping grid on the primary screen.
///
/// Returns the number of windows that were successfully positioned.
pub fn arrange_windows_grid(pids: &[u32]) -> Result<usize> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SetWindowPos, ShowWindow, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
            SWP_NOZORDER, SW_RESTORE,
        };

        let hwnds: Vec<isize> = pids
            .iter()
            .filter_map(|&pid| find_main_window_by_pid(pid))
            .collect();
        if hwnds.is_empty() {
            return Ok(0);
        }

        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let rects = compute_grid_rects(hwnds.len(), screen_w, screen_h);

        let mut positioned = 0usize;
        for (hwnd_raw, rect) in hwnds.into_iter().zip(rects) {
            let hwnd = hwnd_raw as HWND;
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                let ok = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if ok != 0 {
                    positioned += 1;
                }
            }
        }
        Ok(positioned)
    }
    #[cfg(not(windows))]
    {
        let _ = pids;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: WindowRect, b: WindowRect) -> bool {
        a.x < b.x + b.width
            && a.x + a.width > b.x
            && a.y < b.y + b.height
            && a.y + a.height > b.y
    }

    #[test]
    fn compute_grid_rects_distributes_windows_without_overlap() {
        assert!(compute_grid_rects(0, 1920, 1080).is_empty());

        for count in [1, 2, 3, 4, 6] {
            let rects = compute_grid_rects(count, 1920, 1080);
            assert_eq!(rects.len(), count);
            for (i, r) in rects.iter().enumerate() {
                assert!(r.width > 0 && r.height > 0);
                assert!(r.x >= 0 && r.y >= 0);
                assert!(r.x + r.width <= 1920);
                assert!(r.y + r.height <= 1080);
                for other in &rects[i + 1..] {
                    assert!(
                        !rects_overlap(*r, *other),
                        "rects {r:?} and {other:?} overlapped for count={count}"
                    );
                }
            }
        }
    }
}
