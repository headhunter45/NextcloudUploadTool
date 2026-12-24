package me.majinnaibu.nextcloudfoldersync

import android.app.Application
import android.os.Build
import me.majinnaibu.nextcloudfoldersync.data.EncryptedSecretStore
import me.majinnaibu.nextcloudfoldersync.data.PickedFolders
import me.majinnaibu.nextcloudfoldersync.data.Settings
import me.majinnaibu.nextcloudfoldersync.data.SyncCore

/** Owns what the whole app shares. */
class FolderSyncApp : Application() {
    val settings by lazy { Settings(this) }

    val folders by lazy { PickedFolders(this) }

    val core by lazy {
        SyncCore(
            dataDir = noBackupFilesDir.resolve("core"),
            cacheDir = cacheDir.resolve("core"),
            userAgent = "${getString(R.string.app_name)} (${Build.MODEL})",
            secrets = EncryptedSecretStore(noBackupFilesDir.resolve("secrets")),
        )
    }
}
