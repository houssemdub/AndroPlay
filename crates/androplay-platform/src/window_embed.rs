//! Win32 window discovery, borderless styling, monitor enumeration, and window snapping.

#[cfg(not(windows))]
use crate::error::bail;
use crate::error::Result;

/// Screen-space rectangle used for positioning emulator windows.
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

/// Screen-space snap target region within a monitor's work area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapRegion {
    /// Center the window at its current size within the work area.
    Center,
    /// Snap to the left half of the work area.
    LeftHalf,
    /// Snap to the right half of the work area.
    RightHalf,
    /// Snap to the top-left quadrant of the work area.
    TopLeft,
    /// Snap to the top-right quadrant of the work area.
    TopRight,
    /// Snap to the bottom-left quadrant of the work area.
    BottomLeft,
    /// Snap to the bottom-right quadrant of the work area.
    BottomRight,
    /// Fill the entire monitor work area (respecting the taskbar).
    MaximizeWorkArea,
}

/// Display monitor geometry and metadata returned by [`enumerate_monitors`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Zero-based monitor enumeration index.
    pub index: usize,
    /// Monitor device name (e.g. `\\.\DISPLAY1`).
    pub name: String,
    /// Usable work area rectangle (`rcWork`, excluding taskbar and docked toolbars).
    pub work_rect: WindowRect,
    /// Full monitor bounds rectangle (`rcMonitor`).
    pub full_rect: WindowRect,
    /// Whether this monitor is the primary Windows display.
    pub is_primary: bool,
}

const MIN_WINDOW_DIM: u32 = 240;

/// Computes a window size fitted inside `(target_w, target_h)`, optionally preserving
/// the `(guest_w, guest_h)` aspect ratio, with a minimum dimension of 240×240.
pub fn compute_aspect_fitted_size(
    target_w: u32,
    target_h: u32,
    guest_w: u32,
    guest_h: u32,
    lock_aspect: bool,
) -> (u32, u32) {
    let max_w = target_w.max(MIN_WINDOW_DIM);
    let max_h = target_h.max(MIN_WINDOW_DIM);

    if !lock_aspect || guest_w == 0 || guest_h == 0 {
        return (max_w, max_h);
    }

    let aspect = guest_w as f64 / guest_h as f64;
    let h_from_w = (max_w as f64 / aspect).round() as u32;
    let (w, h) = if h_from_w <= max_h {
        (max_w, h_from_w)
    } else {
        let w_from_h = (max_h as f64 * aspect).round() as u32;
        (w_from_h, max_h)
    };

    (w.max(MIN_WINDOW_DIM), h.max(MIN_WINDOW_DIM))
}

/// Scales `(guest_w, guest_h)` by `scale_percent` (`25..=200`) and clamps cleanly to fit inside `work_rect`.
pub fn compute_scaled_window_size(
    guest_w: u32,
    guest_h: u32,
    scale_percent: u16,
    work_rect: WindowRect,
) -> (u32, u32) {
    let pct = scale_percent.clamp(25, 200) as f64 / 100.0;
    let max_w = (work_rect.width.max(1) as u32).max(MIN_WINDOW_DIM);
    let max_h = (work_rect.height.max(1) as u32).max(MIN_WINDOW_DIM);

    if guest_w == 0 || guest_h == 0 {
        return (
            ((720.0 * pct).round() as u32).clamp(MIN_WINDOW_DIM, max_w),
            ((1280.0 * pct).round() as u32).clamp(MIN_WINDOW_DIM, max_h),
        );
    }

    let desired_w = ((guest_w as f64) * pct).round() as u32;
    let desired_h = ((guest_h as f64) * pct).round() as u32;
    compute_aspect_fitted_size(
        desired_w.min(max_w),
        desired_h.min(max_h),
        guest_w,
        guest_h,
        true,
    )
}

