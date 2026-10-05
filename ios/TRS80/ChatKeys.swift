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

    /// The key kept for `provider`, or nil when there is none.
    static func get(_ provider: String) -> String? {
        var query = item(provider)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess,
              let data = found as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Keeps `key` for `provider`, over any kept before.
    static func set(_ provider: String, _ key: String) throws {
        guard wellFormed(key) else {
            throw ChatError("a key is letters, digits and punctuation, with no spaces")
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
            throw ChatError("the key could not be kept (\(status))")
        }
    }

    /// Forgets the key kept for `provider`. Forgetting one that is not there is not an error.
    static func forget(_ provider: String) throws {
        let status = SecItemDelete(item(provider) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw ChatError("the key could not be forgotten (\(status))")
        }
    }

    /// Whether `key` could be one: printable ASCII with no spaces, as every provider's are. A key
    /// pasted with a line break or a space around it is refused rather than kept broken.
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
