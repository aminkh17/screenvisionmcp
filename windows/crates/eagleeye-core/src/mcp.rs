use std::sync::Arc;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::backend::reencode_png_to_jpeg;
use crate::config::{
    DEFAULT_BUFFER_CAPACITY, DEFAULT_RECORDING_FPS, MCP_PROTOCOL_VERSION, SERVER_NAME,
    SERVER_VERSION, SUPPORTED_PROTOCOL_VERSIONS,
};
use crate::controller::EagleEyeController;
use crate::error::{EagleEyeError, Result};
use crate::guide::{render_usage_guide, UsageGuideTopic};
use crate::models::{
    CaptureMetadata, CaptureRegion, CapturedFrame, ImageFormat, KeyModifier, KeyboardActionRequest,
    KeyboardActionType, MouseActionRequest, MouseActionType, MouseButtonType, MouseCoordinateSpace,
    RecordingState, ScreenRect,
};

#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    #[allow(dead_code)]
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

impl JsonRpcRequest {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub struct McpToolHandler {
    controller: Arc<EagleEyeController>,
}

impl McpToolHandler {
    pub fn new(controller: Arc<EagleEyeController>) -> Self {
        Self { controller }
    }

    pub async fn handle_raw_json(&self, data: &[u8]) -> Option<Vec<u8>> {
        let req: JsonRpcRequest = match serde_json::from_slice(data) {
            Ok(r) => r,
            Err(_) => {
                let err = JsonRpcResponse::err(Value::Null, -32700, "Parse error");
                return serde_json::to_vec(&err).ok();
            }
        };
        let resp = self.handle(req).await?;
        serde_json::to_vec(&resp).ok()
    }

    pub async fn handle(&self, request: JsonRpcRequest) -> Option<JsonRpcResponse> {
        if request.method == "notifications/initialized"
            || request.method == "notifications/cancelled"
            || request.is_notification()
        {
            return None;
        }

        let id = request.id.unwrap_or(Value::Null);
        let params = request.params.as_ref().and_then(|v| v.as_object());

        match request.method.as_str() {
            "initialize" => {
                let requested = params
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str());
                let negotiated = match requested {
                    Some(ver) if SUPPORTED_PROTOCOL_VERSIONS.contains(&ver) => ver,
                    _ => MCP_PROTOCOL_VERSION,
                };
                Some(JsonRpcResponse::ok(
                    id,
                    json!({
                        "protocolVersion": negotiated,
                        "capabilities": {
                            "tools": { "listChanged": false },
                            "resources": { "subscribe": false, "listChanged": false }
                        },
                        "serverInfo": {
                            "name": SERVER_NAME,
                            "version": SERVER_VERSION
                        },
                        "instructions": "EagleEye observes a user-selected screen region or window on Windows and can send mouse/keyboard actions. Call `get_usage_guide` (or read resource `eagleeye://guide`) for best practices on low-latency, token-efficient usage (OCR-first with bounding boxes, JPEG fallback, window locking, ring-buffer diff monitoring, and keyboard-driven round-trip reduction). Responses are structured into two sections: 'metadata' (JSON with on-device OCR text, optional bounding boxes, region/window info, timestamp, image_info, and recording state) and an optional image content block returned only when include_image/include_images is true."
                    }),
                ))
            }

            "ping" => Some(JsonRpcResponse::ok(id, json!({}))),

            "tools/list" => Some(JsonRpcResponse::ok(
                id,
                json!({ "tools": tool_definitions() }),
            )),

            "tools/call" => {
                let Some(name) = params.and_then(|p| p.get("name")).and_then(|v| v.as_str()) else {
                    return Some(JsonRpcResponse::err(id, -32602, "Invalid params"));
                };
                let args = params
                    .and_then(|p| p.get("arguments"))
                    .and_then(|v| v.as_object())
                    .cloned()
                    .unwrap_or_default();
                let result = self.call_tool(name, &args).await;
                Some(JsonRpcResponse::ok(id, result))
            }

            "resources/list" => Some(JsonRpcResponse::ok(
                id,
                json!({
                    "resources": [
                        {
                            "uri": "eagleeye://status",
                            "name": "EagleEye Status",
                            "description": "Current permission, selected region/window, recording state, and display metadata.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "eagleeye://latest/metadata",
                            "name": "Latest Capture Metadata",
                            "description": "Metadata and OCR text from the most recent captured frame.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "eagleeye://guide",
                            "name": "EagleEye Agent Skill & Efficiency Guide",
                            "description": "Best practices for fast, token-efficient EagleEye usage (OCR-first clicking, JPEG fallback, occluded window locking, ring-buffer diff monitoring, and keyboard-driven automation).",
                            "mimeType": "text/markdown"
                        }
                    ]
                }),
            )),

            "resources/read" => {
                let Some(uri) = params.and_then(|p| p.get("uri")).and_then(|v| v.as_str()) else {
                    return Some(JsonRpcResponse::err(id, -32602, "Invalid params"));
                };
                Some(self.read_resource(id, uri).await)
            }

            _ => Some(JsonRpcResponse::err(id, -32601, "Method not found")),
        }
    }

