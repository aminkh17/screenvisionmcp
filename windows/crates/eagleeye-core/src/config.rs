use chrono::{SecondsFormat, Utc};

pub const DEFAULT_PORT: u16 = 47821;
pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_BUFFER_CAPACITY: usize = 60;
pub const DEFAULT_RECORDING_FPS: f64 = 1.0;
pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-03-26", "2024-11-05"];
pub const SERVER_NAME: &str = "eagleeye";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn resolved_port() -> u16 {
    if let Ok(raw) = std::env::var("EAGLEEYE_PORT") {
        if let Ok(parsed) = raw.parse::<u16>() {
            if parsed > 0 {
                return parsed;
            }
        }
    }
    DEFAULT_PORT
}

pub fn resolved_base_url() -> String {
    if let Ok(raw) = std::env::var("EAGLEEYE_URL") {
        let trimmed = raw.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    format!("http://{}:{}", DEFAULT_HOST, resolved_port())
}

pub fn iso8601_now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
