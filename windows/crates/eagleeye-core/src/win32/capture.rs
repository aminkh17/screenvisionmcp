use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetDC, GetDIBits, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, MONITORINFOF_PRIMARY,
    WS_EX_TOOLWINDOW,
};

use crate::backend::{RawCapturedImage, WindowCaptureOutput};
use crate::error::{EagleEyeError, Result};
use crate::models::{CaptureRegion, DisplayInfo, ScreenRect, WindowInfo};

const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

struct MonitorEnumState {
    displays: Vec<DisplayInfo>,
    next_id: u32,
}

pub fn list_displays() -> Result<Vec<DisplayInfo>> {
    let mut state = MonitorEnumState {
        displays: Vec::new(),
        next_id: 1,
    };

    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(monitor_enum_proc),
            LPARAM(&mut state as *mut MonitorEnumState as isize),
        );
    }

    state.displays.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.id.cmp(&b.id))
    });

    Ok(state.displays)
}

unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let state = &mut *(lparam.0 as *mut MonitorEnumState);

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _).as_bool() {
        return BOOL(1);
    }

    let r = info.monitorInfo.rcMonitor;
    let width = (r.right - r.left).max(0) as u32;
    let height = (r.bottom - r.top).max(0) as u32;
    let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let _ = GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    let scale = ((dpi_x as f64 / 96.0) * 100.0).round() / 100.0;

    let id = state.next_id;
    state.next_id += 1;

    state.displays.push(DisplayInfo {
        id,
        is_primary,
        bounds: ScreenRect {
            x: r.left as f64,
            y: r.top as f64,
            width: width as f64,
            height: height as f64,
        },
        pixel_width: width,
        pixel_height: height,
        scale_factor: if scale > 0.0 { scale } else { 1.0 },
    });

    BOOL(1)
}

struct WindowEnumState {
    windows: Vec<WindowInfo>,
    on_screen_only: bool,
    include_untitled: bool,
    app_filter_lower: Option<String>,
    self_pid: u32,
}

pub fn list_windows(
    on_screen_only: bool,
    include_untitled: bool,
    app_filter: Option<&str>,
) -> Result<Vec<WindowInfo>> {
    let mut state = WindowEnumState {
        windows: Vec::new(),
        on_screen_only,
        include_untitled,
        app_filter_lower: app_filter
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty()),
        self_pid: std::process::id(),
    };

    unsafe {
        let _ = EnumWindows(
            Some(window_enum_proc),
            LPARAM(&mut state as *mut WindowEnumState as isize),
        );
    }

    state.windows.sort_by(|a, b| {
        a.app_name
            .to_ascii_lowercase()
            .cmp(&b.app_name.to_ascii_lowercase())
            .then_with(|| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            })
    });

    Ok(state.windows)
}

unsafe extern "system" fn window_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut WindowEnumState);

    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    // Skip tool windows (floating toolbars, overlays, system popups).
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }

    // Skip DWM-cloaked windows (suspended UWP apps, hidden virtual desktop chrome).
    let mut cloaked: u32 = 0;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut _,
        size_of::<u32>() as u32,
    );
    if cloaked != 0 {
        return BOOL(1);
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == state.self_pid {
        return BOOL(1);
    }

    let is_minimized = IsIconic(hwnd).as_bool();
    let is_on_screen = !is_minimized;
    if state.on_screen_only && !is_on_screen {
        return BOOL(1);
    }

    let bounds = get_window_bounds(hwnd);
    if !is_minimized && (bounds.width < 50.0 || bounds.height < 50.0) {
        return BOOL(1);
    }

    let title = read_window_title(hwnd);
    if !state.include_untitled && title.is_empty() {
        return BOOL(1);
    }

    let (app_name, exe_path) = read_process_name(pid);
    if let Some(ref filter) = state.app_filter_lower {
        let app_match = app_name.to_ascii_lowercase().contains(filter);
        let title_match = title.to_ascii_lowercase().contains(filter);
        let path_match = exe_path
            .as_ref()
            .map(|p| p.to_ascii_lowercase().contains(filter))
            .unwrap_or(false);
        if !app_match && !title_match && !path_match {
            return BOOL(1);
        }
    }

    state.windows.push(WindowInfo {
        window_id: hwnd.0 as usize as u32,
        title,
        app_name,
        bundle_identifier: exe_path,
        pid,
        bounds,
        is_on_screen,
        layer: 0,
    });

    BOOL(1)
}