    async fn read_resource(&self, id: Value, uri: &str) -> JsonRpcResponse {
        match uri {
            "eagleeye://status" => {
                let status = self.controller.get_status().await;
                let text = pretty_json(&status);
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": text
                        }]
                    }),
                )
            }
            "eagleeye://latest/metadata" => {
                let latest = self.controller.latest_frame().await;
                let text = match latest {
                    Some(frame) => pretty_json(&json!({ "metadata": frame.metadata })),
                    None => r#"{"metadata": null, "note": "No frames captured yet."}"#.to_string(),
                };
                JsonRpcResponse::ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": text
                        }]
                    }),
                )
            }
            "eagleeye://guide" => JsonRpcResponse::ok(
                id,
                json!({
                    "contents": [{
                        "uri": uri,
                        "mimeType": "text/markdown",
                        "text": render_usage_guide(UsageGuideTopic::All)
                    }]
                }),
            ),
            _ => JsonRpcResponse::err(id, -32002, format!("Resource not found: {uri}")),
        }
    }

    async fn call_tool(&self, name: &str, args: &Map<String, Value>) -> Value {
        match self.dispatch_tool(name, args).await {
            Ok(val) => val,
            Err(err) => error_result(&err.to_string()),
        }
    }

    async fn dispatch_tool(&self, name: &str, args: &Map<String, Value>) -> Result<Value> {
        match name {
            "get_status" => {
                let status = self.controller.get_status().await;
                Ok(ok_text(pretty_json(&status)))
            }

            "get_usage_guide" => {
                let topic_str = args
                    .get("topic")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                let topic = UsageGuideTopic::parse(topic_str)?;
                Ok(ok_text(render_usage_guide(topic)))
            }

            "list_displays" => {
                let displays = self.controller.list_displays().await?;
                Ok(ok_text(pretty_json(&json!({ "displays": displays }))))
            }

            "list_windows" => {
                let on_screen_only = args
                    .get("on_screen_only")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let include_untitled = args
                    .get("include_untitled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let app_filter = args
                    .get("app_filter")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let windows = self
                    .controller
                    .list_windows(on_screen_only, include_untitled, app_filter)
                    .await?;
                Ok(ok_text(pretty_json(&json!({ "windows": windows }))))
            }

            "set_window" => {
                let win_id = args
                    .get("window_id")
                    .and_then(|v| v.as_u64())
                    .filter(|&id| id > 0)
                    .ok_or_else(|| {
                        EagleEyeError::InvalidArgument(
                            "window_id is required and must be a positive integer.".into(),
                        )
                    })? as u32;
                let windows = self.controller.list_windows(false, true, None).await?;
                let target = windows
                    .into_iter()
                    .find(|w| w.window_id == win_id)
                    .ok_or(EagleEyeError::WindowNotFound(win_id))?;
                self.controller.set_window(target.clone()).await;
                Ok(ok_text(pretty_json(&json!({ "selected_window": target }))))
            }

            "set_region" => {
                let x = req_f64(args, "x")?;
                let y = req_f64(args, "y")?;
                let width = req_f64(args, "width")?;
                let height = req_f64(args, "height")?;
                let displays = self.controller.list_displays().await.unwrap_or_default();
                let requested_display = args
                    .get("display_id")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                let target_display_id = requested_display
                    .or_else(|| displays.iter().find(|d| d.is_primary).map(|d| d.id))
                    .unwrap_or(1);
                let scale = displays
                    .iter()
                    .find(|d| d.id == target_display_id)
                    .map(|d| d.scale_factor)
                    .unwrap_or(1.0);
                let region = CaptureRegion {
                    display_id: target_display_id,
                    rect: ScreenRect {
                        x,
                        y,
                        width,
                        height,
                    },
                    scale_factor: scale,
                };
                self.controller.set_region(region.clone()).await?;
                Ok(ok_text(pretty_json(&json!({ "selected_region": region }))))
            }

            "capture_region" => {
                let include_image = args
                    .get("include_image")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let include_ocr = args
                    .get("include_ocr")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let include_ocr_blocks = args
                    .get("include_ocr_blocks")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let format =
                    ImageFormat::from_str_opt(args.get("image_format").and_then(|v| v.as_str()));
                let languages = parse_languages(args.get("languages"));
                let store_in_buffer = args
                    .get("store_in_buffer")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let override_window_id = args
                    .get("window_id")
                    .and_then(|v| v.as_u64())
                    .filter(|&id| id > 0)
                    .map(|id| id as u32);

                let override_region = if let Some(reg_obj) =
                    args.get("region").and_then(|v| v.as_object())
                {
                    let x = req_f64(reg_obj, "x")?;
                    let y = req_f64(reg_obj, "y")?;
                    let width = req_f64(reg_obj, "width")?;
                    let height = req_f64(reg_obj, "height")?;
                    let displays = self.controller.list_displays().await.unwrap_or_default();
                    let target_display_id = reg_obj
                        .get("display_id")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u32)
                        .or_else(|| displays.iter().find(|d| d.is_primary).map(|d| d.id))
                        .unwrap_or(1);
                    let scale = displays
                        .iter()
                        .find(|d| d.id == target_display_id)
                        .map(|d| d.scale_factor)
                        .unwrap_or(1.0);
                    Some(CaptureRegion {
                        display_id: target_display_id,
                        rect: ScreenRect {
                            x,
                            y,
                            width,
                            height,
                        },
                        scale_factor: scale,
                    })
                } else {
                    None
                };

                let frame = self
                    .controller
                    .capture_once(
                        override_region,
                        override_window_id,
                        include_ocr,
                        languages,
                        store_in_buffer,
                        "on_demand",
                    )
                    .await?;

                Ok(build_two_section_response(
                    &frame,
                    include_image,
                    include_ocr_blocks,
                    format,
                ))
            }

            "start_recording" => {
                let fps = args
                    .get("fps")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(DEFAULT_RECORDING_FPS);
                let max_frames = args
                    .get("max_frames")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .unwrap_or(DEFAULT_BUFFER_CAPACITY);
                let run_ocr = args
                    .get("run_ocr")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let languages = parse_languages(args.get("languages"));
                let state = self
                    .controller
                    .start_recording(fps, max_frames, run_ocr, languages)
                    .await?;
                Ok(ok_text(pretty_json(&json!({ "recording_state": state }))))
            }

            "stop_recording" => {
                let (state, duration_seconds) = self.controller.stop_recording().await;
                Ok(ok_text(pretty_json(&json!({
                    "recording_state": state,
                    "duration_seconds": duration_seconds
                }))))
            }

            "get_recorded_frames" => {
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as usize)
                    .unwrap_or(10);
                let since_id = args.get("since_capture_id").and_then(|v| v.as_str());
                let only_changed = args
                    .get("only_changed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let include_images = args
                    .get("include_images")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let include_ocr_blocks = args
                    .get("include_ocr_blocks")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let format =
                    ImageFormat::from_str_opt(args.get("image_format").and_then(|v| v.as_str()));

                let frames = self
                    .controller
                    .get_recorded_frames(limit, since_id, only_changed)
                    .await;
                let recording_state = self.controller.current_recording_state().await;

                Ok(build_batch_two_section_response(
                    &frames,
                    &recording_state,
                    include_images,
                    include_ocr_blocks,
                    format,
                ))
            }

            "clear_buffer" => {
                let state = self.controller.clear_buffer().await;
                Ok(ok_text(pretty_json(&json!({
                    "cleared": true,
                    "recording_state": state
                }))))
            }

            "mouse_action" => {
                let action_str = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        EagleEyeError::InvalidArgument(format!(
                            "action is required and must be one of: {}.",
                            MouseActionType::ALL.join(", ")
                        ))
                    })?;
                let action = MouseActionType::parse(action_str).ok_or_else(|| {
                    EagleEyeError::InvalidArgument(format!(
                        "action must be one of: {}.",
                        MouseActionType::ALL.join(", ")
                    ))
                })?;
                let space_str = args
                    .get("coordinate_space")
                    .and_then(|v| v.as_str())
                    .unwrap_or("region");
                let space = MouseCoordinateSpace::parse(space_str).ok_or_else(|| {
                    EagleEyeError::InvalidArgument(
                        "coordinate_space must be one of: region, normalized, pixel, screen."
                            .into(),
                    )
                })?;
                let button_str = args
                    .get("button")
                    .and_then(|v| v.as_str())
                    .unwrap_or("left");
                let button = MouseButtonType::parse(button_str).ok_or_else(|| {
                    EagleEyeError::InvalidArgument(
                        "button must be one of: left, right, center.".into(),
                    )
                })?;
                let modifiers = parse_modifiers(args.get("modifiers"));

                let req = MouseActionRequest {
                    action,
                    x: args.get("x").and_then(|v| v.as_f64()),
                    y: args.get("y").and_then(|v| v.as_f64()),
                    to_x: args.get("to_x").and_then(|v| v.as_f64()),
                    to_y: args.get("to_y").and_then(|v| v.as_f64()),
                    coordinate_space: space,
                    button,
                    clicks: args.get("clicks").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                    delta_x: args.get("delta_x").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    delta_y: args.get("delta_y").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    scroll_unit: args
                        .get("scroll_unit")
                        .and_then(|v| v.as_str())
                        .unwrap_or("line")
                        .to_string(),
                    steps: args.get("steps").and_then(|v| v.as_u64()).unwrap_or(10) as u32,
                    duration_ms: args
                        .get("duration_ms")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(150),
                    modifiers,
                    restore_position: args
                        .get("restore_position")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                };

                let result = self.controller.perform_mouse_action(req).await?;
                Ok(ok_text(pretty_json(&result)))
            }

            "keyboard_action" => {
                let action_str = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        EagleEyeError::InvalidArgument(format!(
                            "action is required and must be one of: {}.",
                            KeyboardActionType::ALL.join(", ")
                        ))
                    })?;
                let action = KeyboardActionType::parse(action_str).ok_or_else(|| {
                    EagleEyeError::InvalidArgument(format!(
                        "action must be one of: {}.",
                        KeyboardActionType::ALL.join(", ")
                    ))
                })?;

                let req = KeyboardActionRequest {
                    action,
                    text: args
                        .get("text")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    key: args
                        .get("key")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    modifiers: parse_modifiers(args.get("modifiers")),
                    delay_ms: args.get("delay_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                    repeat_count: args.get("repeat").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                };

                let result = self.controller.perform_keyboard_action(req).await?;
                Ok(ok_text(pretty_json(&result)))
            }

            _ => Err(EagleEyeError::InvalidArgument(format!(
                "Unknown tool: {name}"
            ))),
        }
    }
}

