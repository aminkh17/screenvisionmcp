use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::backend::PlatformBackend;
use crate::buffer::{compute_change_ratio, compute_fingerprint_rgba, FrameRingBuffer};
use crate::config::{
    iso8601_now, DEFAULT_BUFFER_CAPACITY, DEFAULT_HOST, DEFAULT_RECORDING_FPS,
    MCP_PROTOCOL_VERSION, SERVER_NAME, SERVER_VERSION,
};
use crate::error::{EagleEyeError, Result};
use crate::models::{
    CaptureMetadata, CaptureRegion, CapturedFrame, DisplayInfo, ImageFormat, ImageInfo,
    KeyboardActionRequest, KeyboardActionResult, MouseActionRequest, MouseActionResult,
    RecordingState, ScreenRect, ServiceStatus, WindowInfo,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedSettings {
    selected_region: Option<CaptureRegion>,
    selected_window: Option<WindowInfo>,
    mouse_control_enabled: Option<bool>,
}

struct ControllerState {
    selected_region: Option<CaptureRegion>,
    selected_window: Option<WindowInfo>,
    mouse_control_enabled: bool,
    is_recording: bool,
    recording_fps: f64,
    recording_started_at: Option<String>,
    recording_started_instant: Option<Instant>,
    frames_captured_in_session: usize,
    recording_task: Option<JoinHandle<()>>,
    last_fingerprint: Option<Vec<u8>>,
    last_capture_metadata: Option<CaptureMetadata>,
    last_error: Option<String>,
    buffer: FrameRingBuffer,
}

pub struct EagleEyeController {
    backend: Arc<dyn PlatformBackend>,
    port: u16,
    state: Mutex<ControllerState>,
    sequence: AtomicU64,
    persist_settings: bool,
}

impl EagleEyeController {
    pub fn new(backend: Arc<dyn PlatformBackend>, port: u16) -> Arc<Self> {
        Self::with_persistence(backend, port, true)
    }

    pub fn new_ephemeral(backend: Arc<dyn PlatformBackend>, port: u16) -> Arc<Self> {
        Self::with_persistence(backend, port, false)
    }

    fn with_persistence(
        backend: Arc<dyn PlatformBackend>,
        port: u16,
        persist_settings: bool,
    ) -> Arc<Self> {
        let saved = if persist_settings {
            Self::load_settings().unwrap_or_default()
        } else {
            PersistedSettings::default()
        };

        Arc::new(Self {
            backend,
            port,
            state: Mutex::new(ControllerState {
                selected_region: saved.selected_region,
                selected_window: saved.selected_window,
                mouse_control_enabled: saved.mouse_control_enabled.unwrap_or(true),
                is_recording: false,
                recording_fps: DEFAULT_RECORDING_FPS,
                recording_started_at: None,
                recording_started_instant: None,
                frames_captured_in_session: 0,
                recording_task: None,
                last_fingerprint: None,
                last_capture_metadata: None,
                last_error: None,
                buffer: FrameRingBuffer::new(DEFAULT_BUFFER_CAPACITY),
            }),
            sequence: AtomicU64::new(0),
            persist_settings,
        })
    }

    pub fn http_endpoint(&self) -> String {
        format!("http://{}:{}/mcp", DEFAULT_HOST, self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn set_input_control_enabled(&self, enabled: bool) {
        let mut st = self.state.lock().await;
        st.mouse_control_enabled = enabled;
        self.save_state_locked(&st);
    }

    pub async fn is_input_control_enabled(&self) -> bool {
        self.state.lock().await.mouse_control_enabled
    }

    pub async fn set_region(&self, region: CaptureRegion) -> Result<()> {
        if !region.rect.is_valid() {
            return Err(EagleEyeError::InvalidRegion(
                "width and height must be positive finite numbers.".into(),
            ));
        }
        let mut st = self.state.lock().await;
        st.selected_window = None;
        st.selected_region = Some(region);
        st.last_error = None;
        self.save_state_locked(&st);
        Ok(())
    }

    pub async fn set_window(&self, window: WindowInfo) {
        let mut st = self.state.lock().await;
        st.selected_region = None;
        st.selected_window = Some(window);
        st.last_error = None;
        self.save_state_locked(&st);
    }

    pub async fn clear_target(&self) {
        let mut st = self.state.lock().await;
        st.selected_region = None;
        st.selected_window = None;
        self.save_state_locked(&st);
    }

    pub async fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        let backend = Arc::clone(&self.backend);
        tokio::task::spawn_blocking(move || backend.list_displays())
            .await
            .map_err(|e| EagleEyeError::CaptureFailed(e.to_string()))?
    }

    pub async fn list_windows(
        &self,
        on_screen_only: bool,
        include_untitled: bool,
        app_filter: Option<String>,
    ) -> Result<Vec<WindowInfo>> {
        let backend = Arc::clone(&self.backend);
        tokio::task::spawn_blocking(move || {
            backend.list_windows(on_screen_only, include_untitled, app_filter.as_deref())
        })
        .await
        .map_err(|e| EagleEyeError::CaptureFailed(e.to_string()))?
    }

    pub async fn current_recording_state(&self) -> RecordingState {
        let st = self.state.lock().await;
        Self::recording_state_from(&st)
    }

    pub async fn get_status(&self) -> ServiceStatus {
        let displays = self.list_displays().await.unwrap_or_default();
        let st = self.state.lock().await;
        let capture_mode = if st.selected_window.is_some() {
            "window"
        } else if st.selected_region.is_some() {
            "region"
        } else {
            "none"
        };

        ServiceStatus {
            server_name: SERVER_NAME.to_string(),
            server_version: SERVER_VERSION.to_string(),
            mcp_protocol_version: MCP_PROTOCOL_VERSION.to_string(),
            platform: self.backend.platform_name().to_string(),
            http_endpoint: self.http_endpoint(),
            screen_recording_permission: self.backend.has_capture_permission(),
            accessibility_permission: self.backend.has_input_permission(),
            mouse_control_enabled: st.mouse_control_enabled,
            capture_mode: capture_mode.to_string(),
            selected_region: st.selected_region.clone(),
            selected_window: st.selected_window.clone(),
            recording: Self::recording_state_from(&st),
            displays,
        }
    }

    pub async fn latest_frame(&self) -> Option<CapturedFrame> {
        self.state.lock().await.buffer.latest()
    }

    pub async fn capture_once(
        &self,
        override_region: Option<CaptureRegion>,
        override_window_id: Option<u32>,
        run_ocr: bool,
        languages: Vec<String>,
        store_in_buffer: bool,
        source: &str,
    ) -> Result<CapturedFrame> {
        let (target_window_id, target_region) = {
            let st = self.state.lock().await;
            let win_id = override_window_id.or_else(|| {
                if override_region.is_none() {
                    st.selected_window.as_ref().map(|w| w.window_id)
                } else {
                    None
                }
            });
            let reg = override_region.or_else(|| st.selected_region.clone());
            (win_id, reg)
        };

        let backend = Arc::clone(&self.backend);
        let langs = if languages.is_empty() {
            vec!["en-US".to_string()]
        } else {
            languages
        };

        let capture_result = tokio::task::spawn_blocking(move || -> Result<_> {
            let (raw, effective_region, window_info) = if let Some(wid) = target_window_id {
                let win_out = backend.capture_window(wid)?;
                let displays = backend.list_displays().unwrap_or_default();
                let display_origin = displays
                    .iter()
                    .find(|d| d.id == win_out.display_id)
                    .map(|d| (d.bounds.x, d.bounds.y))
                    .unwrap_or((0.0, 0.0));
                let region = CaptureRegion {
                    display_id: win_out.display_id,
                    rect: ScreenRect {
                        x: win_out.window.bounds.x - display_origin.0,
                        y: win_out.window.bounds.y - display_origin.1,
                        width: win_out.window.bounds.width,
                        height: win_out.window.bounds.height,
                    },
                    scale_factor: win_out.scale_factor,
                };
                (win_out.image, region, Some(win_out.window))
            } else if let Some(reg) = target_region {
                let raw = backend.capture_region(&reg)?;
                (raw, reg, None)
            } else {
                return Err(EagleEyeError::NoTargetSelected);
            };

            let png_data = raw.encode_png()?;
            let fingerprint = compute_fingerprint_rgba(&raw.rgba, raw.width, raw.height);
            let ocr = if run_ocr {
                Some(backend.recognize_text(&raw, &langs)?)
            } else {
                None
            };

            Ok((
                raw.width,
                raw.height,
                png_data,
                fingerprint,
                ocr,
                effective_region,
                window_info,
            ))
        })
        .await
        .map_err(|e| EagleEyeError::CaptureFailed(e.to_string()))??;

        let (width, height, png_data, fingerprint, ocr, effective_region, window_info) =
            capture_result;

        let seq = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let capture_id = format!("cap_{seq}_{short_id}");

        let mut st = self.state.lock().await;
        if override_window_id.is_none() {
            if let Some(ref updated_win) = window_info {
                st.selected_window = Some(updated_win.clone());
            }
        }

        let change_ratio = compute_change_ratio(st.last_fingerprint.as_deref(), &fingerprint);
        st.last_fingerprint = Some(fingerprint.clone());

        let recording_state = Self::recording_state_from(&st);
        let metadata = CaptureMetadata {
            capture_id,
            timestamp: iso8601_now(),
            source: source.to_string(),
            region: effective_region,
            window_info,
            ocr,
            image_info: ImageInfo {
                width,
                height,
                mime_type: ImageFormat::Png.mime_type().to_string(),
                byte_size: png_data.len(),
                included: false,
            },
            change_ratio,
            recording_state: Some(recording_state),
        };

        let frame = CapturedFrame {
            metadata: metadata.clone(),
            png_data,
            jpeg_data: None,
            fingerprint,
        };

        if store_in_buffer {
            st.buffer.push(frame.clone());
        }
        st.last_capture_metadata = Some(metadata);
        st.last_error = None;
        Ok(frame)
    }

    pub async fn start_recording(
        self: &Arc<Self>,
        fps: f64,
        max_frames: usize,
        run_ocr: bool,
        languages: Vec<String>,
    ) -> Result<RecordingState> {
        let clamped_fps = fps.clamp(0.1, 5.0);
        let clamped_max = max_frames.clamp(1, 300);

        let mut st = self.state.lock().await;
        if st.selected_region.is_none() && st.selected_window.is_none() {
            return Err(EagleEyeError::NoTargetSelected);
        }

        if let Some(handle) = st.recording_task.take() {
            handle.abort();
        }

        st.buffer.set_capacity(clamped_max);
        st.recording_fps = clamped_fps;
        st.recording_started_at = Some(iso8601_now());
        st.recording_started_instant = Some(Instant::now());
        st.frames_captured_in_session = 0;
        st.is_recording = true;
        st.last_error = None;

        let interval = Duration::from_secs_f64(1.0 / clamped_fps);
        let ctrl = Arc::clone(self);

        let handle = tokio::spawn(async move {
            loop {
                let tick_start = Instant::now();
                match ctrl
                    .capture_once(None, None, run_ocr, languages.clone(), true, "recording")
                    .await
                {
                    Ok(_) => {
                        let mut guard = ctrl.state.lock().await;
                        guard.frames_captured_in_session += 1;
                    }
                    Err(err) => {
                        let mut guard = ctrl.state.lock().await;
                        guard.last_error = Some(err.to_string());
                    }
                }
                let elapsed = tick_start.elapsed();
                let sleep_for = interval
                    .checked_sub(elapsed)
                    .unwrap_or_else(|| Duration::from_millis(50));
                tokio::time::sleep(sleep_for).await;
            }
        });

        st.recording_task = Some(handle);
        Ok(Self::recording_state_from(&st))
    }

    pub async fn stop_recording(&self) -> (RecordingState, f64) {
        let mut st = self.state.lock().await;
        if let Some(handle) = st.recording_task.take() {
            handle.abort();
        }
        let duration_secs = st
            .recording_started_instant
            .take()
            .map(|start| (start.elapsed().as_secs_f64() * 100.0).round() / 100.0)
            .unwrap_or(0.0);
        st.is_recording = false;
        (Self::recording_state_from(&st), duration_secs)
    }

    pub async fn get_recorded_frames(
        &self,
        limit: usize,
        since_capture_id: Option<&str>,
        only_changed: bool,
    ) -> Vec<CapturedFrame> {
        let st = self.state.lock().await;
        st.buffer.query(limit, since_capture_id, only_changed, 0.01)
    }

    pub async fn clear_buffer(&self) -> RecordingState {
        let mut st = self.state.lock().await;
        st.buffer.clear();
        st.last_fingerprint = None;
        Self::recording_state_from(&st)
    }

    pub async fn append_frame_for_test(&self, frame: CapturedFrame) {
        let mut st = self.state.lock().await;
        st.buffer.push(frame);
    }

    pub async fn perform_mouse_action(
        &self,
        request: MouseActionRequest,
    ) -> Result<MouseActionResult> {
        let active_region = {
            let st = self.state.lock().await;
            if !st.mouse_control_enabled {
                return Err(EagleEyeError::InputControlDisabled);
            }
            if let Some(ref reg) = st.selected_region {
                Some(reg.clone())
            } else {
                st.selected_window.as_ref().map(|win| CaptureRegion {
                    display_id: 0,
                    rect: win.bounds,
                    scale_factor: 1.0,
                })
            }
        };

        let backend = Arc::clone(&self.backend);
        tokio::task::spawn_blocking(move || {
            backend.perform_mouse_action(&request, active_region.as_ref())
        })
        .await
        .map_err(|e| EagleEyeError::InputActionFailed(e.to_string()))?
    }

    pub async fn perform_keyboard_action(
        &self,
        request: KeyboardActionRequest,
    ) -> Result<KeyboardActionResult> {
        {
            let st = self.state.lock().await;
            if !st.mouse_control_enabled {
                return Err(EagleEyeError::InputControlDisabled);
            }
        }
        let backend = Arc::clone(&self.backend);
        tokio::task::spawn_blocking(move || backend.perform_keyboard_action(&request))
            .await
            .map_err(|e| EagleEyeError::InputActionFailed(e.to_string()))?
    }

    fn recording_state_from(st: &ControllerState) -> RecordingState {
        RecordingState {
            is_recording: st.is_recording,
            fps: st.recording_fps,
            buffer_count: st.buffer.len(),
            buffer_capacity: st.buffer.capacity(),
            started_at: st.recording_started_at.clone(),
            frames_captured_in_session: st.frames_captured_in_session,
        }
    }

    fn settings_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(base).join("EagleEye").join("settings.json"))
    }

    fn load_settings() -> Option<PersistedSettings> {
        let path = Self::settings_path()?;
        let data = std::fs::read(path).ok()?;
        serde_json::from_slice(&data).ok()
    }

    fn save_state_locked(&self, st: &ControllerState) {
        if !self.persist_settings {
            return;
        }
        let Some(path) = Self::settings_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = PersistedSettings {
            selected_region: st.selected_region.clone(),
            selected_window: st.selected_window.clone(),
            mouse_control_enabled: Some(st.mouse_control_enabled),
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&payload) {
            let _ = std::fs::write(path, bytes);
        }
    }
}
