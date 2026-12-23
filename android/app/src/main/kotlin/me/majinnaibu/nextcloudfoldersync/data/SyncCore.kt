package me.majinnaibu.nextcloudfoldersync.data

import java.io.File
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.SecretStore
import uniffi.mobile_ffi.SecretStoreException

/** The app's one [NutCore], opened on first use. A failed attempt is retried next time. */
class SyncCore(
    private val dataDir: File,
    private val cacheDir: File,
    private val secrets: SecretStore,
) {
    private val mutex = Mutex()
    private var core: NutCore? = null

    suspend fun get(): NutCore = mutex.withLock {
        core ?: NutCore.open(dataDir.path, cacheDir.path, secrets).also { core = it }
    }
}

/** Stands in until passwords can be stored securely (NUT-041), so none can be saved. */
object UnavailableSecretStore : SecretStore {
    override fun get(key: String): String? = null

    override fun set(key: String, secret: String): Unit =
        throw SecretStoreException.Failed("Password storage is not available yet")

    override fun delete(key: String) = Unit
}
