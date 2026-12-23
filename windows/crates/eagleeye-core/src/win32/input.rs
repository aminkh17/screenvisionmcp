use std::mem::size_of;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, WHEEL_DELTA,
};

use crate::config::iso8601_now;
use crate::coords::{modifier_vk_code, parse_hotkey, resolve_global_point};
use crate::error::{EagleEyeError, Result};
use crate::models::{
    CaptureRegion, KeyModifier, KeyboardActionRequest, KeyboardActionResult, KeyboardActionType,
    MouseActionRequest, MouseActionResult, MouseActionType, MouseButtonType, ScreenPoint,
};
use crate::win32::capture::list_displays;

pub fn perform_mouse_action(
    request: &MouseActionRequest,
    active_region: Option<&CaptureRegion>,
) -> Result<MouseActionResult> {
    let original_cursor = get_cursor_pos();

    let display_origin = active_region.and_then(|reg| {
        if reg.display_id == 0 {
            return Some(ScreenPoint { x: 0.0, y: 0.0 });
        }
        list_displays().ok().and_then(|displays| {
            displays
                .into_iter()
                .find(|d| d.id == reg.display_id)
                .map(|d| ScreenPoint {
                    x: d.bounds.x,
                    y: d.bounds.y,
                })
        })
    });

    let target_point = match (request.x, request.y) {
        (Some(x), Some(y)) => resolve_global_point(
            x,
            y,
            request.coordinate_space,
            active_region,
            display_origin,
        )?,
        _ if request.action == MouseActionType::Scroll => original_cursor.ok_or_else(|| {
            EagleEyeError::InputActionFailed("Could not read current cursor position.".into())
        })?,
        _ => {
            return Err(EagleEyeError::InvalidArgument(format!(
                "x and y coordinates are required for action '{}'.",
                request.action.as_str()
            )));
        }
    };

    let mut effective_button = request.button;
    let mut effective_clicks = request.clicks.clamp(1, 3);
    let mut resolved_to_point: Option<ScreenPoint> = None;

    // Hold requested modifiers while executing the mouse action.
    press_modifiers(&request.modifiers, true)?;

    let action_result: Result<()> = (|| {
        match request.action {
            MouseActionType::Move => {
                send_mouse_move(target_point)?;
            }
            MouseActionType::Click => {
                send_click_sequence(target_point, effective_button, effective_clicks)?;
            }
            MouseActionType::DoubleClick => {
                effective_button = MouseButtonType::Left;
                effective_clicks = 2;
                send_click_sequence(target_point, MouseButtonType::Left, 2)?;
            }
            MouseActionType::RightClick => {
                effective_button = MouseButtonType::Right;
                effective_clicks = 1;
                send_click_sequence(target_point, MouseButtonType::Right, 1)?;
            }
            MouseActionType::MiddleClick => {
                effective_button = MouseButtonType::Center;
                effective_clicks = 1;
                send_click_sequence(target_point, MouseButtonType::Center, 1)?;
            }
            MouseActionType::MouseDown => {
                send_mouse_move(target_point)?;
                send_mouse_button(effective_button, true)?;
            }
            MouseActionType::MouseUp => {
                send_mouse_move(target_point)?;
                send_mouse_button(effective_button, false)?;
            }
            MouseActionType::Drag => {
                let (Some(to_x), Some(to_y)) = (request.to_x, request.to_y) else {
                    return Err(EagleEyeError::InvalidArgument(
                        "to_x and to_y are required for drag action.".into(),
                    ));
                };
                let end_pt = resolve_global_point(
                    to_x,
                    to_y,
                    request.coordinate_space,
                    active_region,
                    display_origin,
                )?;
                resolved_to_point = Some(end_pt);
                send_drag(
                    target_point,
                    end_pt,
                    effective_button,
                    request.steps.clamp(1, 60),
                    request.duration_ms.min(5000),
                )?;
            }
            MouseActionType::Scroll => {
                if request.x.is_some() && request.y.is_some() {
                    send_mouse_move(target_point)?;
                }
                let mult: f64 = if request.scroll_unit.eq_ignore_ascii_case("pixel") {
                    1.0
                } else {
                    WHEEL_DELTA as f64
                };
                if request.delta_y.abs() > f64::EPSILON {
                    let wheel = (request.delta_y * mult).round() as i32;
                    send_mouse_wheel(MOUSEEVENTF_WHEEL, wheel)?;
                }
                if request.delta_x.abs() > f64::EPSILON {
                    let wheel = (request.delta_x * mult).round() as i32;
                    send_mouse_wheel(MOUSEEVENTF_HWHEEL, wheel)?;
                }
            }
        }
        Ok(())
    })();

    // Always release modifiers even if the action returned an error.
    let _ = press_modifiers(&request.modifiers, false);
    action_result?;

    if request.restore_position {
        if let Some(orig) = original_cursor {
            thread::sleep(Duration::from_millis(20));
            let _ = send_mouse_move(orig);
        }
    }

    let reported_clicks = match request.action {
        MouseActionType::Click
        | MouseActionType::DoubleClick
        | MouseActionType::RightClick
        | MouseActionType::MiddleClick => Some(effective_clicks),
        _ => None,
    };

    Ok(MouseActionResult {
        success: true,
        action: request.action.as_str().to_string(),
        coordinate_space: request.coordinate_space.as_str().to_string(),
        global_point: ScreenPoint::rounded(target_point.x, target_point.y),
        global_to_point: resolved_to_point.map(|p| ScreenPoint::rounded(p.x, p.y)),
        button: effective_button.as_str().to_string(),
        clicks: reported_clicks,
        delta_x: (request.action == MouseActionType::Scroll).then_some(request.delta_x),
        delta_y: (request.action == MouseActionType::Scroll).then_some(request.delta_y),
        modifiers: request
            .modifiers
            .iter()
            .map(|m| m.as_str().to_string())
            .collect(),
        timestamp: iso8601_now(),
    })
}

