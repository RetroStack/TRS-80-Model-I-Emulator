package org.retrostack.trs80

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The chat's keys, one per provider, sealed by the Android Keystore.
 *
 * Each key is encrypted with an AES-GCM key that the Keystore holds and never lets out, in
 * hardware where the phone has it, so what sits in the app's private preferences is of no use
 * off this phone. The preferences are not backed up (see `backup_rules.xml`), so a key never
 * travels to another phone, where it could not be opened anyway.
 *
 * The keys stay in the app. The Rust library is never given one: a request names whose key it
 * needs, and [carry] adds it on the way out.
 *
 * Never called on the main thread: the Keystore can take its time.
 */
class ChatKeys(context: Context) {
    private val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** The key kept for [provider], or null when there is none, or it can no longer be opened. */
    fun get(provider: String): String? {
        val sealed = prefs.getString(provider, null) ?: return null
        return runCatching { open(sealed) }.getOrNull()
    }

    /** Keeps [key] for [provider], over any kept before. */
    fun set(provider: String, key: String) {
        require(wellFormed(key)) { "a key is letters, digits and punctuation, with no spaces" }
        check(prefs.edit().putString(provider, seal(key)).commit()) { "the key could not be kept" }
    }

    /** Forgets the key kept for [provider]. Forgetting one that is not there is not an error. */
    fun forget(provider: String) {
        check(prefs.edit().remove(provider).commit()) { "the key could not be forgotten" }
    }

    private fun secret(): SecretKey {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (store.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val spec = KeyGenParameterSpec.Builder(
            ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
            .apply { init(spec) }
            .generateKey()
    }

    /** The key, encrypted, as the nonce and the sealed bytes in base64 either side of a colon. */
    private fun seal(text: String): String {
        val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, secret()) }
        val sealed = cipher.doFinal(text.toByteArray(Charsets.UTF_8))
        val b64 = Base64.getEncoder()
        return b64.encodeToString(cipher.iv) + ":" + b64.encodeToString(sealed)
    }

    private fun open(stored: String): String {
        val (iv, sealed) = stored.split(':', limit = 2).let { it[0] to it[1] }
        val b64 = Base64.getDecoder()
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, secret(), GCMParameterSpec(128, b64.decode(iv)))
        return String(cipher.doFinal(b64.decode(sealed)), Charsets.UTF_8)
    }

    companion object {
        private const val FILE = "chat_keys"
        private const val KEYSTORE = "AndroidKeyStore"
        private const val ALIAS = "trs80-chat-keys"
        private const val CIPHER = "AES/GCM/NoPadding"

        /**
         * Printable ASCII with no spaces, as every provider's keys are, and as the desktop keeps
         * them. A key pasted with a stray space or line break is a mistake to catch, not a key.
         */
        fun wellFormed(key: String): Boolean = key.isNotEmpty() && key.all { it in '!'..'~' }
    }
}