/// Computes a [`WindowRect`] spanning the full usable height of `work_rect`, with width
/// aspect-fitted to `(guest_w, guest_h)` (falling back to 9:16 if either is 0).
///
/// When `current_x` is `Some(x)`, the horizontal position is preserved (clamped within `work_rect`);
/// otherwise the window is horizontally centered in `work_rect`.
pub fn compute_full_height_rect(
    work_rect: WindowRect,
    guest_w: u32,
    guest_h: u32,
    current_x: Option<i32>,
) -> WindowRect {
    let max_w = (work_rect.width.max(1) as u32).max(MIN_WINDOW_DIM);
    let max_h = (work_rect.height.max(1) as u32).max(MIN_WINDOW_DIM);
    let (gw, gh) = if guest_w == 0 || guest_h == 0 {
        (9, 16)
    } else {
        (guest_w, guest_h)
    };
    let (w, h) = compute_aspect_fitted_size(max_w, max_h, gw, gh, true);
    let w_i32 = (w as i32).min(work_rect.width.max(1));
    let h_i32 = (h as i32).min(work_rect.height.max(1));
    let max_x = work_rect.x + (work_rect.width - w_i32).max(0);
    let x = match current_x {
        Some(cx) => cx.clamp(work_rect.x, max_x),
        None => work_rect.x + (work_rect.width - w_i32).max(0) / 2,
    };
    WindowRect {
        x,
        y: work_rect.y,
        width: w_i32,
        height: h_i32,
    }
}

