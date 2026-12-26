use std::sync::Arc;

use base64::Engine;
use eagleeye_core::buffer::{compute_change_ratio, compute_fingerprint_rgba, FrameRingBuffer};
use eagleeye_core::config::iso8601_now;
use eagleeye_core::coords::{parse_hotkey, resolve_global_point};
use eagleeye_core::{
    CaptureMetadata, CaptureRegion, CapturedFrame, DisplayInfo, EagleEyeController, ImageInfo,
    JsonRpcRequest, KeyModifier, KeyboardActionRequest, KeyboardActionResult, LocalHttpMcpServer,
    McpToolHandler, MouseActionRequest, MouseActionResult, MouseCoordinateSpace, NormalizedBox,
    OcrMetadata, OcrTextBlock, PlatformBackend, RawCapturedImage, Result, ScreenPoint, ScreenRect,
    WindowCaptureOutput, WindowInfo,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct MockBackend;

impl PlatformBackend for MockBackend {
    fn platform_name(&self) -> &'static str {
        "windows-mock"
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        Ok(vec![DisplayInfo {
            id: 1,
            is_primary: true,
            bounds: ScreenRect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
            pixel_width: 1920,
            pixel_height: 1080,
            scale_factor: 1.5,
        }])
    }

    fn list_windows(
        &self,
        _on_screen_only: bool,
        _include_untitled: bool,
        _app_filter: Option<&str>,
    ) -> Result<Vec<WindowInfo>> {
        Ok(vec![WindowInfo {
            window_id: 9001,
            title: "Docs — Edge".into(),
            app_name: "msedge".into(),
            bundle_identifier: Some(r"C:\Program Files\Edge\msedge.exe".into()),
            pid: 1234,
            bounds: ScreenRect {
                x: 100.0,
                y: 80.0,
                width: 1024.0,
                height: 768.0,
            },
            is_on_screen: true,
            layer: 0,
        }])
    }

    fn capture_region(&self, region: &CaptureRegion) -> Result<RawCapturedImage> {
        let w = (region.rect.width as u32).clamp(2, 32);
        let h = (region.rect.height as u32).clamp(2, 32);
        Ok(RawCapturedImage {
            width: w,
            height: h,
            rgba: vec![200u8; (w * h * 4) as usize],
        })
    }

    fn capture_window(&self, window_id: u32) -> Result<WindowCaptureOutput> {
        let win = self
            .list_windows(false, true, None)?
            .into_iter()
            .find(|w| w.window_id == window_id)
            .ok_or(eagleeye_core::EagleEyeError::WindowNotFound(window_id))?;
        Ok(WindowCaptureOutput {
            image: RawCapturedImage {
                width: 16,
                height: 16,
                rgba: vec![128u8; 16 * 16 * 4],
            },
            window: win,
            display_id: 1,
            scale_factor: 1.5,
        })
    }

    fn recognize_text(&self, _image: &RawCapturedImage, languages: &[String]) -> Result<OcrMetadata> {
        Ok(OcrMetadata {
            text: "Hello Windows Agent".into(),
            average_confidence: 1.0,
            block_count: 1,
            languages: languages.to_vec(),
            duration_ms: 4.2,
            blocks: Some(vec![OcrTextBlock {
                text: "Hello Windows Agent".into(),
                confidence: 1.0,
                normalized_box: NormalizedBox {
                    x: 0.1,
                    y: 0.2,
                    width: 0.5,
                    height: 0.1,
                },
                pixel_box: ScreenRect {
                    x: 10.0,
                    y: 20.0,
                    width: 50.0,
                    height: 10.0,
                },
            }]),
        })
    }

    fn perform_mouse_action(
        &self,
        request: &MouseActionRequest,
        active_region: Option<&CaptureRegion>,
    ) -> Result<MouseActionResult> {
        let pt = resolve_global_point(
            request.x.unwrap_or(0.0),
            request.y.unwrap_or(0.0),
            request.coordinate_space,
            active_region,
            None,
        )?;
        Ok(MouseActionResult {
            success: true,
            action: request.action.as_str().into(),
            coordinate_space: request.coordinate_space.as_str().into(),
            global_point: pt,
            global_to_point: None,
            button: request.button.as_str().into(),
            clicks: Some(request.clicks),
            delta_x: None,
            delta_y: None,
            modifiers: request
                .modifiers
                .iter()
                .map(|m| m.as_str().to_string())
                .collect(),
            timestamp: iso8601_now(),
        })
    }

    fn perform_keyboard_action(
        &self,
        request: &KeyboardActionRequest,
    ) -> Result<KeyboardActionResult> {
        Ok(KeyboardActionResult {
            success: true,
            action: request.action.as_str().into(),
            key: request.key.clone(),
            text_length: request.text.as_ref().map(|t| t.chars().count()),
            modifiers: request
                .modifiers
                .iter()
                .map(|m| m.as_str().to_string())
                .collect(),
            repeat_count: Some(request.repeat_count),
            timestamp: iso8601_now(),
        })
    }
}