fn build_two_section_response(
    frame: &CapturedFrame,
    include_image: bool,
    include_ocr_blocks: bool,
    format: ImageFormat,
) -> Value {
    let mut meta = frame
        .metadata
        .with_options(include_image, include_ocr_blocks, None);
    let mut content = Vec::with_capacity(if include_image { 2 } else { 1 });

    let image_block = if include_image {
        let (bytes, mime) = prepare_image(frame, format);
        meta.image_info.mime_type = mime.to_string();
        meta.image_info.byte_size = bytes.len();
        meta.image_info.included = true;
        Some(mcp_image_block(&bytes, mime))
    } else {
        None
    };

    let text_payload = pretty_json(&json!({
        "metadata": meta,
        "image_attached": image_block.is_some()
    }));
    content.push(mcp_text_block(text_payload));
    if let Some(img) = image_block {
        content.push(img);
    }

    json!({
        "content": content,
        "isError": false
    })
}

fn build_batch_two_section_response(
    frames: &[CapturedFrame],
    recording_state: &RecordingState,
    include_images: bool,
    include_ocr_blocks: bool,
    format: ImageFormat,
) -> Value {
    let mut metadata_list: Vec<CaptureMetadata> = Vec::with_capacity(frames.len());
    let mut image_blocks: Vec<Value> = Vec::new();

    for frame in frames {
        let mut meta = frame
            .metadata
            .with_options(include_images, include_ocr_blocks, None);
        meta.recording_state = None;
        if include_images {
            let (bytes, mime) = prepare_image(frame, format);
            meta.image_info.mime_type = mime.to_string();
            meta.image_info.byte_size = bytes.len();
            meta.image_info.included = true;
            image_blocks.push(mcp_image_block(&bytes, mime));
        }
        metadata_list.push(meta);
    }

    let payload = pretty_json(&json!({
        "metadata": {
            "count": metadata_list.len(),
            "recording_state": recording_state,
            "frames": metadata_list
        },
        "images_attached_count": image_blocks.len()
    }));

    let mut content = Vec::with_capacity(1 + image_blocks.len());
    content.push(mcp_text_block(payload));
    content.extend(image_blocks);

    json!({
        "content": content,
        "isError": false
    })
}

