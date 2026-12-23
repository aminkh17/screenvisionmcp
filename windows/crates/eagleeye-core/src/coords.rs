use crate::error::{EagleEyeError, Result};
use crate::models::{CaptureRegion, KeyModifier, MouseCoordinateSpace, ScreenPoint};

/// Resolves a coordinate pair from the requested coordinate space into global virtual-screen points/pixels.
/// Coordinates in `region`, `normalized`, and `pixel` spaces are validated against the active target bounds.
pub fn resolve_global_point(
    x: f64,
    y: f64,
    space: MouseCoordinateSpace,
    region: Option<&CaptureRegion>,
    display_origin: Option<ScreenPoint>,
) -> Result<ScreenPoint> {
    if !x.is_finite() || !y.is_finite() {
        return Err(EagleEyeError::InvalidArgument(
            "Mouse coordinates must be finite numbers.".into(),
        ));
    }

    match space {
        MouseCoordinateSpace::Screen => Ok(ScreenPoint { x, y }),

        MouseCoordinateSpace::Region => {
            let reg = region.ok_or(EagleEyeError::NoTargetSelected)?;
            if x < 0.0 || y < 0.0 || x > reg.rect.width || y > reg.rect.height {
                return Err(EagleEyeError::InvalidArgument(format!(
                    "Coordinates ({x}, {y}) are outside the selected region bounds (0..{}, 0..{}). Use coordinate_space='screen' to target outside the region.",
                    reg.rect.width, reg.rect.height
                )));
            }
            let origin = display_origin.unwrap_or(ScreenPoint { x: 0.0, y: 0.0 });
            Ok(ScreenPoint {
                x: origin.x + reg.rect.x + x,
                y: origin.y + reg.rect.y + y,
            })
        }

        MouseCoordinateSpace::Normalized => {
            let reg = region.ok_or(EagleEyeError::NoTargetSelected)?;
            if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                return Err(EagleEyeError::InvalidArgument(format!(
                    "Normalized coordinates ({x}, {y}) must be within 0.0...1.0."
                )));
            }
            let origin = display_origin.unwrap_or(ScreenPoint { x: 0.0, y: 0.0 });
            Ok(ScreenPoint {
                x: origin.x + reg.rect.x + x * reg.rect.width,
                y: origin.y + reg.rect.y + y * reg.rect.height,
            })
        }

        MouseCoordinateSpace::Pixel => {
            let reg = region.ok_or(EagleEyeError::NoTargetSelected)?;
            let scale = if reg.scale_factor > 0.0 {
                reg.scale_factor
            } else {
                1.0
            };
            let max_w = reg.rect.width * scale;
            let max_h = reg.rect.height * scale;
            if x < 0.0 || y < 0.0 || x > max_w || y > max_h {
                return Err(EagleEyeError::InvalidArgument(format!(
                    "Pixel coordinates ({x}, {y}) are outside the selected region image bounds (0..{max_w}, 0..{max_h})."
                )));
            }
            let origin = display_origin.unwrap_or(ScreenPoint { x: 0.0, y: 0.0 });
            Ok(ScreenPoint {
                x: origin.x + reg.rect.x + (x / scale),
                y: origin.y + reg.rect.y + (y / scale),
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub vk_code: u16,
    pub modifiers: Vec<KeyModifier>,
    pub canonical_key: String,
}

/// Parses a key name or hotkey expression (e.g. `"ctrl+shift+p"`, `"return"`, `"f5"`) into a Windows VK code.
pub fn parse_hotkey(raw_key: &str, explicit_modifiers: &[KeyModifier]) -> Result<ParsedHotkey> {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        return Err(EagleEyeError::InvalidArgument(
            "key cannot be empty.".into(),
        ));
    }

    let parts: Vec<String> = if trimmed == "+" {
        vec!["+".to_string()]
    } else {
        trimmed
            .split('+')
            .map(|p| p.trim().to_ascii_lowercase())
            .collect()
    };

    let key_part = parts
        .last()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            EagleEyeError::InvalidArgument(format!("Invalid key expression '{raw_key}'."))
        })?;

    let mut mods = explicit_modifiers.to_vec();
    for token in &parts[..parts.len() - 1] {
        let m = KeyModifier::parse(token).ok_or_else(|| {
            EagleEyeError::InvalidArgument(format!(
                "Unknown modifier '{token}'. Use command/cmd/win, shift, option/alt, or control/ctrl."
            ))
        })?;
        if !mods.contains(&m) {
            mods.push(m);
        }
    }

    let vk = windows_vk_code(key_part).ok_or_else(|| {
        EagleEyeError::InvalidArgument(format!("Unsupported key '{key_part}'."))
    })?;

    Ok(ParsedHotkey {
        vk_code: vk,
        modifiers: mods,
        canonical_key: key_part.clone(),
    })
}

