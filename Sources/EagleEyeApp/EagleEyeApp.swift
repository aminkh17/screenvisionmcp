import SwiftUI
import AppKit
import EagleEyeCore

@main
struct EagleEyeApplication: App {
    @StateObject private var controller: EagleEyeController
    private let mcpServer: LocalHTTPMCPServer
    private let overlayCoordinator = RegionOverlayCoordinator()

    init() {
        let port = EagleEyeConfig.resolvedPort()
        let ctrl = EagleEyeController(port: port)
        let handler = MCPToolHandler(controller: ctrl)
        let server = LocalHTTPMCPServer(port: port, toolHandler: handler) { running, activePort in
            Task { @MainActor in
                ctrl.setServerState(running: running, port: activePort)
            }
        }
        do {
            try server.start()
        } catch {
            fputs("EagleEye: failed to start local HTTP MCP server on port \(port): \(error)\n", stderr)
        }

        _controller = StateObject(wrappedValue: ctrl)
        self.mcpServer = server
    }

    var body: some Scene {
        MenuBarExtra {
            MenuBarView(controller: controller) {
                overlayCoordinator.beginSelection { region in
                    guard let region else { return }
                    Task { @MainActor in
                        try? controller.setRegion(region)
                    }
                }
            }
        } label: {
            Image(systemName: controller.isRecording ? "record.circle.fill" : "eye")
        }
        .menuBarExtraStyle(.window)
    }
}
