import Foundation
import CoreGraphics

public enum KeyboardActionType: String, Codable, Sendable, CaseIterable {
    case type
    case key
    case hotkey
    case keyDown = "key_down"
    case keyUp = "key_up"
}

public struct KeyboardActionRequest: Sendable {
    public var action: KeyboardActionType
    public var text: String?
    public var key: String?
    public var modifiers: [MouseModifier]
    public var delayMs: Int
    public var repeatCount: Int

    public init(
        action: KeyboardActionType,
        text: String? = nil,
        key: String? = nil,
        modifiers: [MouseModifier] = [],
        delayMs: Int = 0,
        repeatCount: Int = 1
    ) {
        self.action = action
        self.text = text
        self.key = key
        self.modifiers = modifiers
        self.delayMs = delayMs
        self.repeatCount = repeatCount
    }
}

public struct KeyboardActionResult: Codable, Equatable, Sendable {
    public var success: Bool
    public var action: String
    public var key: String?
    public var textLength: Int?
    public var modifiers: [String]
    public var repeatCount: Int?
    public var timestamp: String

    enum CodingKeys: String, CodingKey {
        case success
        case action
        case key
        case textLength = "text_length"
        case modifiers
        case repeatCount = "repeat_count"
        case timestamp
    }
}

public final class KeyboardControlService: Sendable {
    public init() {}

    /// Parses a key name or hotkey combination like "cmd+shift+p" into (keyCode, extraModifiers, canonicalKey).
    public static func parseHotkey(
        _ rawKey: String,
        explicitModifiers: [MouseModifier] = []
    ) throws -> (keyCode: CGKeyCode, modifiers: [MouseModifier], canonicalKey: String) {
        let trimmed = rawKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw EagleEyeError.invalidArgument("key cannot be empty.")
        }

        // Preserve literal "+" if that's the entire key string.
        let parts: [String]
        if trimmed == "+" {
            parts = ["+"]
        } else {
            parts = trimmed.split(separator: "+").map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
        }

        guard let keyPart = parts.last, !keyPart.isEmpty else {
            throw EagleEyeError.invalidArgument("Invalid key expression '\(rawKey)'.")
        }

        var mods = explicitModifiers
        for modToken in parts.dropLast() {
            guard let mod = parseModifier(modToken) else {
                throw EagleEyeError.invalidArgument("Unknown modifier '\(modToken)'. Use command/cmd, shift, option/alt, or control/ctrl.")
            }
            if !mods.contains(mod) {
                mods.append(mod)
            }
        }