/// Computes a [`WindowRect`] centered inside `work_rect`, clamping dimensions so it fits cleanly.
pub fn compute_centered_rect(work_rect: WindowRect, width: i32, height: i32) -> WindowRect {
    let w = width.max(MIN_WINDOW_DIM as i32).min(work_rect.width.max(1));
    let h = height
        .max(MIN_WINDOW_DIM as i32)
        .min(work_rect.height.max(1));
    let x = work_rect.x + (work_rect.width - w).max(0) / 2;
    let y = work_rect.y + (work_rect.height - h).max(0) / 2;
    WindowRect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Computes the exact [`WindowRect`] for `region` inside `work_rect`.
pub fn compute_snap_rect(
    region: SnapRegion,
    work_rect: WindowRect,
    current_w: i32,
    current_h: i32,
) -> WindowRect {
    let wx = work_rect.x;
    let wy = work_rect.y;
    let ww = work_rect.width.max(1);
    let wh = work_rect.height.max(1);
    let half_w = (ww / 2).max(1);
    let rem_w = (ww - half_w).max(1);
    let half_h = (wh / 2).max(1);
    let rem_h = (wh - half_h).max(1);

    match region {
        SnapRegion::Center => {
            let w = current_w.max(1).min(ww);
            let h = current_h.max(1).min(wh);
            WindowRect {
                x: wx + (ww - w) / 2,
                y: wy + (wh - h) / 2,
                width: w,
                height: h,
            }
        }
        SnapRegion::LeftHalf => WindowRect {
            x: wx,
            y: wy,
            width: half_w,
            height: wh,
        },
        SnapRegion::RightHalf => WindowRect {
            x: wx + half_w,
            y: wy,
            width: rem_w,
            height: wh,
        },
        SnapRegion::TopLeft => WindowRect {
            x: wx,
            y: wy,
            width: half_w,
            height: half_h,
        },
        SnapRegion::TopRight => WindowRect {
            x: wx + half_w,
            y: wy,
            width: rem_w,
            height: half_h,
        },
        SnapRegion::BottomLeft => WindowRect {
            x: wx,
            y: wy + half_h,
            width: half_w,
            height: rem_h,
        },
        SnapRegion::BottomRight => WindowRect {
            x: wx + half_w,
            y: wy + half_h,
            width: rem_w,
            height: rem_h,
        },
        SnapRegion::MaximizeWorkArea => WindowRect {
            x: wx,
            y: wy,
            width: ww,
            height: wh,
        },
    }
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

/// Finds the first visible top-level window (`HWND` as `isize`) belonging to `pid`
/// or any of its descendant processes.
pub fn find_main_window_by_pid(pid: u32) -> Option<isize> {
    #[cfg(windows)]
    {
        if let Some(hwnd) = find_visible_window_for_exact_pid(pid) {
            return Some(hwnd);
        }
        for child_pid in crate::hardware::find_descendant_pids(pid) {
            if let Some(hwnd) = find_visible_window_for_exact_pid(child_pid) {
                return Some(hwnd);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Scores a candidate visible window for [`find_main_window_by_pid`].
///
/// Prefers unowned, non-toolwindow, titled windows (especially Android Emulator /
/// QEMU display windows) over floating Qt toolbars or auxiliary palettes.
fn score_window_candidate(
    title: &str,
    is_toolwindow: bool,
    has_owner: bool,
    width: i32,
    height: i32,
) -> Option<i64> {
    if width <= 50 || height <= 50 {
        return None;
    }
    let mut score: i64 = 0;
    if !is_toolwindow {
        score += 1_000_000_000;
    }
    if !has_owner {
        score += 500_000_000;
    }
    if !title.is_empty() {
        score += 500_000_000;
    }
    if title.contains("Android Emulator") || title.contains("QEMU") {
        score += 500_000_000;
    }
    let area = (width as i64).saturating_mul(height as i64);
    score += area.min(400_000_000);
    Some(score)
}

#[cfg(windows)]
fn find_visible_window_for_exact_pid(pid: u32) -> Option<isize> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
    };

    struct SearchState {
        target_pid: u32,
        best_hwnd: isize,
        best_score: i64,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SearchState);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut window_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut window_pid);
        if window_pid != state.target_pid {
            return 1;
        }

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let is_toolwindow = (ex_style & WS_EX_TOOLWINDOW) != 0;
        let has_owner = !GetWindow(hwnd, GW_OWNER).is_null();

        let mut title_buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let title = if len > 0 {
            String::from_utf16_lossy(&title_buf[..len as usize])
        } else {
            String::new()
        };

        if let Some(score) = score_window_candidate(&title, is_toolwindow, has_owner, width, height)
        {
            if score > state.best_score {
                state.best_score = score;
                state.best_hwnd = hwnd as isize;
            }
        }
        1
    }

    let mut state = SearchState {
        target_pid: pid,
        best_hwnd: 0,
        best_score: i64::MIN,
    };
    unsafe {
        EnumWindows(Some(enum_proc), (&mut state as *mut SearchState) as LPARAM);
    }
    if state.best_hwnd != 0 {
        Some(state.best_hwnd)
    } else {
        None
    }
}

/// Toggles `WS_CAPTION | WS_THICKFRAME` on the given `HWND` (`hwnd_raw`) and refreshes its frame.
pub fn toggle_borderless_window(hwnd_raw: isize, borderless: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION, WS_THICKFRAME,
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

        let work_rect = enumerate_monitors()
            .into_iter()
            .find(|m| m.is_primary)
            .map(|m| m.work_rect)
            .unwrap_or_else(|| WindowRect {
                x: 0,
                y: 0,
                width: unsafe { GetSystemMetrics(SM_CXSCREEN) },
                height: unsafe { GetSystemMetrics(SM_CYSCREEN) },
            });
        let rects: Vec<WindowRect> =
            compute_grid_rects(hwnds.len(), work_rect.width, work_rect.height)
                .into_iter()
                .map(|r| WindowRect {
                    x: work_rect.x + r.x,
                    y: work_rect.y + r.y,
                    width: r.width,
                    height: r.height,
                })
                .collect();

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

#[cfg(windows)]
fn rect_from_win32(r: windows_sys::Win32::Foundation::RECT) -> WindowRect {
    WindowRect {
        x: r.left,
        y: r.top,
        width: (r.right - r.left).max(1),
        height: (r.bottom - r.top).max(1),
    }
}

#[cfg(windows)]
fn monitor_info_for_handle(
    hmonitor: windows_sys::Win32::Graphics::Gdi::HMONITOR,
    index: usize,
) -> Option<MonitorInfo> {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO, MONITORINFOEXW};
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            hmonitor,
            (&mut info as *mut MONITORINFOEXW) as *mut MONITORINFO,
        )
    };
    if ok == 0 {
        return None;
    }
    let nul_pos = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(&info.szDevice[..nul_pos]);
    Some(MonitorInfo {
        index,
        name,
        work_rect: rect_from_win32(info.monitorInfo.rcWork),
        full_rect: rect_from_win32(info.monitorInfo.rcMonitor),
        is_primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
    })
}

/// Enumerates all active display monitors with their work-area and full-monitor bounds.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
        use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

        unsafe extern "system" fn enum_proc(
            hmonitor: HMONITOR,
            _hdc: HDC,
            _lprc: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let monitors = &mut *(lparam as *mut Vec<MonitorInfo>);
            let idx = monitors.len();
            if let Some(info) = monitor_info_for_handle(hmonitor, idx) {
                monitors.push(info);
            }
            1
        }

        let mut monitors: Vec<MonitorInfo> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(enum_proc),
                (&mut monitors as *mut Vec<MonitorInfo>) as LPARAM,
            );
        }
        monitors
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Returns the current screen-space bounding rectangle of `hwnd`.
pub fn get_window_bounds(hwnd: isize) -> Result<WindowRect> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::{HWND, RECT};
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetWindowRect(hwnd as HWND, &mut rect) };
        if ok == 0 {
            bail!("GetWindowRect failed for HWND {hwnd}");
        }
        Ok(rect_from_win32(rect))
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        bail!("get_window_bounds is only supported on Windows")
    }
}