#[test]
fn ring_buffer_bounds_and_filtering() {
    let mut buf = FrameRingBuffer::new(3);
    for i in 1..=5 {
        let meta = CaptureMetadata {
            capture_id: format!("cap_{i}"),
            timestamp: iso8601_now(),
            source: "recording".into(),
            region: CaptureRegion {
                display_id: 1,
                rect: ScreenRect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                scale_factor: 1.0,
            },
            window_info: None,
            ocr: None,
            image_info: ImageInfo {
                width: 100,
                height: 100,
                mime_type: "image/png".into(),
                byte_size: 4,
                included: false,
            },
            change_ratio: Some(if i == 4 { 0.001 } else { 0.25 }),
            recording_state: None,
        };
        buf.push(CapturedFrame {
            metadata: meta,
            png_data: vec![0, 1, 2, 3],
            jpeg_data: None,
            fingerprint: vec![],
        });
    }

    assert_eq!(buf.len(), 3);
    let ids: Vec<String> = buf
        .query(10, None, false, 0.01)
        .into_iter()
        .map(|f| f.metadata.capture_id)
        .collect();
    assert_eq!(ids, vec!["cap_3", "cap_4", "cap_5"]);

    let since3: Vec<String> = buf
        .query(10, Some("cap_3"), false, 0.01)
        .into_iter()
        .map(|f| f.metadata.capture_id)
        .collect();
    assert_eq!(since3, vec!["cap_4", "cap_5"]);

    let changed: Vec<String> = buf
        .query(10, None, true, 0.01)
        .into_iter()
        .map(|f| f.metadata.capture_id)
        .collect();
    assert_eq!(changed, vec!["cap_3", "cap_5"]);
}

#[test]
fn fingerprint_and_change_ratio() {
    let dark = vec![0u8; 32 * 32 * 4];
    let bright = vec![255u8; 32 * 32 * 4];
    let fp1 = compute_fingerprint_rgba(&dark, 32, 32);
    let fp2 = compute_fingerprint_rgba(&bright, 32, 32);
    assert_eq!(fp1.len(), 256);
    assert_eq!(compute_change_ratio(None, &fp1), None);
    assert_eq!(compute_change_ratio(Some(&fp1), &fp1), Some(0.0));
    assert_eq!(compute_change_ratio(Some(&fp1), &fp2), Some(1.0));
}

#[test]
fn coordinate_resolution_all_spaces() {
    let region = CaptureRegion {
        display_id: 2,
        rect: ScreenRect {
            x: 100.0,
            y: 200.0,
            width: 400.0,
            height: 300.0,
        },
        scale_factor: 2.0,
    };
    let origin = Some(ScreenPoint { x: 1920.0, y: 0.0 });

    assert_eq!(
        resolve_global_point(50.0, 25.0, MouseCoordinateSpace::Region, Some(&region), origin)
            .unwrap(),
        ScreenPoint {
            x: 2070.0,
            y: 225.0
        }
    );
    assert_eq!(
        resolve_global_point(
            0.5,
            0.5,
            MouseCoordinateSpace::Normalized,
            Some(&region),
            origin
        )
        .unwrap(),
        ScreenPoint {
            x: 2220.0,
            y: 350.0
        }
    );
    assert_eq!(
        resolve_global_point(200.0, 100.0, MouseCoordinateSpace::Pixel, Some(&region), origin)
            .unwrap(),
        ScreenPoint {
            x: 2120.0,
            y: 250.0
        }
    );
    assert_eq!(
        resolve_global_point(12.0, 34.0, MouseCoordinateSpace::Screen, None, origin).unwrap(),
        ScreenPoint { x: 12.0, y: 34.0 }
    );
    assert!(resolve_global_point(450.0, 10.0, MouseCoordinateSpace::Region, Some(&region), origin).is_err());
    assert!(resolve_global_point(1.2, 0.5, MouseCoordinateSpace::Normalized, Some(&region), origin).is_err());
}

#[test]
fn hotkey_parsing_windows_vk() {
    let parsed = parse_hotkey("ctrl+shift+p", &[]).unwrap();
    assert_eq!(parsed.canonical_key, "p");
    assert_eq!(parsed.vk_code, 0x50);
    assert_eq!(parsed.modifiers, vec![KeyModifier::Control, KeyModifier::Shift]);

    let ret = parse_hotkey("return", &[]).unwrap();
    assert_eq!(ret.vk_code, 0x0D);
    assert!(ret.modifiers.is_empty());

    let win_r = parse_hotkey("win+r", &[]).unwrap();
    assert_eq!(win_r.vk_code, 0x52);
    assert_eq!(win_r.modifiers, vec![KeyModifier::Command]);

    assert!(parse_hotkey("bogus+a", &[]).is_err());
    assert!(parse_hotkey("not_a_real_key", &[]).is_err());
}