fn prepare_image(frame: &CapturedFrame, format: ImageFormat) -> (Vec<u8>, &'static str) {
    if format == ImageFormat::Jpeg {
        if let Some(ref existing) = frame.jpeg_data {
            return (existing.clone(), ImageFormat::Jpeg.mime_type());
        }
        if let Ok(jpeg) = reencode_png_to_jpeg(&frame.png_data, 82) {
            return (jpeg, ImageFormat::Jpeg.mime_type());
        }
    }
    (frame.png_data.clone(), ImageFormat::Png.mime_type())
}

fn mcp_text_block(text: String) -> Value {
    json!({
        "type": "text",
        "text": text
    })
}

fn mcp_image_block(bytes: &[u8], mime_type: &str) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    json!({
        "type": "image",
        "data": b64,
        "mimeType": mime_type
    })
}

fn ok_text(text: String) -> Value {
    json!({
        "content": [mcp_text_block(text)],
        "isError": false
    })
}

fn error_result(message: &str) -> Value {
    json!({
        "content": [mcp_text_block(pretty_json(&json!({ "error": message })))],
        "isError": true
    })
}

fn pretty_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string())
}

fn req_f64(args: &Map<String, Value>, key: &str) -> Result<f64> {
    args.get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| EagleEyeError::InvalidArgument(format!("{key} is required and must be a number.")))
}