/// Resizes `hwnd` to `(width, height)`, optionally locking the `(guest_w, guest_h)` aspect ratio,
/// and returns the applied `(width, height)`.
pub fn resize_window_to_size(
    hwnd: isize,
    width: u32,
    height: u32,
    guest_w: u32,
    guest_h: u32,
    lock_aspect: bool,
) -> Result<(u32, u32)> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let (w, h) = compute_aspect_fitted_size(width, height, guest_w, guest_h, lock_aspect);
        let ok = unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                0,
                0,
                w as i32,
                h as i32,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos failed while resizing HWND {hwnd}");
        }
        Ok((w, h))
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, width, height, guest_w, guest_h, lock_aspect);
        bail!("resize_window_to_size is only supported on Windows")
    }
}

/// Moves and resizes `hwnd` to `rect` without changing Z-order or stealing focus.
pub fn set_window_rect(hwnd: isize, rect: WindowRect) -> Result<()> {
    set_window_rect_impl(hwnd, rect, false)
}

/// Non-blocking move-only helper using `SWP_NOSIZE | SWP_ASYNCWINDOWPOS`.
///
/// Moves an SDL/OpenGL window (QEMU/Crosvm) without sending `WM_SIZE` or resizing its
/// OpenGL swapchain.
pub fn move_window_async(hwnd: isize, x: i32, y: i32) -> Result<()> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let ok = unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos(move) failed for HWND {hwnd}");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, x, y);
        bail!("move_window_async is only supported on Windows")
    }
}

/// Non-blocking variant of [`set_window_rect`] using `SWP_ASYNCWINDOWPOS`.
///
/// Safe to call across process boundaries on SDL/OpenGL windows (QEMU/Crosvm) without
/// stalling or deadlocking their message pump during VirGL initialization.
pub fn set_window_rect_async(hwnd: isize, rect: WindowRect) -> Result<()> {
    set_window_rect_impl(hwnd, rect, true)
}

fn set_window_rect_impl(hwnd: isize, rect: WindowRect, async_pos: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
        if async_pos {
            flags |= SWP_ASYNCWINDOWPOS;
        }
        let ok = unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                rect.x,
                rect.y,
                rect.width.max(MIN_WINDOW_DIM as i32),
                rect.height.max(MIN_WINDOW_DIM as i32),
                flags,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos failed while positioning HWND {hwnd}");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, rect, async_pos);
        bail!("set_window_rect is only supported on Windows")
    }
}

/// Sets or clears the always-on-top (`HWND_TOPMOST` / `HWND_NOTOPMOST`) flag for `hwnd`.
pub fn set_window_always_on_top(hwnd: isize, enabled: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use crate::error::bail;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let insert_after = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let ok = unsafe {
            SetWindowPos(
                hwnd as HWND,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos failed while updating always-on-top for HWND {hwnd}");
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, enabled);
        bail!("set_window_always_on_top is only supported on Windows")
    }
}

/// Toggles borderless monitor-filling fullscreen on `hwnd`, or restores `WS_OVERLAPPEDWINDOW`
/// sized to the monitor's work area when `enabled` is `false`.
pub fn set_window_fullscreen(hwnd: isize, enabled: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use crate::error::{bail, ResultExt};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, HWND_TOP, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOZORDER, WS_OVERLAPPEDWINDOW, WS_POPUP,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let hwnd_ptr = hwnd as HWND;
        let hmonitor = unsafe { MonitorFromWindow(hwnd_ptr, MONITOR_DEFAULTTONEAREST) };
        let monitor = monitor_info_for_handle(hmonitor, 0)
            .context("failed to query monitor info for HWND")?;

        let style = unsafe { GetWindowLongW(hwnd_ptr, GWL_STYLE) };
        if enabled {
            let new_style = (style & !(WS_OVERLAPPEDWINDOW as i32)) | (WS_POPUP as i32);
            unsafe {
                SetWindowLongW(hwnd_ptr, GWL_STYLE, new_style);
            }
            let r = monitor.full_rect;
            let ok = unsafe {
                SetWindowPos(
                    hwnd_ptr,
                    HWND_TOP,
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE,
                )
            };
            if ok == 0 {
                bail!("SetWindowPos failed while entering fullscreen for HWND {hwnd}");
            }
        } else {
            let new_style = (style & !(WS_POPUP as i32)) | (WS_OVERLAPPEDWINDOW as i32);
            unsafe {
                SetWindowLongW(hwnd_ptr, GWL_STYLE, new_style);
            }
            let r = monitor.work_rect;
            let ok = unsafe {
                SetWindowPos(
                    hwnd_ptr,
                    std::ptr::null_mut(),
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                )
            };
            if ok == 0 {
                bail!("SetWindowPos failed while exiting fullscreen for HWND {hwnd}");
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, enabled);
        bail!("set_window_fullscreen is only supported on Windows")
    }
}

