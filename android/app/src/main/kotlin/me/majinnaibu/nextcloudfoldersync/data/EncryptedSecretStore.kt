package me.majinnaibu.nextcloudfoldersync.data

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.mobile_ffi.SecretStore

/**
 * Keeps each secret in its own file in [directory], encrypted (AES-GCM) with [encryptionKey],
 * which on a device never leaves the Android Keystore.
 *
 * Exceptions go to the Rust library, which reports them as a `SecretStore` error.
 */
class EncryptedSecretStore(
    private val directory: File,
    private val encryptionKey: () -> SecretKey = ::keystoreKey,
) : SecretStore {
    // Also keeps two threads from creating the Keystore key at once.
    private val lock = Any()

    override fun get(key: String): String? = synchronized(lock) {
        val file = fileOf(key)
        if (!file.exists()) return null
        val content = file.readBytes()
        if (content.size <= IV_LENGTH) throw IOException("The stored password is damaged")
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(
            Cipher.DECRYPT_MODE,
            encryptionKey(),
            GCMParameterSpec(TAG_BITS, content, 0, IV_LENGTH),
        )
        cipher.updateAAD(key.toByteArray())
        cipher.doFinal(content, IV_LENGTH, content.size - IV_LENGTH).decodeToString()
    }

    override fun set(key: String, secret: String) = synchronized(lock) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, encryptionKey())
        // Ties the file to its key, so files cannot be swapped between accounts.
        cipher.updateAAD(key.toByteArray())
        val encrypted = cipher.doFinal(secret.toByteArray())
        check(cipher.iv.size == IV_LENGTH)

        directory.mkdirs()
        val file = fileOf(key)
        val temp = File(directory, "${file.name}.tmp")
        FileOutputStream(temp).use {
            it.write(cipher.iv)
            it.write(encrypted)
            it.fd.sync()
        }
        if (!temp.renameTo(file)) throw IOException("Cannot save the password")
    }

    override fun delete(key: String) = synchronized(lock) {
        val file = fileOf(key)
        if (!file.delete() && file.exists()) throw IOException("Cannot delete the password")
    }

    /** Keys may contain any characters, so the file is named after the key's hash. */
    private fun fileOf(key: String): File {
        val hash = MessageDigest.getInstance("SHA-256").digest(key.toByteArray())
        return File(directory, hash.joinToString("") { "%02x".format(it) })
    }

    private companion object {
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LENGTH = 12
        const val TAG_BITS = 128
    }
}

private const val KEYSTORE = "AndroidKeyStore"
private const val KEY_ALIAS = "account-passwords"

/**
 * The app's key in the Android Keystore, created on first use. It needs no unlocked screen,
 * because folders also sync in the background.
 */
private fun keystoreKey(): SecretKey {
    val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    (keyStore.getKey(KEY_ALIAS, null) as SecretKey?)?.let { return it }

    val spec = KeyGenParameterSpec.Builder(
        KEY_ALIAS,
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
