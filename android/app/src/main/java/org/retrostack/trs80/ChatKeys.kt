package org.retrostack.trs80

import android.app.KeyguardManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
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
 * **Only while the phone is unlocked,** as iOS keeps its keys, and in StrongBox where the phone
 * has one. The chat needs a key only while the app is in front, so this costs nothing. Keys kept
 * before were sealed by a first Keystore key with neither: each is sealed again the first time it
 * is read, and the first key goes once nothing needs it.
 *
 * Never called on the main thread: the Keystore can take its time.
 */
class ChatKeys(private val context: Context) {
    private val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** What is kept for [provider]: nothing, a key, or one that can no longer be opened. */
    fun state(provider: String): KeyState {
        val stored = prefs.getString(provider, null)
        val state = keyState(stored) { sealed ->
            try {
                open(sealed)
            } catch (e: Exception) {
                // The kind only, never the value: enough to tell a changed keystore from damage.
                Diag.warn("the chat key kept for $provider could not be opened: ${e.javaClass.simpleName}")
                throw e
            }
        }
        if (state is KeyState.Kept && stored != null && sealer(stored) == Sealer.FIRST) {
            reseal(provider, state.key)
        }
        return state
    }

    /**
     * Seal [key] again with the key that needs an unlocked phone, and let the first key go once
     * nothing is sealed with it. Never in the way: a key that cannot be moved yet still opens.
     */
    private fun reseal(provider: String, key: String) {
        try {
            check(prefs.edit().putString(provider, seal(key)).commit()) { "it could not be written" }
            if (!firstKeyNeeded(prefs.all.values)) {
                KeyStore.getInstance(KEYSTORE).apply { load(null) }.deleteEntry(FIRST_ALIAS)
            }
        } catch (e: Exception) {
            Diag.warn("the chat key kept for $provider could not be sealed again: ${e.javaClass.simpleName}")
        }
    }

    /**
     * The key kept for [provider], or null when there is none. One that can no longer be opened
     * throws, saying so: it used to read as no key at all, and the chat said "no key is kept".
     */
    fun get(provider: String): String? = when (val kept = state(provider)) {
        KeyState.None -> null
        is KeyState.Kept -> kept.key
        is KeyState.Unreadable -> throw IllegalStateException(kept.why)
    }

    /** Keeps [key] for [provider], over any kept before. */
    fun set(provider: String, key: String) {
        require(wellFormed(key)) { MALFORMED }
        check(prefs.edit().putString(provider, seal(key)).commit()) { "the key could not be kept" }
    }

    /** Forgets the key kept for [provider]. Forgetting one that is not there is not an error. */
    fun forget(provider: String) {
        check(prefs.edit().remove(provider).commit()) { "the key could not be forgotten" }
    }

    /** The Keystore key under [alias], or null when there is none. */
    private fun existing(alias: String): SecretKey? {
        val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        return (store.getEntry(alias, null) as? KeyStore.SecretKeyEntry)?.secretKey
    }

