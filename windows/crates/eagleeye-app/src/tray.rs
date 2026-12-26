use std::cell::RefCell;
use std::mem::size_of;
use std::sync::Arc;

use eagleeye_core::config::{DEFAULT_BUFFER_CAPACITY, DEFAULT_RECORDING_FPS};
use eagleeye_core::{EagleEyeController, WindowInfo};
use tokio::runtime::Runtime;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, HICON,
    IDI_APPLICATION, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

const EMBEDDED_ICO: &[u8] = include_bytes!("../../../assets/eagleeye.ico");

use crate::overlay;

const WM_TRAYICON: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1;

const CMD_SELECT_REGION: usize = 1001;
const CMD_CAPTURE_NOW: usize = 1002;
const CMD_TOGGLE_RECORDING: usize = 1003;
const CMD_CLEAR_BUFFER: usize = 1004;
const CMD_CLEAR_TARGET: usize = 1005;
const CMD_TOGGLE_INPUT: usize = 1006;
const CMD_COPY_CONFIG: usize = 1007;
const CMD_QUIT: usize = 1099;
const CMD_WINDOW_BASE: usize = 2000;

struct TrayAppState {
    controller: Arc<EagleEyeController>,
    rt: Arc<Runtime>,
    last_windows: Vec<WindowInfo>,
}

thread_local! {
    static TRAY_STATE: RefCell<Option<TrayAppState>> = const { RefCell::new(None) };
}