/// Snaps `hwnd` to `region` within the specified monitor's work area (or the window's
/// nearest monitor when `monitor_index` is `None`), returning the applied [`WindowRect`].
pub fn snap_window_to_region(
    hwnd: isize,
    region: SnapRegion,
    monitor_index: Option<usize>,
) -> Result<WindowRect> {
    #[cfg(windows)]
    {
        use crate::error::{bail, ResultExt};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
        };

        if hwnd == 0 {
            bail!("invalid null HWND");
        }
        let hwnd_ptr = hwnd as HWND;

        let work_rect = match monitor_index {
            Some(idx) => enumerate_monitors()
                .into_iter()
                .find(|m| m.index == idx)
                .map(|m| m.work_rect)
                .with_context(|| format!("monitor index {idx} not found"))?,
            None => {
                let hmonitor = unsafe { MonitorFromWindow(hwnd_ptr, MONITOR_DEFAULTTONEAREST) };
                monitor_info_for_handle(hmonitor, 0)
                    .context("failed to query monitor info for HWND")?
                    .work_rect
            }
        };

        let bounds = get_window_bounds(hwnd)?;
        let target = compute_snap_rect(region, work_rect, bounds.width, bounds.height);

        unsafe {
            ShowWindow(hwnd_ptr, SW_RESTORE);
        }
        let ok = unsafe {
            SetWindowPos(
                hwnd_ptr,
                std::ptr::null_mut(),
                target.x,
                target.y,
                target.width,
                target.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if ok == 0 {
            bail!("SetWindowPos failed while snapping HWND {hwnd}");
        }
        Ok(target)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, region, monitor_index);
        bail!("snap_window_to_region is only supported on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: WindowRect, b: WindowRect) -> bool {
        a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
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

    #[test]
    fn compute_aspect_fitted_size_preserves_ratio_and_enforces_minimum() {
        // Unlocked returns clamped target directly.
        assert_eq!(
            compute_aspect_fitted_size(800, 600, 1080, 1920, false),
            (800, 600)
        );
        // Minimum 240x240 enforced.
        assert_eq!(
            compute_aspect_fitted_size(100, 120, 1080, 1920, false),
            (240, 240)
        );
        // Portrait 9:16 fitted inside 1000x1000 -> height-limited (563x1000).
        assert_eq!(
            compute_aspect_fitted_size(1000, 1000, 1080, 1920, true),
            (563, 1000)
        );
        // Landscape 16:9 fitted inside 1000x1000 -> width-limited (1000x563).
        assert_eq!(
            compute_aspect_fitted_size(1000, 1000, 1920, 1080, true),
            (1000, 563)
        );
        // Zero guest dimensions fall back to unlocked behavior.
        assert_eq!(
            compute_aspect_fitted_size(640, 480, 0, 1080, true),
            (640, 480)
        );
    }

    #[test]
    fn compute_scaled_window_size_scales_and_clamps_to_work_rect() {
        let work = WindowRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        // 50% of 1080x1920 = 540x960, fits inside 1920x1040.
        assert_eq!(compute_scaled_window_size(1080, 1920, 50, work), (540, 960));
        // 100% of 1080x1920 exceeds 1040 height -> clamped proportionally to (585, 1040).
        assert_eq!(
            compute_scaled_window_size(1080, 1920, 100, work),
            (585, 1040)
        );
        // Scale below 25% is clamped to 25%.
        assert_eq!(compute_scaled_window_size(1920, 1080, 10, work), (480, 270));
        // Scale above 200% is clamped to 200% and then clamped to work_rect.
        assert_eq!(
            compute_scaled_window_size(1920, 1080, 300, work),
            (1849, 1040)
        );
    }

    #[test]
    fn compute_snap_rect_tiles_work_area_accurately() {
        let work = WindowRect {
            x: 100,
            y: 40,
            width: 1801,
            height: 1001,
        };

        let left = compute_snap_rect(SnapRegion::LeftHalf, work, 600, 800);
        let right = compute_snap_rect(SnapRegion::RightHalf, work, 600, 800);
        assert_eq!(left.x, 100);
        assert_eq!(left.y, 40);
        assert_eq!(left.width + right.width, 1801);
        assert_eq!(right.x, left.x + left.width);
        assert_eq!(left.height, 1001);
        assert_eq!(right.height, 1001);
        assert!(!rects_overlap(left, right));

        let tl = compute_snap_rect(SnapRegion::TopLeft, work, 600, 800);
        let tr = compute_snap_rect(SnapRegion::TopRight, work, 600, 800);
        let bl = compute_snap_rect(SnapRegion::BottomLeft, work, 600, 800);
        let br = compute_snap_rect(SnapRegion::BottomRight, work, 600, 800);
        assert_eq!(tl.width + tr.width, 1801);
        assert_eq!(tl.height + bl.height, 1001);
        assert!(!rects_overlap(tl, tr));
        assert!(!rects_overlap(tl, bl));
        assert!(!rects_overlap(tl, br));
        assert!(!rects_overlap(tr, br));
        assert!(!rects_overlap(bl, br));

        let max_rect = compute_snap_rect(SnapRegion::MaximizeWorkArea, work, 600, 800);
        assert_eq!(max_rect, work);

        let center = compute_snap_rect(SnapRegion::Center, work, 600, 800);
        assert_eq!(center.width, 600);
        assert_eq!(center.height, 800);
        assert_eq!(center.x, 100 + (1801 - 600) / 2);
        assert_eq!(center.y, 40 + (1001 - 800) / 2);
    }

    #[test]
    fn compute_full_height_rect_preserves_aspect_and_clamps_x() {
        let work = WindowRect {
            x: 0,
            y: 40,
            width: 1920,
            height: 1000,
        };
        let portrait = compute_full_height_rect(work, 1080, 1920, None);
        assert_eq!(portrait.y, 40);
        assert_eq!(portrait.height, 1000);
        assert_eq!(portrait.width, 563);
        assert_eq!(portrait.x, (1920 - 563) / 2);

        let clamped = compute_full_height_rect(work, 1080, 1920, Some(1800));
        assert_eq!(clamped.x, 1920 - 563);

        let fallback = compute_full_height_rect(work, 0, 0, Some(-50));
        assert_eq!(fallback.x, 0);
        assert_eq!(fallback.height, 1000);
        assert_eq!(fallback.width, 563);
    }

    #[cfg(windows)]
    #[test]
    fn enumerate_monitors_returns_non_empty_on_windows() {
        let monitors = enumerate_monitors();
        assert!(!monitors.is_empty());
        assert!(monitors
            .iter()
            .all(|m| m.work_rect.width > 0 && m.work_rect.height > 0));
        assert!(monitors.iter().any(|m| m.is_primary));
    }

    #[test]
    fn score_window_candidate_prefers_emulator_display_over_toolbar() {
        let toolbar = score_window_candidate("", true, true, 56, 700).unwrap();
        let display = score_window_candidate(
            "Android Emulator - Gaming_Dub_3:5554",
            false,
            false,
            540,
            960,
        )
        .unwrap();
        assert!(display > toolbar);
        // Even if the toolbar was stretched large, the titled unowned display window still wins.
        let stretched_toolbar = score_window_candidate("", true, true, 1200, 1400).unwrap();
        assert!(display > stretched_toolbar);
        // Tiny helper windows are ignored.
        assert!(score_window_candidate("", false, false, 16, 16).is_none());
    }

    #[test]
    fn compute_centered_rect_centers_and_clamps_to_work_rect() {
        let work = WindowRect {
            x: 0,
            y: 40,
            width: 1920,
            height: 1000,
        };
        let centered = compute_centered_rect(work, 540, 960);
        assert_eq!(centered.x, (1920 - 540) / 2);
        assert_eq!(centered.y, 40 + (1000 - 960) / 2);
        assert_eq!(centered.width, 540);
        assert_eq!(centered.height, 960);

        let oversized = compute_centered_rect(work, 3000, 2000);
        assert_eq!(oversized.x, 0);
        assert_eq!(oversized.y, 40);
        assert_eq!(oversized.width, 1920);
        assert_eq!(oversized.height, 1000);
    }
}