pub fn capture_region(region: &CaptureRegion) -> Result<RawCapturedImage> {
    if !region.rect.is_valid() {
        return Err(EagleEyeError::InvalidRegion(
            "width and height must be positive finite numbers.".into(),
        ));
    }

    let displays = list_displays()?;
    let display = displays
        .iter()
        .find(|d| d.id == region.display_id)
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first())
        .ok_or(EagleEyeError::DisplayNotFound(region.display_id))?;

    let src_x = (display.bounds.x + region.rect.x).round() as i32;
    let src_y = (display.bounds.y + region.rect.y).round() as i32;
    let width = region.rect.width.round().max(1.0) as i32;
    let height = region.rect.height.round().max(1.0) as i32;

    unsafe { capture_gdi_rect(src_x, src_y, width, height) }
}

/// Captures a specific HWND directly via `PrintWindow(..., PW_RENDERFULLCONTENT)`.
/// Works even when the target window is completely covered by other windows.
pub fn capture_window(window_id: u32) -> Result<WindowCaptureOutput> {
    let hwnd = HWND(window_id as usize as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return Err(EagleEyeError::WindowNotFound(window_id));
        }
        if IsIconic(hwnd).as_bool() {
            return Err(EagleEyeError::WindowMinimized(window_id));
        }

        let mut raw_rect = RECT::default();
        if GetWindowRect(hwnd, &mut raw_rect).is_err() {
            return Err(EagleEyeError::CaptureFailed(
                "GetWindowRect failed for target window.".into(),
            ));
        }

        let width = (raw_rect.right - raw_rect.left).max(0);
        let height = (raw_rect.bottom - raw_rect.top).max(0);
        if width < 1 || height < 1 {
            return Err(EagleEyeError::InvalidRegion(format!(
                "Window {window_id} has invalid dimensions ({width}x{height})."
            )));
        }

        let hdc_screen = GetDC(HWND::default());
        if hdc_screen.is_invalid() {
            return Err(EagleEyeError::CaptureFailed("GetDC failed.".into()));
        }
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let hbitmap = CreateCompatibleBitmap(hdc_screen, width, height);
        let old_obj = SelectObject(hdc_mem, hbitmap);

        // PW_RENDERFULLCONTENT renders the window's DWM composition surface even when occluded.
        let printed = PrintWindow(hwnd, hdc_mem, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        if !printed {
            // Fallback to screen-space BitBlt if a legacy window rejects PrintWindow.
            let _ = BitBlt(
                hdc_mem,
                0,
                0,
                width,
                height,
                hdc_screen,
                raw_rect.left,
                raw_rect.top,
                SRCCOPY,
            );
        }

        let rgba_result = extract_rgba_from_bitmap(hdc_mem, hbitmap, width, height);

        SelectObject(hdc_mem, old_obj);
        let _ = DeleteObject(hbitmap);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(HWND::default(), hdc_screen);

        let rgba = rgba_result?;
        let bounds = get_window_bounds(hwnd);

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let (app_name, exe_path) = read_process_name(pid);
        let title = read_window_title(hwnd);

        let center_pt = windows::Win32::Foundation::POINT {
            x: raw_rect.left + width / 2,
            y: raw_rect.top + height / 2,
        };
        let hmon = MonitorFromPoint(center_pt, MONITOR_DEFAULTTONEAREST);
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let scale = ((dpi_x as f64 / 96.0) * 100.0).round() / 100.0;

        let displays = list_displays().unwrap_or_default();
        let display_id = displays
            .iter()
            .find(|d| {
                let cx = bounds.x + bounds.width / 2.0;
                let cy = bounds.y + bounds.height / 2.0;
                cx >= d.bounds.x
                    && cx < d.bounds.x + d.bounds.width
                    && cy >= d.bounds.y
                    && cy < d.bounds.y + d.bounds.height
            })
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .map(|d| d.id)
            .unwrap_or(1);

        let window_info = WindowInfo {
            window_id,
            title,
            app_name,
            bundle_identifier: exe_path,
            pid,
            bounds,
            is_on_screen: true,
            layer: 0,
        };

        Ok(WindowCaptureOutput {
            image: RawCapturedImage {
                width: width as u32,
                height: height as u32,
                rgba,
            },
            window: window_info,
            display_id,
            scale_factor: if scale > 0.0 { scale } else { 1.0 },
        })
    }
}

