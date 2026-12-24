package me.majinnaibu.nextcloudfoldersync.data

import java.io.File
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.SecretStore

/** The app's one [NutCore], opened on first use. A failed attempt is retried next time. */
class SyncCore(
    private val dataDir: File,
    private val cacheDir: File,
    private val userAgent: String,
    private val secrets: SecretStore,
) {
    private val mutex = Mutex()
    private var core: NutCore? = null

    suspend fun get(): NutCore = mutex.withLock {
        core ?: NutCore.open(dataDir.path, cacheDir.path, userAgent, secrets).also { core = it }
    }
}