#[tokio::test]
async fn mcp_protocol_and_two_section_capture() {
    let controller = EagleEyeController::new_ephemeral(Arc::new(MockBackend), 47899);
    let handler = McpToolHandler::new(Arc::clone(&controller));

    let init = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: "initialize".into(),
            params: Some(json!({ "protocolVersion": "2025-03-26" })),
        })
        .await
        .unwrap();
    assert_eq!(
        init.result.as_ref().unwrap()["protocolVersion"],
        "2025-03-26"
    );

    let list = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(2)),
            method: "tools/list".into(),
            params: None,
        })
        .await
        .unwrap();
    let names: Vec<String> = list.result.unwrap()["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for expected in [
        "get_status",
        "get_usage_guide",
        "list_displays",
        "list_windows",
        "set_window",
        "set_region",
        "capture_region",
        "start_recording",
        "stop_recording",
        "get_recorded_frames",
        "clear_buffer",
        "mouse_action",
        "keyboard_action",
    ] {
        assert!(names.contains(&expected.to_string()), "missing {expected}");
    }

    let guide = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(20)),
            method: "tools/call".into(),
            params: Some(json!({
                "name": "get_usage_guide",
                "arguments": { "topic": "performance" }
            })),
        })
        .await
        .unwrap();
    let guide_res = guide.result.unwrap();
    assert_eq!(guide_res["isError"], false);
    let guide_text = guide_res["content"][0]["text"].as_str().unwrap();
    assert!(guide_text.contains("include_ocr_blocks: true"));
    assert!(guide_text.contains("only_changed: true"));

    let guide_resource = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(21)),
            method: "resources/read".into(),
            params: Some(json!({ "uri": "eagleeye://guide" })),
        })
        .await
        .unwrap();
    let res_text = guide_resource.result.unwrap()["contents"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(res_text.contains("Reduce LLM Round-Trips"));

    // Select window 9001 and capture metadata-only vs metadata+image.
    let set_win = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(3)),
            method: "tools/call".into(),
            params: Some(json!({
                "name": "set_window",
                "arguments": { "window_id": 9001 }
            })),
        })
        .await
        .unwrap();
    assert_eq!(set_win.result.unwrap()["isError"], false);

    let meta_only = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(4)),
            method: "tools/call".into(),
            params: Some(json!({
                "name": "capture_region",
                "arguments": { "include_image": false }
            })),
        })
        .await
        .unwrap();
    let content1 = meta_only.result.unwrap()["content"].as_array().unwrap().clone();
    assert_eq!(content1.len(), 1);
    assert_eq!(content1[0]["type"], "text");
    assert!(content1[0]["text"].as_str().unwrap().contains("Hello Windows Agent"));

    let with_img = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(5)),
            method: "tools/call".into(),
            params: Some(json!({
                "name": "capture_region",
                "arguments": { "include_image": true, "image_format": "png" }
            })),
        })
        .await
        .unwrap();
    let content2 = with_img.result.unwrap()["content"].as_array().unwrap().clone();
    assert_eq!(content2.len(), 2);
    assert_eq!(content2[1]["type"], "image");
    assert_eq!(content2[1]["mimeType"], "image/png");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(content2[1]["data"].as_str().unwrap())
        .unwrap();
    assert!(decoded.starts_with(b"\x89PNG"));
}

#[tokio::test]
async fn input_control_disabled_returns_error() {
    let controller = EagleEyeController::new_ephemeral(Arc::new(MockBackend), 47898);
    controller.set_input_control_enabled(false).await;
    let handler = McpToolHandler::new(controller);

    let resp = handler
        .handle(JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(99)),
            method: "tools/call".into(),
            params: Some(json!({
                "name": "keyboard_action",
                "arguments": { "action": "type", "text": "hello" }
            })),
        })
        .await
        .unwrap();
    let res = resp.result.unwrap();
    assert_eq!(res["isError"], true);
    assert!(res["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("disabled"));
}

#[tokio::test]
async fn http_mcp_server_round_trip() {
    let controller = EagleEyeController::new_ephemeral(Arc::new(MockBackend), 0);
    let handler = Arc::new(McpToolHandler::new(controller));
    let server = LocalHttpMcpServer::new(0, handler);
    let listener = server.bind().await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        server.serve(listener).await;
    });

    // GET /health
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut health_resp = String::new();
    stream.read_to_string(&mut health_resp).await.unwrap();
    assert!(health_resp.contains("200 OK"));
    assert!(health_resp.contains(r#""status":"ok""#));

    // POST /mcp ping
    let body = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let mut stream2 = TcpStream::connect(addr).await.unwrap();
    stream2.write_all(req.as_bytes()).await.unwrap();
    let mut mcp_resp = String::new();
    stream2.read_to_string(&mut mcp_resp).await.unwrap();
    assert!(mcp_resp.contains("200 OK"));
    let json_part = mcp_resp.split("\r\n\r\n").nth(1).unwrap();
    let parsed: Value = serde_json::from_str(json_part).unwrap();
    assert_eq!(parsed["id"], 7);
    assert_eq!(parsed["result"], json!({}));

    server_task.abort();
}
