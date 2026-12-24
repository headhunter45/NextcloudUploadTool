package me.majinnaibu.nextcloudfoldersync

import android.app.Application
import android.os.Build
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.background.FileWatcher
import me.majinnaibu.nextcloudfoldersync.background.Notifications
import me.majinnaibu.nextcloudfoldersync.background.WorkManagerBackground
import me.majinnaibu.nextcloudfoldersync.data.EncryptedSecretStore
import me.majinnaibu.nextcloudfoldersync.data.PickedFolders
import me.majinnaibu.nextcloudfoldersync.data.Settings
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.Syncs
import uniffi.mobile_ffi.NutException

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

    val notifications by lazy { Notifications(this) }

    val watcher by lazy { FileWatcher(this) }

    val background by lazy { WorkManagerBackground(this, watcher) }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    val syncs by lazy { Syncs(core, folders, background, scope) }

    override fun onCreate() {
        super.onCreate()
        notifications.createChannels()
    }

    /** Corrects the schedule, should it ever differ from the pairs. */
    fun refreshSchedule() {
        scope.launch {
            try {
                background.schedule(core.get().listPairs())
            } catch (e: NutException) {
                Log.w("FolderSyncApp", "Cannot schedule syncs", e)
            }
        }
    }
}
