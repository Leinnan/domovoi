package com.crayen.domovoi.core

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import com.crayen.domovoi.ffi.tunnelGenerateKey
import java.io.File
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** What the core's `Store` effect reads and writes. */
interface KeyValueStore {
    fun load(key: String): String?
    fun save(key: String, value: String)
    fun delete(key: String)
}

/** What a read of the encrypted store found. */
sealed interface Lookup {
    data class Found(val value: String) : Lookup
    data object Missing : Lookup
    /** The Keystore could not be used: not the same as "nothing saved". */
    data class Unreadable(val cause: Throwable) : Lookup
}

/**
 * The device identity from what the store holds: the saved key, a new one
 * when none was ever saved (only if it is kept: a key that isn't would be
 * a new identity on every start), and nothing while the store can't be read.
 */
internal fun deviceKeyFrom(found: Lookup, generate: () -> String?, keep: (String) -> Boolean): String? = when (found) {
    is Lookup.Found -> found.value.takeIf { it.length == 64 }
    is Lookup.Unreadable -> null
    Lookup.Missing -> generate()?.takeIf(keep)
}

/** For tests and `DOMOVOI_STORE=memory`-style runs. */
class MemoryStore : KeyValueStore {
    // Cached copies are read and written on a thread of their own (`StoreEffects`).
    private val values = java.util.concurrent.ConcurrentHashMap<String, String>()
    override fun load(key: String) = values[key]
    override fun save(key: String, value: String) { values[key] = value }
    override fun delete(key: String) { values.remove(key) }
}

/**
 * Tokens, saved servers and drafts, encrypted with an Android Keystore key
 * (AES-GCM) in private preferences. `cache:` keys (the offline thread list)
 * are plain files in the cache folder instead: large, rebuildable, and fine
 * for the system to clear. The app opts out of backup, so a restored phone
 * never clones this device's identity.
 */
class SecureStore(context: Context) : KeyValueStore {
    private val prefs = context.getSharedPreferences("domovoi.secure", Context.MODE_PRIVATE)
    private val cacheDir = File(context.cacheDir, "domovoi")

    override fun load(key: String): String? {
        if (key.startsWith(CACHE)) return cacheFile(key).takeIf { it.exists() }?.readText()
        return (lookup(key) as? Lookup.Found)?.value
    }

    /** What is saved under `key`, telling "nothing" from "can't be read now". */
    fun lookup(key: String): Lookup {
        val sealed = prefs.getString(key, null) ?: return Lookup.Missing
        return try {
            Lookup.Found(open(sealed))
        } catch (_: AEADBadTagException) {
            // Sealed with a Keystore key that no longer exists (or damaged): gone for good.
            Lookup.Missing
        } catch (_: IllegalArgumentException) {
            Lookup.Missing
        } catch (e: Exception) {
            // The Keystore itself failed (locked, its service down): the value may well be there.
            Lookup.Unreadable(e)
        }
    }

    override fun save(key: String, value: String) {
        if (key.startsWith(CACHE)) {
            cacheDir.mkdirs()
            val file = cacheFile(key)
            val tmp = File(file.path + ".tmp")
            tmp.writeText(value)
            if (!tmp.renameTo(file)) {
                Log.w("Domovoi", "could not replace cache file ${file.name}")
                tmp.delete()
            }
            return
        }
        prefs.edit().putString(key, seal(value)).apply()
    }

    override fun delete(key: String) {
        if (key.startsWith(CACHE)) cacheFile(key).delete() else prefs.edit().remove(key).apply()
    }

    /** This device's iroh identity (64 hex characters), made on first use.
     *  Losing it makes every remote server ask to pair again, so a key
     *  that can't be read right now is never replaced (`SecureStore.deviceKey`
     *  in the Apple shells). */
    fun deviceKey(): String? = deviceKeyFrom(
        found = lookup(DEVICE_KEY),
        generate = { runCatching { tunnelGenerateKey() }.getOrNull() },
        keep = { key ->
            runCatching { prefs.edit().putString(DEVICE_KEY, seal(key)).commit() }.getOrDefault(false) && load(DEVICE_KEY) == key
        },
    ).also { if (it == null) Log.w("Domovoi", "the device key could not be read or kept") }

    private fun cacheFile(key: String) = File(cacheDir, key.replace(Regex("[^A-Za-z0-9-]"), "_") + ".json")

    private fun key(): SecretKey {
        val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (keyStore.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun seal(value: String): String {
        val cipher = Cipher.getInstance(TRANSFORM).apply { init(Cipher.ENCRYPT_MODE, key()) }
        val out = cipher.iv + cipher.doFinal(value.toByteArray())
        return Base64.encodeToString(out, Base64.NO_WRAP)
    }

    private fun open(sealed: String): String {
        val bytes = Base64.decode(sealed, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(TRANSFORM)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, 12))
        return String(cipher.doFinal(bytes, 12, bytes.size - 12))
    }

    private companion object {
        const val CACHE = "cache:"
        const val DEVICE_KEY = "deviceKey"
        const val ALIAS = "domovoi.store"
        const val TRANSFORM = "AES/GCM/NoPadding"
    }
}
