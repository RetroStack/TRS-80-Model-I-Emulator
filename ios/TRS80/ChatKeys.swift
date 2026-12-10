import Foundation
import Security

/// The chat's keys, one per provider, in the iOS Keychain.
///
/// Each is a generic password under one service, with the provider as its account, readable
/// only while the device is unlocked and only on this device: such an item is never put in a
/// backup and never moves to another iPhone or iPad.
///
/// The keys stay in the app. The Rust library is never given one: a request names whose key it
/// needs, and `ChatCarrier` adds it on the way out.
///
/// Kept off the main thread by its callers: the Keychain can take its time.
enum ChatKeys {
    static let service = "org.retrostack.trs80.chat"

    /// What is kept for one provider.
    enum KeyState: Equatable {
        case none
        case kept(String)
        case unreadable(String)
    }

    /// What the Keychain's answer means: nothing kept, the key, or a key it will not hand over.
    /// Any answer but success read as none. Plain, so the tests can call it.
    static func keyState(status: OSStatus, data: Data?) -> KeyState {
        switch status {
        case errSecSuccess:
            guard let data, let key = String(data: data, encoding: .utf8) else {
                return .unreadable("the key kept on this device is damaged; save it again")
            }
            return .kept(key)
        case errSecItemNotFound:
            return .none
        default:
            return .unreadable("the Keychain would not hand over the key: \(said(status)); save it again")
        }
    }

    /// What is kept for `provider`.
    static func state(_ provider: String) -> KeyState {
        var query = item(provider)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        let state = keyState(status: status, data: found as? Data)
        if case .unreadable = state {
            // The status only, never the value.
            Diag.warn("the chat key kept for \(provider) could not be read: \(status)")
        }
        return state
    }

    /// The key kept for `provider`, or nil when there is none. One the Keychain will not hand
    /// over throws, saying so: it used to read as no key at all.
    static func get(_ provider: String) throws -> String? {
        switch state(provider) {
        case .none: return nil
        case .kept(let key): return key
        case .unreadable(let why): throw ChatError(why)
        }
    }

    /// Keeps `key` for `provider`, over any kept before.
    static func set(_ provider: String, _ key: String) throws {
        guard wellFormed(key) else {
            throw ChatError(malformed)
        }
        let value: [String: Any] = [
            kSecValueData as String: Data(key.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        var status = SecItemUpdate(item(provider) as CFDictionary, value as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(item(provider).merging(value) { $1 } as CFDictionary, nil)
        }
        guard status == errSecSuccess else {
            throw ChatError("the key could not be kept: \(said(status))")
        }
    }

    /// Forgets the key kept for `provider`. Forgetting one that is not there is not an error.
    static func forget(_ provider: String) throws {
        let status = SecItemDelete(item(provider) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw ChatError("the key could not be forgotten: \(said(status))")
        }
    }

    /// Whether `key` could be one: printable ASCII with no spaces, as every provider's are. A key
    /// pasted with a line break or a space around it is refused rather than kept broken.
    /// What a key that cannot be one is said as, here and in the settings form.
    static let malformed = "a key is letters, digits and punctuation, with no spaces"

    /// A Keychain status in words, which a bare number was not; the number only when the system
    /// has none.
    static func said(_ status: OSStatus) -> String {
        // Mid-sentence: lowercase in front, no full stop behind.
        let words = (SecCopyErrorMessageString(status, nil) as String?)?
            .trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return words.map { $0.prefix(1).lowercased() + $0.dropFirst() } ?? "status \(status)"
    }

    /// `text` as the settings form says it: a sentence, capitalised and stopped. Failures from
    /// below are lowercase fragments, as status lines are, and sat beside the form's own
    /// sentences.
    static func sentence(_ text: String) -> String {
        let t = text.trimmingCharacters(in: .whitespaces)
        guard let first = t.first else { return t }
        let head = first.uppercased() + t.dropFirst()
        return [".", "!", "?"].contains(head.last.map(String.init) ?? "") ? head : head + "."
    }

    static func wellFormed(_ key: String) -> Bool {
        !key.isEmpty && key.unicodeScalars.allSatisfy { (0x21...0x7E).contains($0.value) }
    }

    private static func item(_ provider: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: provider,
        ]
    }
}
