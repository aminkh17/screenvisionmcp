import Foundation
import EagleEyeCore

/// Stdio MCP bridge that proxies line-delimited JSON-RPC 2.0 messages to the running EagleEye.app local HTTP MCP server.
let args = CommandLine.arguments
let autoLaunch = args.contains("--launch")
let baseURLString = EagleEyeConfig.resolvedBaseURL()
guard let mcpURL = URL(string: "\(baseURLString)/mcp") else {
    fputs("EagleEye MCP Bridge: invalid URL \(baseURLString)/mcp\n", stderr)
    exit(1)
}

func isServerHealthy() -> Bool {
    guard let healthURL = URL(string: "\(baseURLString)/health") else { return false }
    var req = URLRequest(url: healthURL)
    req.timeoutInterval = 0.8
    let sem = DispatchSemaphore(value: 0)
    nonisolated(unsafe) var ok = false
    URLSession.shared.dataTask(with: req) { _, resp, _ in
        if let http = resp as? HTTPURLResponse, http.statusCode == 200 {
            ok = true
        }
        sem.signal()
    }.resume()
    _ = sem.wait(timeout: .now() + 1.0)
    return ok
}

func tryLaunchAppIfNeeded() {
    guard autoLaunch, !isServerHealthy() else { return }
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    proc.arguments = ["-b", EagleEyeConfig.appBundleIdentifier]
    try? proc.run()
    proc.waitUntilExit()

    for _ in 0..<20 {
        if isServerHealthy() { return }
        Thread.sleep(forTimeInterval: 0.25)
    }
}

func forwardJSONRPC(_ lineData: Data) -> Data? {
    var req = URLRequest(url: mcpURL)
    req.httpMethod = "POST"
    req.httpBody = lineData
    req.setValue("application/json", forHTTPHeaderField: "Content-Type")
    req.setValue("application/json", forHTTPHeaderField: "Accept")
    req.timeoutInterval = 30.0

    let sem = DispatchSemaphore(value: 0)
    nonisolated(unsafe) var responseData: Data?
    nonisolated(unsafe) var statusCode: Int = 0
    nonisolated(unsafe) var reqError: Error?

    URLSession.shared.dataTask(with: req) { data, resp, error in
        responseData = data
        reqError = error
        if let http = resp as? HTTPURLResponse {
            statusCode = http.statusCode
        }
        sem.signal()
    }.resume()

    sem.wait()

    if let reqError {
        let reqObj = try? JSONDecoder().decode(JSONRPCRequest.self, from: lineData)
        if reqObj?.isNotification == true {
            return nil
        }
        let msg = "Cannot connect to EagleEye app at \(mcpURL.absoluteString). Launch EagleEye.app first (or pass --launch). Underlying error: \(reqError.localizedDescription)"
        let errResp = JSONRPCResponse(id: reqObj?.id ?? .null, error: JSONRPCError(code: -32000, message: msg))
        return try? JSONEncoder().encode(errResp)
    }

    if statusCode == 202 {
        return nil
    }

    if let responseData, !responseData.isEmpty {
        return responseData
    }
    return nil
}

tryLaunchAppIfNeeded()

let stdout = FileHandle.standardOutput
while let line = readLine(strippingNewline: true) {
    let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty { continue }
    guard let lineData = trimmed.data(using: .utf8) else { continue }

    if let resp = forwardJSONRPC(lineData), !resp.isEmpty {
        var out = resp
        out.append(0x0A) // newline
        stdout.write(out)
    }
}