        guard let code = keyCode(for: keyPart) else {
            throw EagleEyeError.invalidArgument("Unsupported key '\(keyPart)'.")
        }
        return (code, mods, keyPart)
    }

    public static func parseModifier(_ raw: String) -> MouseModifier? {
        switch raw.trimmingCharacters(in: .whitespaces).lowercased() {
        case "command", "cmd", "meta", "super": return .command
        case "shift": return .shift
        case "option", "opt", "alt": return .option
        case "control", "ctrl": return .control
        default: return nil
        }
    }

    public static func keyCode(for name: String) -> CGKeyCode? {
        switch name.lowercased() {
        // Letters (US ANSI layout)
        case "a": return 0
        case "s": return 1
        case "d": return 2
        case "f": return 3
        case "h": return 4
        case "g": return 5
        case "z": return 6
        case "x": return 7
        case "c": return 8
        case "v": return 9
        case "b": return 11
        case "q": return 12
        case "w": return 13
        case "e": return 14
        case "r": return 15
        case "y": return 16
        case "t": return 17
        case "o": return 31
        case "u": return 32
        case "i": return 34
        case "p": return 35
        case "l": return 37
        case "j": return 38
        case "k": return 40
        case "n": return 45
        case "m": return 46

        // Digits & common punctuation
        case "1": return 18
        case "2": return 19
        case "3": return 20
        case "4": return 21
        case "6": return 22
        case "5": return 23
        case "=", "equal", "plus": return 24
        case "9": return 25
        case "7": return 26
        case "-", "minus": return 27
        case "8": return 28
        case "0": return 29
        case "]", "rightbracket": return 30
        case "[", "leftbracket": return 33
        case "'", "quote": return 39
        case ";", "semicolon": return 41
        case "\\", "backslash": return 42
        case ",", "comma": return 43
        case "/", "slash": return 44
        case ".", "period": return 47
        case "`", "grave": return 50
        case "+": return 24

        // Editing & navigation
        case "return", "enter": return 36
        case "tab": return 48
        case "space", " ": return 49
        case "delete", "backspace": return 51
        case "escape", "esc": return 53
        case "forward_delete", "forwarddelete", "del": return 117
        case "home": return 115
        case "end": return 119
        case "page_up", "pageup", "pgup": return 116
        case "page_down", "pagedown", "pgdn": return 121
        case "left", "arrow_left": return 123
        case "right", "arrow_right": return 124
        case "down", "arrow_down": return 125
        case "up", "arrow_up": return 126

        // Function keys
        case "f1": return 122
        case "f2": return 120
        case "f3": return 99
        case "f4": return 118
        case "f5": return 96
        case "f6": return 97
        case "f7": return 98
        case "f8": return 100
        case "f9": return 101
        case "f10": return 109
        case "f11": return 103
        case "f12": return 111

        default: return nil
        }
    }

    public func perform(request: KeyboardActionRequest) async throws -> KeyboardActionResult {
        guard ScreenPermissionManager.hasAccessibilityPermission() else {
            throw EagleEyeError.accessibilityPermissionDenied
        }

        let source = CGEventSource(stateID: .hidSystemState)
        let delayNanos = UInt64(max(0, min(500, request.delayMs))) * 1_000_000

        switch request.action {
        case .type:
            guard let text = request.text, !text.isEmpty else {
                throw EagleEyeError.invalidArgument("text is required and must be non-empty for action 'type'.")
            }
            for ch in text {
                let utf16 = Array(String(ch).utf16)
                guard let down = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: true),
                      let up = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: false) else {
                    throw EagleEyeError.mouseActionFailed("Could not create CGEvent keyboard event.")
                }
                down.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: utf16)
                up.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: utf16)
                down.post(tap: .cghidEventTap)
                up.post(tap: .cghidEventTap)
                if delayNanos > 0 {
                    try? await Task.sleep(nanoseconds: delayNanos)
                }
            }
            return KeyboardActionResult(
                success: true,
                action: request.action.rawValue,
                key: nil,
                textLength: text.count,
                modifiers: [],
                repeatCount: nil,
                timestamp: iso8601Now()
            )

        case .key, .hotkey:
            guard let rawKey = request.key else {
                throw EagleEyeError.invalidArgument("key is required for action '\(request.action.rawValue)'.")
            }
            let parsed = try Self.parseHotkey(rawKey, explicitModifiers: request.modifiers)
            let flags = parsed.modifiers.reduce(CGEventFlags()) { acc, mod in acc.union(mod.flag) }
            let count = max(1, min(50, request.repeatCount))

            for i in 0..<count {
                try postKeyEvent(keyCode: parsed.keyCode, keyDown: true, flags: flags, source: source)
                try postKeyEvent(keyCode: parsed.keyCode, keyDown: false, flags: flags, source: source)
                if delayNanos > 0 && i < count - 1 {
                    try? await Task.sleep(nanoseconds: delayNanos)
                }
            }
            return KeyboardActionResult(
                success: true,
                action: request.action.rawValue,
                key: parsed.canonicalKey,
                textLength: nil,
                modifiers: parsed.modifiers.map(\.rawValue),
                repeatCount: count,
                timestamp: iso8601Now()
            )

        case .keyDown:
            guard let rawKey = request.key else {
                throw EagleEyeError.invalidArgument("key is required for action 'key_down'.")
            }
            let parsed = try Self.parseHotkey(rawKey, explicitModifiers: request.modifiers)
            let flags = parsed.modifiers.reduce(CGEventFlags()) { acc, mod in acc.union(mod.flag) }
            try postKeyEvent(keyCode: parsed.keyCode, keyDown: true, flags: flags, source: source)
            return KeyboardActionResult(
                success: true,
                action: request.action.rawValue,
                key: parsed.canonicalKey,
                textLength: nil,
                modifiers: parsed.modifiers.map(\.rawValue),
                repeatCount: nil,
                timestamp: iso8601Now()
            )

        case .keyUp:
            guard let rawKey = request.key else {
                throw EagleEyeError.invalidArgument("key is required for action 'key_up'.")
            }
            let parsed = try Self.parseHotkey(rawKey, explicitModifiers: request.modifiers)
            let flags = parsed.modifiers.reduce(CGEventFlags()) { acc, mod in acc.union(mod.flag) }
            try postKeyEvent(keyCode: parsed.keyCode, keyDown: false, flags: flags, source: source)
            return KeyboardActionResult(
                success: true,
                action: request.action.rawValue,
                key: parsed.canonicalKey,
                textLength: nil,
                modifiers: parsed.modifiers.map(\.rawValue),
                repeatCount: nil,
                timestamp: iso8601Now()
            )
        }
    }

    private func postKeyEvent(
        keyCode: CGKeyCode,
        keyDown: Bool,
        flags: CGEventFlags,
        source: CGEventSource?
    ) throws {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: keyDown) else {
            throw EagleEyeError.mouseActionFailed("Could not create CGEvent for keyCode \(keyCode).")
        }
        if !flags.isEmpty {
            event.flags = flags
        }
        event.post(tap: .cghidEventTap)
    }
}