/// Standard Win32 Virtual-Key codes (https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes).
pub fn windows_vk_code(name: &str) -> Option<u16> {
    let lower = name.to_ascii_lowercase();
    if lower.len() == 1 {
        let ch = lower.as_bytes()[0];
        if ch.is_ascii_lowercase() {
            return Some((ch - b'a') as u16 + 0x41); // VK_A..VK_Z
        }
        if ch.is_ascii_digit() {
            return Some(ch as u16); // 0x30..0x39
        }
    }

    match lower.as_str() {
        // Editing & navigation
        "return" | "enter" => Some(0x0D),                // VK_RETURN
        "tab" => Some(0x09),                             // VK_TAB
        "space" | " " => Some(0x20),                     // VK_SPACE
        "delete" | "backspace" => Some(0x08),            // VK_BACK
        "escape" | "esc" => Some(0x1B),                  // VK_ESCAPE
        "forward_delete" | "forwarddelete" | "del" => Some(0x2E), // VK_DELETE
        "insert" | "ins" => Some(0x2D),                  // VK_INSERT
        "home" => Some(0x24),                            // VK_HOME
        "end" => Some(0x23),                             // VK_END
        "page_up" | "pageup" | "pgup" => Some(0x21),     // VK_PRIOR
        "page_down" | "pagedown" | "pgdn" => Some(0x22), // VK_NEXT
        "left" | "arrow_left" => Some(0x25),             // VK_LEFT
        "up" | "arrow_up" => Some(0x26),                 // VK_UP
        "right" | "arrow_right" => Some(0x27),           // VK_RIGHT
        "down" | "arrow_down" => Some(0x28),             // VK_DOWN

        // Punctuation (US OEM keys)
        "=" | "equal" | "plus" | "+" => Some(0xBB), // VK_OEM_PLUS
        "," | "comma" => Some(0xBC),                // VK_OEM_COMMA
        "-" | "minus" => Some(0xBD),                // VK_OEM_MINUS
        "." | "period" => Some(0xBE),               // VK_OEM_PERIOD
        ";" | "semicolon" => Some(0xBA),            // VK_OEM_1
        "/" | "slash" => Some(0xBF),                // VK_OEM_2
        "`" | "grave" => Some(0xC0),                // VK_OEM_3
        "[" | "leftbracket" => Some(0xDB),          // VK_OEM_4
        "\\" | "backslash" => Some(0xDC),           // VK_OEM_5
        "]" | "rightbracket" => Some(0xDD),         // VK_OEM_6
        "'" | "quote" => Some(0xDE),                // VK_OEM_7

        // Function keys
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),

        _ => None,
    }
}

pub fn modifier_vk_code(modifier: KeyModifier) -> u16 {
    match modifier {
        KeyModifier::Command => 0x5B, // VK_LWIN
        KeyModifier::Shift => 0xA0,   // VK_LSHIFT
        KeyModifier::Option => 0xA4,  // VK_LMENU (Alt)
        KeyModifier::Control => 0xA2, // VK_LCONTROL
    }
}