fn parse_languages(val: Option<&Value>) -> Vec<String> {
    let list: Vec<String> = val
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        vec!["en-US".to_string()]
    } else {
        list
    }
}

fn parse_modifiers(val: Option<&Value>) -> Vec<KeyModifier> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().and_then(KeyModifier::parse))
                .collect()
        })
        .unwrap_or_default()
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_status",
            "description": "Get EagleEye status including platform, capture/input permissions, selected region/window, recording state, MCP endpoint, and connected displays.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "get_usage_guide",
            "description": "Return the EagleEye agent skill & efficiency guide: how to minimize latency, tokens, and LLM round-trips (OCR+bounding boxes before images, JPEG fallback, window locking, ring-buffer diff monitoring, exact OCR-to-click coordinate math, and keyboard/CLI-bridge patterns). Call this once before starting a GUI automation session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "enum": UsageGuideTopic::ALL,
                        "default": "all",
                        "description": "Section to return: 'all', 'performance', 'coordinates', 'automation', or 'workflows'."
                    }
                }
            }
        },
        {
            "name": "list_displays",
            "description": "List connected monitors with display ID, bounds, pixel dimensions, and DPI scale factor.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_windows",
            "description": "List open application windows (window_id, title, app_name, bounds, is_on_screen) so you can capture a specific window even when covered by other windows.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "on_screen_only": { "type": "boolean", "default": true, "description": "Set false to include minimized/hidden windows." },
                    "include_untitled": { "type": "boolean", "default": false, "description": "Include windows with empty titles." },
                    "app_filter": { "type": "string", "description": "Optional case-insensitive filter matching app name or window title." }
                }
            }
        },
        {
            "name": "set_window",
            "description": "Select a specific window for occluded-safe capture via Win32 PrintWindow (PW_RENDERFULLCONTENT). Works even when covered by other windows.",
            "inputSchema": {
                "type": "object",
                "required": ["window_id"],
                "properties": {
                    "window_id": { "type": "integer", "description": "Window ID (HWND) from list_windows." }
                }
            }
        },
        {
            "name": "set_region",
            "description": "Set the screen region to observe (in display-local coordinates). Users can also select a region visually from the EagleEye system tray app.",
            "inputSchema": {
                "type": "object",
                "required": ["x", "y", "width", "height"],
                "properties": {
                    "x": { "type": "number", "description": "Left X offset relative to the display origin." },
                    "y": { "type": "number", "description": "Top Y offset relative to the display origin." },
                    "width": { "type": "number", "description": "Region width." },
                    "height": { "type": "number", "description": "Region height." },
                    "display_id": { "type": "integer", "description": "Optional display ID from list_displays. Defaults to primary monitor." }
                }
            }
        },
        {
            "name": "capture_region",
            "description": "Capture the selected screen region or window on demand. Always returns Section 1 (metadata JSON with on-device OCR text). Returns Section 2 (base64 image content block) only when include_image is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_image": { "type": "boolean", "default": false, "description": "Attach the captured image as an MCP image content block." },
                    "image_format": { "type": "string", "enum": ["png", "jpeg"], "default": "png" },
                    "include_ocr": { "type": "boolean", "default": true, "description": "Run on-device Windows OCR on the captured region/window." },
                    "include_ocr_blocks": { "type": "boolean", "default": false, "description": "Include per-line OCR bounding boxes in metadata." },
                    "languages": { "type": "array", "items": { "type": "string" }, "description": "Optional BCP-47 OCR language hints (default: ['en-US'])." },
                    "store_in_buffer": { "type": "boolean", "default": true, "description": "Append this capture to the rolling ring buffer." },
                    "window_id": { "type": "integer", "description": "Optional one-off window_id override (works even if covered by other windows)." },
                    "region": {
                        "type": "object",
                        "description": "Optional one-off region override.",
                        "properties": {
                            "x": { "type": "number" },
                            "y": { "type": "number" },
                            "width": { "type": "number" },
                            "height": { "type": "number" },
                            "display_id": { "type": "integer" }
                        }
                    }
                }
            }
        },
        {
            "name": "start_recording",
            "description": "Start continuous rolling ring-buffer recording of the selected region or window.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fps": { "type": "number", "default": 1.0, "description": "Capture rate in frames per second (0.1 to 5.0)." },
                    "max_frames": { "type": "integer", "default": 60, "description": "Maximum frames retained in the rolling ring buffer (1 to 300)." },
                    "run_ocr": { "type": "boolean", "default": true, "description": "Run on-device OCR on each recorded frame." },
                    "languages": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "stop_recording",
            "description": "Stop rolling ring-buffer recording and return session summary.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "get_recorded_frames",
            "description": "Fetch captured frames from the rolling ring buffer. Always returns Section 1 (metadata JSON with OCR text). Optionally attaches Section 2 (image content blocks) when include_images is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "default": 10 },
                    "since_capture_id": { "type": "string" },
                    "only_changed": { "type": "boolean", "default": false },
                    "include_images": { "type": "boolean", "default": false },
                    "image_format": { "type": "string", "enum": ["png", "jpeg"], "default": "png" },
                    "include_ocr_blocks": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "clear_buffer",
            "description": "Clear all frames currently stored in the rolling ring buffer.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "mouse_action",
            "description": "Send mouse actions (move, click, double_click, right_click, middle_click, mouse_down, mouse_up, drag, scroll). Defaults to coordinates relative to the selected region/window's top-left corner.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": MouseActionType::ALL },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "to_x": { "type": "number" },
                    "to_y": { "type": "number" },
                    "coordinate_space": { "type": "string", "enum": ["region", "normalized", "pixel", "screen"], "default": "region" },
                    "button": { "type": "string", "enum": ["left", "right", "center"], "default": "left" },
                    "clicks": { "type": "integer", "default": 1 },
                    "delta_x": { "type": "number", "default": 0 },
                    "delta_y": { "type": "number", "default": 0 },
                    "scroll_unit": { "type": "string", "enum": ["line", "pixel"], "default": "line" },
                    "steps": { "type": "integer", "default": 10 },
                    "duration_ms": { "type": "integer", "default": 150 },
                    "modifiers": { "type": "array", "items": { "type": "string", "enum": ["command", "shift", "option", "control"] } },
                    "restore_position": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "keyboard_action",
            "description": "Send keyboard actions (type Unicode text, press named keys, hotkeys like 'ctrl+shift+p', key_down, key_up).",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": KeyboardActionType::ALL },
                    "text": { "type": "string", "description": "Unicode text to type for action 'type'." },
                    "key": { "type": "string", "description": "Key name (return, tab, escape, space, delete, left, up, f5, a) or combo (ctrl+c, ctrl+shift+p, win+r)." },
                    "modifiers": { "type": "array", "items": { "type": "string", "enum": ["command", "shift", "option", "control"] } },
                    "delay_ms": { "type": "integer", "default": 0 },
                    "repeat": { "type": "integer", "default": 1 }
                }
            }
        }
    ])
}
