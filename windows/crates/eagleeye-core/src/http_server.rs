use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::config::{DEFAULT_HOST, SERVER_NAME, SERVER_VERSION};
use crate::mcp::McpToolHandler;

const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// Localhost-only HTTP/1.1 MCP server (`POST /mcp`, `GET /health`, `OPTIONS /mcp`).
pub struct LocalHttpMcpServer {
    port: u16,
    handler: Arc<McpToolHandler>,
}

impl LocalHttpMcpServer {
    pub fn new(port: u16, handler: Arc<McpToolHandler>) -> Self {
        Self { port, handler }
    }

    pub async fn bind(&self) -> std::io::Result<TcpListener> {
        let addr: SocketAddr = format!("{}:{}", DEFAULT_HOST, self.port)
            .parse()
            .expect("valid loopback socket addr");
        TcpListener::bind(addr).await
    }

    pub async fn serve(self, listener: TcpListener) {
        let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(self.port);
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let handler = Arc::clone(&self.handler);
            tokio::spawn(async move {
                handle_connection(stream, handler, actual_port).await;
            });
        }
    }
}

async fn handle_connection(mut stream: TcpStream, handler: Arc<McpToolHandler>, port: u16) {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];

    let parsed = loop {
        if let Some(req) = try_parse_http_request(&buffer) {
            break req;
        }
        if buffer.len() > MAX_REQUEST_BYTES {
            let resp = http_response(
                413,
                "Payload Too Large",
                "application/json",
                br#"{"error":"Request too large"}"#,
                &[],
            );
            let _ = stream.write_all(&resp).await;
            return;
        }
        match stream.read(&mut chunk).await {
            Ok(0) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(_) => return,
        }
    };

    let response = route_request(&parsed, &handler, port).await;
    let _ = stream.write_all(&response).await;
    let _ = stream.shutdown().await;
}

async fn route_request(req: &ParsedHttpRequest, handler: &McpToolHandler, port: u16) -> Vec<u8> {
    let path = req.path.split('?').next().unwrap_or(&req.path);
    let cors = cors_headers(req.headers.get("origin").map(|s| s.as_str()));

    if req.method == "OPTIONS" {
        return http_response(204, "No Content", "text/plain", b"", &cors);
    }

    if req.method == "GET" && (path == "/health" || path == "/") {
        let body = format!(
            r#"{{"status":"ok","service":"{}","version":"{}","platform":"windows","mcp_endpoint":"http://{}:{}/mcp"}}"#,
            SERVER_NAME, SERVER_VERSION, DEFAULT_HOST, port
        );
        return http_response(200, "OK", "application/json", body.as_bytes(), &cors);
    }

    if req.method == "POST" && path == "/mcp" {
        return match handler.handle_raw_json(&req.body).await {
            Some(bytes) => http_response(200, "OK", "application/json", &bytes, &cors),
            None => http_response(202, "Accepted", "text/plain", b"", &cors),
        };
    }

    http_response(
        404,
        "Not Found",
        "application/json",
        br#"{"error":"Not Found. Use POST /mcp or GET /health."}"#,
        &cors,
    )
}

fn cors_headers(origin: Option<&str>) -> Vec<(&'static str, String)> {
    if let Some(orig) = origin {
        if orig.starts_with("http://127.0.0.1") || orig.starts_with("http://localhost") {
            return vec![
                ("Access-Control-Allow-Origin", orig.to_string()),
                (
                    "Access-Control-Allow-Methods",
                    "GET, POST, OPTIONS".to_string(),
                ),
                (
                    "Access-Control-Allow-Headers",
                    "Content-Type, Accept, Mcp-Session-Id".to_string(),
                ),
            ];
        }
    }
    Vec::new()
}

fn http_response(
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, String)],
) -> Vec<u8> {
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    let mut out = header.into_bytes();
    out.extend_from_slice(body);
    out
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn try_parse_http_request(data: &[u8]) -> Option<ParsedHttpRequest> {
    let header_end = find_subslice(data, b"\r\n\r\n")?;
    let header_str = std::str::from_utf8(&data[..header_end]).ok()?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let remaining = &data[header_end + 4..];

    if headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        let decoded = try_decode_chunked(remaining)?;
        return Some(ParsedHttpRequest {
            method,
            path,
            headers,
            body: decoded,
        });
    }

    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if remaining.len() < content_length {
        return None;
    }

    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body: remaining[..content_length].to_vec(),
    })
}

fn try_decode_chunked(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut idx = 0usize;

    loop {
        let rel_end = find_subslice(&data[idx..], b"\r\n")?;
        let size_line = std::str::from_utf8(&data[idx..idx + rel_end]).ok()?;
        let size_hex = size_line.split(';').next()?.trim();
        let size = usize::from_str_radix(size_hex, 16).ok()?;
        idx += rel_end + 2;

        if size == 0 {
            if data.len() < idx + 2 {
                return None;
            }
            return Some(out);
        }

        if data.len() < idx + size + 2 {
            return None;
        }
        out.extend_from_slice(&data[idx..idx + size]);
        idx += size + 2;
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}