pub fn run_tray_loop(controller: Arc<EagleEyeController>, rt: Arc<Runtime>) -> Result<(), String> {
    unsafe {
        let hmodule = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let hinstance: HINSTANCE = hmodule.into();
        let class_name = w!("EagleEyeTrayWindowClass");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            Default::default(),
            class_name,
            w!("EagleEye"),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .map_err(|e| e.to_string())?;

        let endpoint = controller.http_endpoint();
        TRAY_STATE.with(|cell| {
            *cell.borrow_mut() = Some(TrayAppState {
                controller,
                rt,
                last_windows: Vec::new(),
            });
        });

        let custom_icon = load_embedded_tray_icon(32);
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = custom_icon
            .unwrap_or_else(|| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());

        let tip = format!("EagleEye MCP ({endpoint})");
        let tip_wide: Vec<u16> = tip.encode_utf16().collect();
        let copy_len = tip_wide.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&tip_wide[..copy_len]);

        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        if let Some(icon) = custom_icon {
            let _ = DestroyIcon(icon);
        }
        TRAY_STATE.with(|cell| {
            *cell.borrow_mut() = None;
        });
        Ok(())
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            handle_menu_command(hwnd, cmd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };

    TRAY_STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(ref mut st) = *borrow else { return };

        let status = st.rt.block_on(st.controller.get_status());
        let windows = st
            .rt
            .block_on(st.controller.list_windows(false, false, None))
            .unwrap_or_default();
        st.last_windows = windows.clone();

        let header = to_wide(&format!("EagleEye MCP  •  {}", status.http_endpoint));
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(header.as_ptr()));

        let target_label = if let Some(ref win) = status.selected_window {
            format!(
                "Target: Window — {} ({}x{}, occluded-safe)",
                truncate(&win.display_name(), 38),
                win.bounds.width as i32,
                win.bounds.height as i32
            )
        } else if let Some(ref reg) = status.selected_region {
            format!(
                "Target: Region {}x{} @ ({}, {})",
                reg.rect.width as i32,
                reg.rect.height as i32,
                reg.rect.x as i32,
                reg.rect.y as i32
            )
        } else {
            "Target: None selected".to_string()
        };
        let target_w = to_wide(&target_label);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(target_w.as_ptr()));

        let buf_label = format!(
            "Buffer: {} / {} frames{}",
            status.recording.buffer_count,
            status.recording.buffer_capacity,
            if status.recording.is_recording {
                "  (Recording)"
            } else {
                ""
            }
        );
        let buf_w = to_wide(&buf_label);
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(buf_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let sel_region_w = to_wide("Select Region…");
        let _ = AppendMenuW(menu, MF_STRING, CMD_SELECT_REGION, PCWSTR(sel_region_w.as_ptr()));

        // Dynamic "Select Window" submenu.
        if let Ok(win_submenu) = CreatePopupMenu() {
            if windows.is_empty() {
                let empty_w = to_wide("No titled windows found");
                let _ = AppendMenuW(
                    win_submenu,
                    MF_STRING | MF_GRAYED,
                    0,
                    PCWSTR(empty_w.as_ptr()),
                );
            } else {
                for (idx, win) in windows.iter().take(40).enumerate() {
                    let is_selected = status
                        .selected_window
                        .as_ref()
                        .map(|s| s.window_id == win.window_id)
                        .unwrap_or(false);
                    let suffix = if win.is_on_screen { "" } else { " [minimized]" };
                    let item = to_wide(&format!(
                        "{} ({}x{}){}",
                        truncate(&win.display_name(), 48),
                        win.bounds.width as i32,
                        win.bounds.height as i32,
                        suffix
                    ));
                    let flags = MF_STRING
                        | if is_selected {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                    let _ = AppendMenuW(
                        win_submenu,
                        flags,
                        CMD_WINDOW_BASE + idx,
                        PCWSTR(item.as_ptr()),
                    );
                }
            }
            let win_menu_w = to_wide(&format!("Select Window ({})", windows.len()));
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                win_submenu.0 as usize,
                PCWSTR(win_menu_w.as_ptr()),
            );
        }

        let has_target = status.selected_region.is_some() || status.selected_window.is_some();
        let cap_w = to_wide("Capture Now");
        let _ = AppendMenuW(
            menu,
            MF_STRING | if has_target { Default::default() } else { MF_GRAYED },
            CMD_CAPTURE_NOW,
            PCWSTR(cap_w.as_ptr()),
        );

        let rec_w = to_wide(if status.recording.is_recording {
            "Stop Recording"
        } else {
            "Start Recording (1 fps)"
        });
        let _ = AppendMenuW(
            menu,
            MF_STRING
                | if has_target || status.recording.is_recording {
                    Default::default()
                } else {
                    MF_GRAYED
                },
            CMD_TOGGLE_RECORDING,
            PCWSTR(rec_w.as_ptr()),
        );

        let clear_buf_w = to_wide("Clear Buffer");
        let _ = AppendMenuW(
            menu,
            MF_STRING
                | if status.recording.buffer_count > 0 {
                    Default::default()
                } else {
                    MF_GRAYED
                },
            CMD_CLEAR_BUFFER,
            PCWSTR(clear_buf_w.as_ptr()),
        );

        if has_target {
            let clear_tgt_w = to_wide("Clear Target");
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_CLEAR_TARGET,
                PCWSTR(clear_tgt_w.as_ptr()),
            );
        }

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let input_w = to_wide("Allow Mouse & Keyboard Control");
        let _ = AppendMenuW(
            menu,
            MF_STRING
                | if status.mouse_control_enabled {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            CMD_TOGGLE_INPUT,
            PCWSTR(input_w.as_ptr()),
        );

        let copy_w = to_wide("Copy MCP HTTP Config");
        let _ = AppendMenuW(menu, MF_STRING, CMD_COPY_CONFIG, PCWSTR(copy_w.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let quit_w = to_wide("Quit EagleEye");
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_w.as_ptr()));
    });

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

