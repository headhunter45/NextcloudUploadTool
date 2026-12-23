package me.majinnaibu.nextcloudfoldersync

import android.app.Application
import me.majinnaibu.nextcloudfoldersync.data.Settings
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.UnavailableSecretStore

/** Owns what the whole app shares. */
class FolderSyncApp : Application() {
    val settings by lazy { Settings(this) }

    val core by lazy {
        SyncCore(
            dataDir = noBackupFilesDir.resolve("core"),
            cacheDir = cacheDir.resolve("core"),
            secrets = UnavailableSecretStore,
        )
    }
}
