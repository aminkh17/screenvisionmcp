import Foundation
import Network

/// Lightweight localhost-only HTTP/1.1 server for Streamable HTTP MCP (`/mcp`) and health checks (`/health`).
public final class LocalHTTPMCPServer: @unchecked Sendable {
    public let port: UInt16
    private let toolHandler: MCPToolHandler
    private let queue = DispatchQueue(label: "com.eagleeye.http-server", qos: .userInitiated)
    private var listener: NWListener?
    private var onStateChange: (@Sendable (Bool, UInt16) -> Void)?

    public init(
        port: UInt16 = EagleEyeConfig.resolvedPort(),
        toolHandler: MCPToolHandler,
        onStateChange: (@Sendable (Bool, UInt16) -> Void)? = nil
    ) {
        self.port = port
        self.toolHandler = toolHandler
        self.onStateChange = onStateChange
    }

    public func start() throws {
        guard let nwPort = NWEndpoint.Port(rawValue: port) else {
            throw EagleEyeError.invalidArgument("Invalid port \(port)")
        }

        let params = NWParameters.tcp
        params.allowLocalEndpointReuse = true
        params.requiredLocalEndpoint = NWEndpoint.hostPort(host: .ipv4(.loopback), port: nwPort)

        let listener = try NWListener(using: params)
        self.listener = listener

        listener.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                self.onStateChange?(true, self.port)
            case .failed, .cancelled:
                self.onStateChange?(false, self.port)
            default:
                break
            }
        }

        listener.newConnectionHandler = { [weak self] connection in
            self?.handleConnection(connection)
        }

        listener.start(queue: queue)
    }

    public func stop() {
        listener?.cancel()
        listener = nil
        onStateChange?(false, port)
    }

    private func handleConnection(_ connection: NWConnection) {
        connection.start(queue: queue)
        receiveHTTPRequest(on: connection, buffer: Data())
    }

    private func receiveHTTPRequest(on connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { [weak self] content, _, isComplete, error in
            guard let self else {
                connection.cancel()
                return
            }

            if error != nil {
                connection.cancel()
                return
            }

            var accumulated = buffer
            if let content, !content.isEmpty {
                accumulated.append(content)
            }

            if let parsed = Self.tryParseHTTPRequest(from: accumulated) {
                Task {
                    let responseData = await self.route(request: parsed)
                    self.sendAndClose(responseData, on: connection)
                }
                return
            }

            if isComplete {
                connection.cancel()
                return
            }

            // Guard against unbounded request bodies (16 MB cap).
            if accumulated.count > 16 * 1024 * 1024 {
                let tooLarge = Self.httpResponse(status: 413, reason: "Payload Too Large", contentType: "application/json", body: Data(#"{"error":"Request too large"}"#.utf8))
                self.sendAndClose(tooLarge, on: connection)
                return
            }

            self.receiveHTTPRequest(on: connection, buffer: accumulated)
        }
    }

    private func route(request: ParsedHTTPRequest) async -> Data {
        let path = request.path.split(separator: "?").first.map(String.init) ?? request.path

        if request.method == "OPTIONS" {
            return Self.httpResponse(
                status: 204,
                reason: "No Content",
                contentType: "text/plain",
                body: Data(),
                extraHeaders: Self.corsHeaders(origin: request.headers["origin"])
            )
        }

        if request.method == "GET" && (path == "/health" || path == "/") {
            let body = Data("""
            {"status":"ok","service":"\(EagleEyeConfig.serverName)","version":"\(EagleEyeConfig.serverVersion)","mcp_endpoint":"http://\(EagleEyeConfig.defaultHost):\(port)/mcp"}
            """.utf8)
            return Self.httpResponse(
                status: 200,
                reason: "OK",
                contentType: "application/json",
                body: body,
                extraHeaders: Self.corsHeaders(origin: request.headers["origin"])
            )
        }

        if request.method == "POST" && path == "/mcp" {
            let responseBody = await toolHandler.handleRawJSON(request.body)
            if let responseBody {
                return Self.httpResponse(
                    status: 200,
                    reason: "OK",
                    contentType: "application/json",
                    body: responseBody,
                    extraHeaders: Self.corsHeaders(origin: request.headers["origin"])
                )
            } else {
                // Notification accepted with no JSON-RPC body.
                return Self.httpResponse(
                    status: 202,
                    reason: "Accepted",
                    contentType: "text/plain",
                    body: Data(),
                    extraHeaders: Self.corsHeaders(origin: request.headers["origin"])
                )
            }
        }

        let notFound = Data(#"{"error":"Not Found. Use POST /mcp or GET /health."}"#.utf8)
        return Self.httpResponse(
            status: 404,
            reason: "Not Found",
            contentType: "application/json",
            body: notFound,
            extraHeaders: Self.corsHeaders(origin: request.headers["origin"])
        )
    }

    private func sendAndClose(_ data: Data, on connection: NWConnection) {
        connection.send(content: data, completion: .contentProcessed { _ in
            connection.cancel()
        })
    }

    private static func corsHeaders(origin: String?) -> [(String, String)] {
        guard let origin else { return [] }
        if origin.hasPrefix("http://127.0.0.1") || origin.hasPrefix("http://localhost") {
            return [
                ("Access-Control-Allow-Origin", origin),
                ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
                ("Access-Control-Allow-Headers", "Content-Type, Accept, Mcp-Session-Id")
            ]
        }
        return []
    }

    private static func httpResponse(
        status: Int,
        reason: String,
        contentType: String,
        body: Data,
        extraHeaders: [(String, String)] = []
    ) -> Data {
        var header = "HTTP/1.1 \(status) \(reason)\r\n"
        header += "Content-Type: \(contentType)\r\n"
        header += "Content-Length: \(body.count)\r\n"
        header += "Connection: close\r\n"
        for (k, v) in extraHeaders {
            header += "\(k): \(v)\r\n"
        }
        header += "\r\n"
        var data = Data(header.utf8)
        data.append(body)
        return data
    }

    private struct ParsedHTTPRequest {
        var method: String
        var path: String
        var headers: [String: String]
        var body: Data
    }

    private static func tryParseHTTPRequest(from data: Data) -> ParsedHTTPRequest? {
        let separator = Data([13, 10, 13, 10]) // \r\n\r\n
        guard let headerEndRange = data.range(of: separator) else {
            return nil
        }

        let headerData = data[..<headerEndRange.lowerBound]
        guard let headerText = String(data: headerData, encoding: .utf8) else {
            return nil
        }

        let lines = headerText.components(separatedBy: "\r\n")
        guard let requestLine = lines.first else { return nil }
        let parts = requestLine.split(separator: " ")
        guard parts.count >= 2 else { return nil }

        let method = String(parts[0]).uppercased()
        let path = String(parts[1])

        var headers: [String: String] = [:]
        for line in lines.dropFirst() {
            if let colon = line.firstIndex(of: ":") {
                let key = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
                let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                headers[key] = value
            }
        }

        let bodyStart = headerEndRange.upperBound
        let remaining = data[bodyStart...]

        if let transferEncoding = headers["transfer-encoding"]?.lowercased(),
           transferEncoding.contains("chunked") {
            guard let decoded = tryDecodeChunked(Data(remaining)) else {
                return nil
            }
            return ParsedHTTPRequest(method: method, path: path, headers: headers, body: decoded)
        }

        let contentLength = headers["content-length"].flatMap { Int($0) } ?? 0
        guard remaining.count >= contentLength else {
            return nil
        }

        let body = Data(remaining.prefix(contentLength))
        return ParsedHTTPRequest(method: method, path: path, headers: headers, body: body)
    }

    private static func tryDecodeChunked(_ data: Data) -> Data? {
        var result = Data()
        var index = data.startIndex
        let crlf = Data([13, 10])

        while true {
            guard let lineEnd = data.range(of: crlf, in: index..<data.endIndex) else {
                return nil
            }
            let sizeText = String(data: data[index..<lineEnd.lowerBound], encoding: .utf8)?
                .trimmingCharacters(in: .whitespaces) ?? ""
            guard let size = Int(sizeText.split(separator: ";").first ?? "", radix: 16) else {
                return nil
            }
            index = lineEnd.upperBound
            if size == 0 {
                // Ensure trailing \r\n exists.
                guard data.distance(from: index, to: data.endIndex) >= 2 else {
                    return nil
                }
                return result
            }
            guard data.distance(from: index, to: data.endIndex) >= size + 2 else {
                return nil
            }
            result.append(data[index..<(index + size)])
            index = data.index(index, offsetBy: size + 2)
        }
    }
}
