pub mod backend;
pub mod buffer;
pub mod config;
pub mod controller;
pub mod coords;
pub mod error;
pub mod guide;
pub mod http_server;
pub mod mcp;
pub mod models;

#[cfg(windows)]
pub mod win32;

pub use backend::{PlatformBackend, RawCapturedImage, WindowCaptureOutput};
pub use buffer::{compute_change_ratio, compute_fingerprint_rgba, FrameRingBuffer};
pub use controller::EagleEyeController;
pub use error::{EagleEyeError, Result};
pub use http_server::LocalHttpMcpServer;
pub use mcp::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, McpToolHandler};
pub use models::*;