pub fn perform_keyboard_action(request: &KeyboardActionRequest) -> Result<KeyboardActionResult> {
    let delay = Duration::from_millis(request.delay_ms.min(500));

    match request.action {
        KeyboardActionType::Type => {
            let text = request
                .text
                .as_deref()
                .filter(|t| !t.is_empty())
                .ok_or_else(|| {
                    EagleEyeError::InvalidArgument(
                        "text is required and must be non-empty for action 'type'.".into(),
                    )
                })?;

            for unit in text.encode_utf16() {
                send_unicode_unit(unit, true)?;
                send_unicode_unit(unit, false)?;
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
            }

            Ok(KeyboardActionResult {
                success: true,
                action: request.action.as_str().to_string(),
                key: None,
                text_length: Some(text.chars().count()),
                modifiers: Vec::new(),
                repeat_count: None,
                timestamp: iso8601_now(),
            })
        }

        KeyboardActionType::Key | KeyboardActionType::Hotkey => {
            let raw_key = request.key.as_deref().ok_or_else(|| {
                EagleEyeError::InvalidArgument(format!(
                    "key is required for action '{}'.",
                    request.action.as_str()
                ))
            })?;
            let parsed = parse_hotkey(raw_key, &request.modifiers)?;
            let count = request.repeat_count.clamp(1, 50);

            press_modifiers(&parsed.modifiers, true)?;
            let res: Result<()> = (|| {
                for i in 0..count {
                    send_vk(parsed.vk_code, true)?;
                    send_vk(parsed.vk_code, false)?;
                    if !delay.is_zero() && i + 1 < count {
                        thread::sleep(delay);
                    }
                }
                Ok(())
            })();
            let _ = press_modifiers(&parsed.modifiers, false);
            res?;

            Ok(KeyboardActionResult {
                success: true,
                action: request.action.as_str().to_string(),
                key: Some(parsed.canonical_key),
                text_length: None,
                modifiers: parsed
                    .modifiers
                    .iter()
                    .map(|m| m.as_str().to_string())
                    .collect(),
                repeat_count: Some(count),
                timestamp: iso8601_now(),
            })
        }

        KeyboardActionType::KeyDown => {
            let raw_key = request.key.as_deref().ok_or_else(|| {
                EagleEyeError::InvalidArgument("key is required for action 'key_down'.".into())
            })?;
            let parsed = parse_hotkey(raw_key, &request.modifiers)?;
            press_modifiers(&parsed.modifiers, true)?;
            send_vk(parsed.vk_code, true)?;
            Ok(KeyboardActionResult {
                success: true,
                action: request.action.as_str().to_string(),
                key: Some(parsed.canonical_key),
                text_length: None,
                modifiers: parsed
                    .modifiers
                    .iter()
                    .map(|m| m.as_str().to_string())
                    .collect(),
                repeat_count: None,
                timestamp: iso8601_now(),
            })
        }

        KeyboardActionType::KeyUp => {
            let raw_key = request.key.as_deref().ok_or_else(|| {
                EagleEyeError::InvalidArgument("key is required for action 'key_up'.".into())
            })?;
            let parsed = parse_hotkey(raw_key, &request.modifiers)?;
            send_vk(parsed.vk_code, false)?;
            press_modifiers(&parsed.modifiers, false)?;
            Ok(KeyboardActionResult {
                success: true,
                action: request.action.as_str().to_string(),
                key: Some(parsed.canonical_key),
                text_length: None,
                modifiers: parsed
                    .modifiers
                    .iter()
                    .map(|m| m.as_str().to_string())
                    .collect(),
                repeat_count: None,
                timestamp: iso8601_now(),
            })
        }
    }
}

