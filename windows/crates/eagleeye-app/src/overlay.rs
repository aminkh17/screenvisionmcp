use std::cell::RefCell;

use eagleeye_core::win32::capture::list_displays;
use eagleeye_core::{CaptureRegion, ScreenRect};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, FrameRect,
    InvalidateRect, SelectObject, SetBkColor, SetTextColor, TextOutW, PAINTSTRUCT, PS_SOLID,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, LoadCursorW, PostQuitMessage, RegisterClassW, SetLayeredWindowAttributes,
    ShowWindow, TranslateMessage, IDC_CROSS, LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

struct OverlayState {
    origin_x: i32,
    origin_y: i32,
    dragging: bool,
    start: POINT,
    current: POINT,
    result: Option<RECT>,
    cancelled: bool,
}

thread_local! {
    static OVERLAY_STATE: RefCell<Option<OverlayState>> = const { RefCell::new(None) };
}

/// Opens a translucent borderless overlay spanning all monitors and lets the user drag-select a region.
/// Press Escape or right-click to cancel.
pub fn select_region_interactive() -> Option<CaptureRegion> {
    unsafe {
        let hmodule = GetModuleHandleW(None).ok()?;
        let hinstance: HINSTANCE = hmodule.into();
        let class_name = w!("EagleEyeRegionOverlayClass");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);

        OVERLAY_STATE.with(|cell| {
            *cell.borrow_mut() = Some(OverlayState {
                origin_x: vx,
                origin_y: vy,
                dragging: false,
                start: POINT::default(),
                current: POINT::default(),
                result: None,
                cancelled: false,
            });
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class_name,
            w!("EagleEye Region Selector"),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .ok()?;

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 115, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let selected_rect = OVERLAY_STATE.with(|cell| {
            let st = cell.borrow_mut().take()?;
            if st.cancelled {
                None
            } else {
                st.result
            }
        })?;

        convert_global_rect_to_region(selected_rect)
    }
}

fn convert_global_rect_to_region(r: RECT) -> Option<CaptureRegion> {
    let width = (r.right - r.left) as f64;
    let height = (r.bottom - r.top) as f64;
    if width < 10.0 || height < 10.0 {
        return None;
    }

    let center_x = r.left as f64 + width / 2.0;
    let center_y = r.top as f64 + height / 2.0;

    let displays = list_displays().unwrap_or_default();
    let display = displays
        .iter()
        .find(|d| {
            center_x >= d.bounds.x
                && center_x < d.bounds.x + d.bounds.width
                && center_y >= d.bounds.y
                && center_y < d.bounds.y + d.bounds.height
        })
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first());

    let (display_id, origin_x, origin_y, scale) = match display {
        Some(d) => (d.id, d.bounds.x, d.bounds.y, d.scale_factor),
        None => (1, 0.0, 0.0, 1.0),
    };

    Some(CaptureRegion {
        display_id,
        rect: ScreenRect {
            x: (r.left as f64 - origin_x).max(0.0).round(),
            y: (r.top as f64 - origin_y).max(0.0).round(),
            width: width.round(),
            height: height.round(),
        },
        scale_factor: scale,
    })
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            OVERLAY_STATE.with(|cell| {
                if let Some(ref mut st) = *cell.borrow_mut() {
                    st.dragging = true;
                    st.start = POINT { x, y };
                    st.current = POINT { x, y };
                }
            });
            SetCapture(hwnd);
            let _ = InvalidateRect(hwnd, None, true);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut redraw = false;
            OVERLAY_STATE.with(|cell| {
                if let Some(ref mut st) = *cell.borrow_mut() {
                    if st.dragging {
                        st.current = POINT { x, y };
                        redraw = true;
                    }
                }
            });
            if redraw {
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }

        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let _ = ReleaseCapture();

            let mut finish = false;
            OVERLAY_STATE.with(|cell| {
                if let Some(ref mut st) = *cell.borrow_mut() {
                    if st.dragging {
                        st.dragging = false;
                        st.current = POINT { x, y };
                        let left = st.start.x.min(st.current.x);
                        let top = st.start.y.min(st.current.y);
                        let right = st.start.x.max(st.current.x);
                        let bottom = st.start.y.max(st.current.y);
                        if right - left >= 10 && bottom - top >= 10 {
                            st.result = Some(RECT {
                                left: st.origin_x + left,
                                top: st.origin_y + top,
                                right: st.origin_x + right,
                                bottom: st.origin_y + bottom,
                            });
                            finish = true;
                        }
                    }
                }
            });

            if finish {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            } else {
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }

        WM_RBUTTONDOWN => {
            OVERLAY_STATE.with(|cell| {
                if let Some(ref mut st) = *cell.borrow_mut() {
                    st.cancelled = true;
                }
            });
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }

        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                OVERLAY_STATE.with(|cell| {
                    if let Some(ref mut st) = *cell.borrow_mut() {
                        st.cancelled = true;
                    }
                });
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }

        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);

            // Dark dim backdrop.
            let bg_brush = CreateSolidBrush(COLORREF(0x0018_120D));
            FillRect(hdc, &ps.rcPaint, bg_brush);
            let _ = DeleteObject(bg_brush);

            OVERLAY_STATE.with(|cell| {
                if let Some(ref st) = *cell.borrow() {
                    if st.dragging {
                        let sel = RECT {
                            left: st.start.x.min(st.current.x),
                            top: st.start.y.min(st.current.y),
                            right: st.start.x.max(st.current.x),
                            bottom: st.start.y.max(st.current.y),
                        };
                        let fill_brush = CreateSolidBrush(COLORREF(0x0055_4422));
                        FillRect(hdc, &sel, fill_brush);
                        let _ = DeleteObject(fill_brush);

                        let border_brush = CreateSolidBrush(COLORREF(0x00FF_D400));
                        FrameRect(hdc, &sel, border_brush);
                        let _ = DeleteObject(border_brush);

                        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF_D400));
                        let _old = SelectObject(hdc, pen);
                        let _ = DeleteObject(pen);

                        let label = format!(" {} x {} ", sel.right - sel.left, sel.bottom - sel.top);
                        let wide: Vec<u16> = label.encode_utf16().collect();
                        SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                        SetBkColor(hdc, COLORREF(0x0000_0000));
                        let _ = TextOutW(hdc, sel.left, (sel.top - 22).max(8), &wide);
                    } else {
                        let hint = " Drag to select screen region for EagleEye  •  Esc or Right-Click to cancel ";
                        let wide: Vec<u16> = hint.encode_utf16().collect();
                        SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                        SetBkColor(hdc, COLORREF(0x0000_0000));
                        let _ = TextOutW(hdc, 40, 40, &wide);
                    }
                }
            });

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[allow(dead_code)]
fn _pcwstr_unused(_: PCWSTR) {}
