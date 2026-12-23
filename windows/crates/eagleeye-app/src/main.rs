#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
fn main() {
    use std::sync::Arc;
    use eagleeye_core::config::resolved_port;
    use eagleeye_core::win32::WindowsBackend;
    use eagleeye_core::{EagleEyeController, LocalHttpMcpServer, McpToolHandler};
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let port = resolved_port();
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime"),
    );

    let backend = Arc::new(WindowsBackend::new());
    let controller = EagleEyeController::new(backend, port);
    let handler = Arc::new(McpToolHandler::new(Arc::clone(&controller)));

    // Bind and run the localhost HTTP MCP server on the Tokio runtime.
    let server_rt = Arc::clone(&rt);
    let server_handler = Arc::clone(&handler);
    let bind_result = server_rt.block_on(async move {
        let server = LocalHttpMcpServer::new(port, server_handler);
        let listener = server.bind().await?;
        tokio::spawn(async move {
            server.serve(listener).await;
        });
        Ok::<(), std::io::Error>(())
    });

    if let Err(err) = bind_result {
        eprintln!("EagleEye: failed to bind HTTP MCP server on 127.0.0.1:{port}: {err}");
    }

    if let Err(err) = tray::run_tray_loop(controller, rt) {
        eprintln!("EagleEye tray loop exited with error: {err}");
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("eagleeye-app is the native Windows Win32 tray binary. Build and run on Windows 10/11.");
    std::process::exit(1);
}