fn get_cursor_pos() -> Option<ScreenPoint> {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some(ScreenPoint {
                x: pt.x as f64,
                y: pt.y as f64,
            })
        } else {
            None
        }
    }
}

fn send_click_sequence(point: ScreenPoint, button: MouseButtonType, clicks: u32) -> Result<()> {
    send_mouse_move(point)?;
    for i in 0..clicks {
        send_mouse_button(button, true)?;
        send_mouse_button(button, false)?;
        if i + 1 < clicks {
            thread::sleep(Duration::from_millis(30));
        }
    }
    Ok(())
}

fn send_drag(
    start: ScreenPoint,
    end: ScreenPoint,
    button: MouseButtonType,
    steps: u32,
    duration_ms: u64,
) -> Result<()> {
    send_mouse_move(start)?;
    send_mouse_button(button, true)?;

    let step_delay = if steps > 0 {
        Duration::from_millis(duration_ms / steps as u64)
    } else {
        Duration::ZERO
    };

    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let pt = ScreenPoint {
            x: start.x + (end.x - start.x) * t,
            y: start.y + (end.y - start.y) * t,
        };
        send_mouse_move(pt)?;
        if !step_delay.is_zero() {
            thread::sleep(step_delay);
        }
    }

    send_mouse_button(button, false)?;
    Ok(())
}

fn send_mouse_move(point: ScreenPoint) -> Result<()> {
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN) as f64,
            GetSystemMetrics(SM_YVIRTUALSCREEN) as f64,
            (GetSystemMetrics(SM_CXVIRTUALSCREEN) - 1).max(1) as f64,
            (GetSystemMetrics(SM_CYVIRTUALSCREEN) - 1).max(1) as f64,
        )
    };
    let dx = (((point.x - vx) * 65535.0) / vw).round() as i32;
    let dy = (((point.y - vy) * 65535.0) / vh).round() as i32;

    send_mouse_input(
        dx,
        dy,
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

fn send_mouse_button(button: MouseButtonType, down: bool) -> Result<()> {
    let flags = match (button, down) {
        (MouseButtonType::Left, true) => MOUSEEVENTF_LEFTDOWN,
        (MouseButtonType::Left, false) => MOUSEEVENTF_LEFTUP,
        (MouseButtonType::Right, true) => MOUSEEVENTF_RIGHTDOWN,
        (MouseButtonType::Right, false) => MOUSEEVENTF_RIGHTUP,
        (MouseButtonType::Center, true) => MOUSEEVENTF_MIDDLEDOWN,
        (MouseButtonType::Center, false) => MOUSEEVENTF_MIDDLEUP,
    };
    send_mouse_input(0, 0, 0, flags)
}

fn send_mouse_wheel(flag: MOUSE_EVENT_FLAGS, delta: i32) -> Result<()> {
    send_mouse_input(0, 0, delta as u32, flag)
}

fn send_mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: MOUSE_EVENT_FLAGS) -> Result<()> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[input])
}

fn press_modifiers(modifiers: &[KeyModifier], down: bool) -> Result<()> {
    if down {
        for &m in modifiers {
            send_vk(modifier_vk_code(m), true)?;
        }
    } else {
        for &m in modifiers.iter().rev() {
            send_vk(modifier_vk_code(m), false)?;
        }
    }
    Ok(())
}

fn send_vk(vk: u16, down: bool) -> Result<()> {
    let flags = if down {
        Default::default()
    } else {
        KEYEVENTF_KEYUP
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[input])
}

fn send_unicode_unit(code_unit: u16, down: bool) -> Result<()> {
    let flags = if down {
        KEYEVENTF_UNICODE
    } else {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: code_unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    send_inputs(&[input])
}

fn send_inputs(inputs: &[INPUT]) -> Result<()> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(EagleEyeError::InputActionFailed(
            "SendInput failed (target window may be elevated / UIPI-protected).".into(),
        ));
    }
    Ok(())
}