unsafe fn capture_gdi_rect(x: i32, y: i32, width: i32, height: i32) -> Result<RawCapturedImage> {
    let hdc_screen = GetDC(HWND::default());
    if hdc_screen.is_invalid() {
        return Err(EagleEyeError::CaptureFailed("GetDC failed.".into()));
    }
    let hdc_mem = CreateCompatibleDC(hdc_screen);
    let hbitmap = CreateCompatibleBitmap(hdc_screen, width, height);
    let old_obj = SelectObject(hdc_mem, hbitmap);

    let blt_res = BitBlt(hdc_mem, 0, 0, width, height, hdc_screen, x, y, SRCCOPY);
    let rgba_res = if blt_res.is_ok() {
        extract_rgba_from_bitmap(hdc_mem, hbitmap, width, height)
    } else {
        Err(EagleEyeError::CaptureFailed("BitBlt failed.".into()))
    };

    SelectObject(hdc_mem, old_obj);
    let _ = DeleteObject(hbitmap);
    let _ = DeleteDC(hdc_mem);
    ReleaseDC(HWND::default(), hdc_screen);

    Ok(RawCapturedImage {
        width: width as u32,
        height: height as u32,
        rgba: rgba_res?,
    })
}

unsafe fn extract_rgba_from_bitmap(
    hdc: HDC,
    hbitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    width: i32,
    height: i32,
) -> Result<Vec<u8>> {
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height, // Top-down DIB
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };

    let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
    let lines = GetDIBits(
        hdc,
        hbitmap,
        0,
        height as u32,
        Some(buf.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    if lines == 0 {
        return Err(EagleEyeError::CaptureFailed("GetDIBits returned 0 lines.".into()));
    }

    // GDI returns BGRA (with alpha often 0); convert to RGBA with opaque alpha = 255.
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }

    Ok(buf)
}

unsafe fn get_window_bounds(hwnd: HWND) -> ScreenRect {
    let mut rect = RECT::default();
    let dwm_ok = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut rect as *mut RECT as *mut _,
        size_of::<RECT>() as u32,
    )
    .is_ok();

    if !dwm_ok {
        let _ = GetWindowRect(hwnd, &mut rect);
    }

    ScreenRect {
        x: rect.left as f64,
        y: rect.top as f64,
        width: (rect.right - rect.left).max(0) as f64,
        height: (rect.bottom - rect.top).max(0) as f64,
    }
}

unsafe fn read_window_title(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, &mut buf);
    if copied <= 0 {
        return String::new();
    }
    OsString::from_wide(&buf[..copied as usize])
        .to_string_lossy()
        .trim()
        .to_string()
}

unsafe fn read_process_name(pid: u32) -> (String, Option<String>) {
    let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return ("Unknown".to_string(), None);
    };

    let mut buf = vec![0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        windows::core::PWSTR(buf.as_mut_ptr()),
        &mut size,
    )
    .is_ok();
    let _ = CloseHandle(handle);

    if !ok || size == 0 {
        return ("Unknown".to_string(), None);
    }

    let full_path = OsString::from_wide(&buf[..size as usize])
        .to_string_lossy()
        .to_string();
    let app_name = Path::new(&full_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Unknown".to_string());

    (app_name, Some(full_path))
}