unsafe fn handle_menu_command(hwnd: HWND, cmd: usize) {
    if cmd == CMD_QUIT {
        PostQuitMessage(0);
        return;
    }

    if cmd == CMD_SELECT_REGION {
        if let Some(region) = overlay::select_region_interactive() {
            TRAY_STATE.with(|cell| {
                if let Some(ref st) = *cell.borrow() {
                    let _ = st.rt.block_on(st.controller.set_region(region));
                }
            });
        }
        return;
    }

    TRAY_STATE.with(|cell| {
        let borrow = cell.borrow();
        let Some(ref st) = *borrow else { return };

        if cmd >= CMD_WINDOW_BASE {
            let idx = cmd - CMD_WINDOW_BASE;
            if let Some(win) = st.last_windows.get(idx).cloned() {
                st.rt.block_on(st.controller.set_window(win));
            }
            return;
        }

        match cmd {
            CMD_CAPTURE_NOW => {
                let _ = st.rt.block_on(st.controller.capture_once(
                    None,
                    None,
                    true,
                    vec!["en-US".to_string()],
                    true,
                    "on_demand",
                ));
            }
            CMD_TOGGLE_RECORDING => {
                let rec = st.rt.block_on(st.controller.current_recording_state());
                if rec.is_recording {
                    let _ = st.rt.block_on(st.controller.stop_recording());
                } else {
                    let _ = st.rt.block_on(st.controller.start_recording(
                        DEFAULT_RECORDING_FPS,
                        DEFAULT_BUFFER_CAPACITY,
                        true,
                        vec!["en-US".to_string()],
                    ));
                }
            }
            CMD_CLEAR_BUFFER => {
                let _ = st.rt.block_on(st.controller.clear_buffer());
            }
            CMD_CLEAR_TARGET => {
                st.rt.block_on(st.controller.clear_target());
            }
            CMD_TOGGLE_INPUT => {
                let current = st.rt.block_on(st.controller.is_input_control_enabled());
                st.rt
                    .block_on(st.controller.set_input_control_enabled(!current));
            }
            CMD_COPY_CONFIG => {
                let cfg = format!(
                    "{{\n  \"mcpServers\": {{\n    \"eagleeye\": {{\n      \"url\": \"{}\"\n    }}\n  }}\n}}",
                    st.controller.http_endpoint()
                );
                copy_text_to_clipboard(hwnd, &cfg);
            }
            _ => {}
        }
    });
}

unsafe fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    const CF_UNICODETEXT: u32 = 13;
    if OpenClipboard(hwnd).is_err() {
        return;
    }
    let _ = EmptyClipboard();
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * size_of::<u16>();
    if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
        let ptr = GlobalLock(hmem);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
            let _ = GlobalUnlock(hmem);
            let _ = SetClipboardData(
                CF_UNICODETEXT,
                windows::Win32::Foundation::HANDLE(hmem.0),
            );
        }
    }
    let _ = CloseClipboard();
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Extracts the best matching PNG icon entry from our embedded multi-size ICO and creates an HICON.
unsafe fn load_embedded_tray_icon(desired_px: i32) -> Option<HICON> {
    if EMBEDDED_ICO.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([EMBEDDED_ICO[4], EMBEDDED_ICO[5]]) as usize;
    let mut best: Option<(i32, &[u8])> = None;

    for i in 0..count {
        let base = 6 + i * 16;
        if base + 16 > EMBEDDED_ICO.len() {
            break;
        }
        let raw_w = EMBEDDED_ICO[base];
        let width = if raw_w == 0 { 256 } else { raw_w as i32 };
        let size = u32::from_le_bytes([
            EMBEDDED_ICO[base + 8],
            EMBEDDED_ICO[base + 9],
            EMBEDDED_ICO[base + 10],
            EMBEDDED_ICO[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            EMBEDDED_ICO[base + 12],
            EMBEDDED_ICO[base + 13],
            EMBEDDED_ICO[base + 14],
            EMBEDDED_ICO[base + 15],
        ]) as usize;
        if offset + size > EMBEDDED_ICO.len() {
            continue;
        }
        let slice = &EMBEDDED_ICO[offset..offset + size];
        let diff = (width - desired_px).abs();
        if best.map(|(best_diff, _)| diff < best_diff).unwrap_or(true) {
            best = Some((diff, slice));
        }
    }

    let (_, bytes) = best?;
    CreateIconFromResourceEx(bytes, true, 0x0003_0000, desired_px, desired_px, LR_DEFAULTCOLOR).ok()
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}
