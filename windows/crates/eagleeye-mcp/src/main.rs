use std::io::{self, BufRead, Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::thread;
use std::time::Duration;

use eagleeye_core::config::resolved_base_url;
use serde_json::{json, Value};

/// Lightweight stdio MCP bridge that proxies line-delimited JSON-RPC 2.0 messages
/// to the running local EagleEye HTTP MCP server (`http://127.0.0.1:47821/mcp`).
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let auto_launch = args.iter().any(|a| a == "--launch");
    let base_url = resolved_base_url();

    let Some((host, port, prefix)) = parse_http_url(&base_url) else {
        eprintln!("EagleEye MCP Bridge: invalid EAGLEEYE_URL '{base_url}'");
        std::process::exit(1);
    };

    if auto_launch && !is_server_healthy(&host, port, &prefix) {
        try_launch_sibling_app();
        for _ in 0..24 {
            if is_server_healthy(&host, port, &prefix) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mcp_path = format!("{prefix}/mcp");
        match http_post_json(&host, port, &mcp_path, trimmed.as_bytes()) {
            Ok((202, _)) => {
                // Notification accepted; emit nothing on stdout.
            }
            Ok((_, body)) if !body.is_empty() => {
                let _ = stdout.write_all(&body);
                let _ = stdout.write_all(b"\n");
                let _ = stdout.flush();
            }
            Ok(_) => {}
            Err(err) => {
                let parsed: Option<Value> = serde_json::from_str(trimmed).ok();
                let is_notification = parsed
                    .as_ref()
                    .and_then(|v| v.get("id"))
                    .is_none();
                if is_notification {
                    continue;
                }
                let id = parsed
                    .and_then(|v| v.get("id").cloned())
                    .unwrap_or(Value::Null);
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {
                        "code": -32000,
                        "message": format!(
                            "Cannot connect to EagleEye at {base_url}/mcp. Launch eagleeye.exe first (or pass --launch). Underlying error: {err}"
                        )
                    }
                });
                if let Ok(bytes) = serde_json::to_vec(&err_resp) {
                    let _ = stdout.write_all(&bytes);
                    let _ = stdout.write_all(b"\n");
                    let _ = stdout.flush();
                }
            }
        }
    }
}

fn try_launch_sibling_app() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let app_name = if cfg!(windows) {
        "eagleeye.exe"
    } else {
        "eagleeye"
    };
    let candidate = dir.join(app_name);
    if candidate.exists() {
        let _ = Command::new(candidate).spawn();
    }
}

fn is_server_healthy(host: &str, port: u16, prefix: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect((host, port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let req = format!(
        "GET {prefix}/health HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    match stream.read(&mut buf) {
        Ok(n) if n > 0 => std::str::from_utf8(&buf[..n])
            .map(|s| s.contains("200"))
            .unwrap_or(false),
        _ => false,
    }
}

fn http_post_json(host: &str, port: u16, path: &str, body: &[u8]) -> io::Result<(u16, Vec<u8>)> {
    let mut stream = TcpStream::connect((host, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;

    let header = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;

    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Malformed HTTP response"))?;

    let header_text = std::str::from_utf8(&raw[..sep])
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Non-UTF8 HTTP headers"))?;
    let status: u16 = header_text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);

    Ok((status, raw[sep + 4..].to_vec()))
}

fn parse_http_url(url: &str) -> Option<(String, u16, String)> {
    let stripped = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let (host_port, rest) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], stripped[idx..].trim_end_matches('/')),
        None => (stripped, ""),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().ok()?),
        None => (host_port.to_string(), 80),
    };
    Some((host, port, rest.to_string()))
}