    /** The key every key is sealed with now, made the first time it is needed. */
    private fun unlockedSecret(): SecretKey {
        existing(UNLOCKED_ALIAS)?.let { return it }
        val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
        // Only on a phone with a lock screen: one without is never locked, so the requirement
        // would add nothing there.
        val unlocked = modern &&
            context.getSystemService(KeyguardManager::class.java)?.isDeviceSecure == true
        val strongBox = modern &&
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_STRONGBOX_KEYSTORE)
        if (strongBox) {
            try {
                return generate(unlocked, strongBox = true)
            } catch (e: Exception) {
                Diag.warn("StrongBox could not make the chat's key (${e.javaClass.simpleName}); using the Keystore")
            }
        }
        return generate(unlocked, strongBox = false)
    }

    private fun generate(unlocked: Boolean, strongBox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(
            UNLOCKED_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    setUnlockedDeviceRequired(unlocked)
                    setIsStrongBoxBacked(strongBox)
                }
            }
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
            .apply { init(spec) }
            .generateKey()
    }

    /**
     * The key, encrypted, as the nonce and the sealed bytes in base64 either side of a colon,
     * after [UNLOCKED_MARK], which says which Keystore key sealed it.
     */
    private fun seal(text: String): String {
        val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, unlockedSecret()) }
        val sealed = cipher.doFinal(text.toByteArray(Charsets.UTF_8))
        val b64 = Base64.getEncoder()
        return UNLOCKED_MARK + b64.encodeToString(cipher.iv) + ":" + b64.encodeToString(sealed)
    }

    private fun open(stored: String): String {
        val (alias, body) = when (sealer(stored)) {
            Sealer.UNLOCKED -> UNLOCKED_ALIAS to stored.removePrefix(UNLOCKED_MARK)
            Sealer.FIRST -> FIRST_ALIAS to stored
        }
        val secret = existing(alias) ?: error("the Keystore key that sealed it is gone")
        val (iv, sealed) = body.split(':', limit = 2).let { it[0] to it[1] }
        val b64 = Base64.getDecoder()
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, secret, GCMParameterSpec(128, b64.decode(iv)))
        return String(cipher.doFinal(b64.decode(sealed)), Charsets.UTF_8)
    }

    companion object {
        /** What a key that cannot be one is said as, here and in the settings form. */
        const val MALFORMED = "a key is letters, digits and punctuation, with no spaces"

        /** What a key kept and no longer openable is said as. */
        const val UNREADABLE =
            "the key kept on this device can no longer be opened (its keystore changed); paste it again"
        private const val FILE = "chat_keys"
        private const val KEYSTORE = "AndroidKeyStore"

        /** The first Keystore key, which needed neither an unlocked phone nor StrongBox. */
        private const val FIRST_ALIAS = "trs80-chat-keys"

        /** The one every key is sealed with now. */
        private const val UNLOCKED_ALIAS = "trs80-chat-keys-unlocked"

        /**
         * What starts a key sealed with [UNLOCKED_ALIAS]'s key. One sealed before starts with its
         * nonce in base64, which has no colon, so the two cannot be taken for each other.
         */
        const val UNLOCKED_MARK = "u:"

        private const val CIPHER = "AES/GCM/NoPadding"

        /**
         * Printable ASCII with no spaces, as every provider's keys are, and as the desktop keeps
         * them. A key pasted with a stray space or line break is a mistake to catch, not a key.
         */
        fun wellFormed(key: String): Boolean = key.isNotEmpty() && key.all { it in '!'..'~' }
    }
}

/** Which Keystore key sealed a stored key. */
enum class Sealer {
    /** The first one, kept before keys needed an unlocked phone. */
    FIRST,

    /** The one that needs an unlocked phone. */
    UNLOCKED,
}

/** Which Keystore key sealed [stored], by its mark. Plain, so the JVM tests can call it. */
fun sealer(stored: String): Sealer =
    if (stored.startsWith(ChatKeys.UNLOCKED_MARK)) Sealer.UNLOCKED else Sealer.FIRST

/** Whether anything in [stored], the chat keys' preferences, still needs the first key to open. */
fun firstKeyNeeded(stored: Collection<Any?>): Boolean =
    stored.any { it is String && sealer(it) == Sealer.FIRST }

/** What is kept for one provider. */
sealed interface KeyState {
    data object None : KeyState
    data class Kept(val key: String) : KeyState
    data class Unreadable(val why: String) : KeyState
}

/**
 * What [stored] holds, opened by [open]: nothing, the key, or a key that will not open. Plain, so
 * the JVM tests can call it without a Keystore.
 */
fun keyState(stored: String?, open: (String) -> String): KeyState = when (stored) {
    null -> KeyState.None
    else -> runCatching { open(stored) }.fold(
        { KeyState.Kept(it) },
        { KeyState.Unreadable(ChatKeys.UNREADABLE) },
    )
}

/**
 * [text] as the settings form says it: a sentence, capitalised and stopped. Failures from below
 * are lowercase fragments, as status lines are, and sat beside the form's own sentences.
 */
internal fun asSentence(text: String): String {
    val t = text.trim()
    if (t.isEmpty()) return t
    val head = t.replaceFirstChar { it.uppercaseChar() }
    return if (head.last() in ".!?") head else "$head."
}

/** A key's failure for the form: its own words, or [fallback] when it has none. */
internal fun keyTrouble(e: Throwable, fallback: String): String =
    asSentence(e.message?.takeIf { it.isNotBlank() } ?: fallback)
