import SwiftUI
import AppKit
import EagleEyeCore

struct MenuBarView: View {
    @ObservedObject var controller: EagleEyeController
    let onSelectRegion: () -> Void
    @State private var copiedConfig = false
    @State private var showWindowPicker = false
    @State private var isLoadingWindows = false
    @State private var onScreenOnly = false
    @State private var targetFPS: Double = EagleEyeConfig.defaultRecordingFPS

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            headerSection
            Divider()
            permissionSection
            Divider()
            regionSection
            Divider()
            recordingSection
            if let lastOCR = controller.lastCaptureMetadata?.ocr?.text, !lastOCR.isEmpty {
                Divider()
                lastOCRSection(text: lastOCR)
            }
            if let error = controller.lastErrorMessage {
                Divider()
                Text(error)
                    .font(.caption2)
                    .foregroundStyle(.red)
                    .lineLimit(3)
            }
            Divider()
            mcpConfigSection
            Divider()
            HStack {
                Button("Refresh") {
                    _ = controller.refreshPermission()
                }
                .buttonStyle(.borderless)
                .font(.caption)
                Spacer()
                Button("Quit EagleEye") {
                    NSApp.terminate(nil)
                }
                .buttonStyle(.borderless)
                .font(.caption)
            }
        }
        .padding(14)
        .frame(width: 320)
        .onAppear {
            _ = controller.refreshPermission()
        }
    }

    private var headerSection: some View {
        HStack(spacing: 10) {
            if let appIcon = NSApp.applicationIconImage, !controller.isRecording {
                Image(nsImage: appIcon)
                    .resizable()
                    .interpolation(.high)
                    .frame(width: 28, height: 28)
            } else {
                Image(systemName: controller.isRecording ? "record.circle.fill" : "eye.fill")
                    .foregroundStyle(controller.isRecording ? .red : .accentColor)
                    .font(.title3)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text("EagleEye MCP")
                    .font(.headline)
                HStack(spacing: 5) {
                    Circle()
                        .fill(controller.serverRunning ? Color.green : Color.orange)
                        .frame(width: 7, height: 7)
                    Text(controller.serverRunning ? controller.httpEndpoint : "Starting server…")
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
            }
            Spacer()
        }
    }

    private var permissionSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(
                    controller.hasPermission ? "Screen Recording Allowed" : "Screen Recording Required",
                    systemImage: controller.hasPermission ? "checkmark.shield.fill" : "exclamationmark.shield.fill"
                )
                .font(.caption)
                .foregroundStyle(controller.hasPermission ? .green : .orange)
                Spacer()
                if !controller.hasPermission {
                    Button("Grant…") {
                        controller.requestPermission()
                    }
                    .controlSize(.small)
                }
            }
            HStack {
                Label(
                    controller.hasAccessibilityPermission ? "Accessibility Allowed" : "Accessibility Required",
                    systemImage: controller.hasAccessibilityPermission ? "cursorarrow.click.2" : "hand.raised.fill"
                )
                .font(.caption)
                .foregroundStyle(controller.hasAccessibilityPermission ? .green : .orange)
                Spacer()
                if !controller.hasAccessibilityPermission {
                    Button("Grant…") {
                        controller.requestAccessibilityPermission()
                    }
                    .controlSize(.small)
                }
            }
            Toggle("Allow Mouse & Keyboard Control", isOn: $controller.mouseControlEnabled)
                .font(.caption)
                .toggleStyle(.switch)
                .controlSize(.small)
        }
    }

    private var regionSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Capture Target")
                    .font(.caption.weight(.semibold))
                Spacer()
                if let win = controller.selectedWindow {
                    Label("Window", systemImage: "macwindow")
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(.blue)
                        .help(win.displayName)
                } else if let region = controller.selectedRegion {
                    Text("\(Int(region.rect.width))×\(Int(region.rect.height)) @ (\(Int(region.rect.x)), \(Int(region.rect.y)))")
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                } else {
                    Text("Not selected")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
            }
            if let win = controller.selectedWindow {
                Text("\(win.displayName)  (\(Int(win.bounds.width))×\(Int(win.bounds.height)))")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text("Captures even when covered by other windows.")
                    .font(.caption2)
                    .foregroundStyle(.green)
            }
            HStack(spacing: 6) {
                Button("Select Region…") {
                    showWindowPicker = false
                    onSelectRegion()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                Button(showWindowPicker ? "Hide Windows" : "Select Window…") {
                    showWindowPicker.toggle()
                    if showWindowPicker {
                        reloadWindows()
                    }
                }
                .controlSize(.small)
                .disabled(!controller.hasPermission)
            }
            if controller.hasTarget {
                HStack(spacing: 6) {
                    Button("Capture Now") {
                        Task {
                            try? await controller.captureOnce()
                        }
                    }
                    .controlSize(.small)

                    Button("Clear") {
                        controller.clearRegion()
                    }
                    .controlSize(.small)
                }
            }
            if showWindowPicker {
                windowPickerList
            }
        }
    }

    private var windowPickerList: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text("Open Windows (\(controller.availableWindows.count))")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                Toggle("Visible only", isOn: $onScreenOnly)
                    .font(.system(size: 10))
                    .toggleStyle(.checkbox)
                    .controlSize(.mini)
                    .onChange(of: onScreenOnly) { _, _ in
                        reloadWindows()
                    }
                Button("Refresh") {
                    reloadWindows()
                }
                .buttonStyle(.borderless)
                .font(.caption2)
            }
            if isLoadingWindows {
                HStack(spacing: 6) {
                    ProgressView()
                        .controlSize(.small)
                    Text("Loading windows…")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 6)
            } else if controller.availableWindows.isEmpty {
                Text("No titled windows found.")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 4)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(controller.availableWindows) { win in
                            Button {
                                controller.setWindow(win)
                                showWindowPicker = false
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(win.displayName)
                                            .font(.caption2.weight(controller.selectedWindow?.windowID == win.windowID ? .semibold : .regular))
                                            .lineLimit(1)
                                            .truncationMode(.tail)
                                        Text("ID \(win.windowID) • \(Int(win.bounds.width))×\(Int(win.bounds.height))\(win.isOnScreen ? "" : " • off-screen")")
                                            .font(.system(size: 10).monospaced())
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    if controller.selectedWindow?.windowID == win.windowID {
                                        Image(systemName: "checkmark")
                                            .font(.caption2)
                                            .foregroundStyle(.blue)
                                    }
                                }
                                .padding(.horizontal, 6)
                                .padding(.vertical, 4)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(
                                    controller.selectedWindow?.windowID == win.windowID
                                        ? Color.accentColor.opacity(0.15)
                                        : Color.secondary.opacity(0.06)
                                )
                                .clipShape(RoundedRectangle(cornerRadius: 5))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .frame(maxHeight: 200)
            }
        }
        .padding(6)
        .background(Color.secondary.opacity(0.06))
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }

    private func reloadWindows() {
        isLoadingWindows = true
        let filterOnScreen = onScreenOnly
        Task {
            await controller.refreshWindows(onScreenOnly: filterOnScreen)
            isLoadingWindows = false
        }
    }

    private var recordingSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Rolling Buffer")
                    .font(.caption.weight(.semibold))
                Spacer()
                Text("\(controller.bufferCount) / \(controller.bufferCapacity) frames")
                    .font(.caption2.monospaced())
                    .foregroundStyle(.secondary)
            }
            HStack(spacing: 8) {
                if controller.isRecording {
                    Button("Stop Recording") {
                        Task {
                            _ = await controller.stopRecording()
                        }
                    }
                    .buttonStyle(.bordered)
                    .tint(.red)
                    .controlSize(.small)
                } else {
                    Button("Start Recording") {
                        Task {
                            do {
                                _ = try await controller.startRecording(fps: targetFPS)
                            } catch {
                                // Handled via controller state / user feedback.
                            }
                        }
                    }
                    .controlSize(.small)
                    .disabled(!controller.hasTarget || !controller.hasPermission)
                }

                Stepper(value: $targetFPS, in: 0.2...5.0, step: 0.2) {
                    Text("\(String(format: "%.1f", targetFPS)) fps")
                        .font(.caption2.monospaced())
                }
                .controlSize(.small)
                .disabled(controller.isRecording)

                Spacer()

                Button("Clear") {
                    Task { await controller.clearBuffer() }
                }
                .controlSize(.small)
                .disabled(controller.bufferCount == 0)
            }
        }
    }

    private func lastOCRSection(text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Latest OCR Metadata")
                .font(.caption.weight(.semibold))
            Text(text)
                .font(.caption2.monospaced())
                .foregroundStyle(.secondary)
                .lineLimit(4)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
                .background(Color.secondary.opacity(0.08))
                .clipShape(RoundedRectangle(cornerRadius: 6))
        }
    }

    private var mcpConfigSection: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("Connect AI Agents")
                    .font(.caption.weight(.semibold))
                Text("HTTP & stdio MCP ready")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button(copiedConfig ? "Copied!" : "Copy Config") {
                copyMCPConfig()
                copiedConfig = true
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                    copiedConfig = false
                }
            }
            .controlSize(.small)
        }
    }

    private func copyMCPConfig() {
        let config = """
        {
          "mcpServers": {
            "eagleeye": {
              "url": "\(controller.httpEndpoint)"
            }
          }
        }
        """
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(config, forType: .string)
    }
}
