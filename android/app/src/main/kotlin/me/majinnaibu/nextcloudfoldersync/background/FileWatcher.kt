package me.majinnaibu.nextcloudfoldersync.background

import android.annotation.SuppressLint
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.FolderSyncApp
import uniffi.mobile_ffi.NutException

/**
 * Has Android run [WatchService] when files in the shared storage change.
 *
 * WorkManager can do this too, but if a change starts the app, it replaces the job that is
 * running then and forgets about the change.
 */
class FileWatcher(private val context: Context) {
    private val scheduler = context.getSystemService(JobScheduler::class.java)

    val isWatching get() = scheduler.getPendingJob(WATCH_JOB) != null

    /** Watches for the next change. [WatchService] has to do this again each time. */
    fun watch() {
        val everything = JobInfo.TriggerContentUri(
            // MediaStore.AUTHORITY_URI, which Android 8 and 9 do not have yet.
            Uri.parse("content://${MediaStore.AUTHORITY}"),
            JobInfo.TriggerContentUri.FLAG_NOTIFY_FOR_DESCENDANTS,
        )
        scheduler.schedule(
            job(WATCH_JOB)
                .addTriggerContentUri(everything)
                // Photos often come in bursts, and files are often written bit by bit.
                .setTriggerContentUpdateDelay(5_000)
                .setTriggerContentMaxDelay(20_000)
                .setRequiresBatteryNotLow(true)
                .build(),
        )
    }

    /** Looks for changes that may have been missed, and starts watching again. */
    fun lookNow() {
        scheduler.schedule(job(LOOK_JOB).setOverrideDeadline(0).build())
    }

    fun stop() {
        scheduler.cancel(WATCH_JOB)
        scheduler.cancel(LOOK_JOB)
    }

    // WorkManager counts its jobs up from 0 and does not get this far.
    @SuppressLint("SpecifyJobSchedulerIdRange")
    private fun job(id: Int) = JobInfo.Builder(id, ComponentName(context, WatchService::class.java))

    companion object {
        const val WATCH_JOB = 2_000_000_001
        const val LOOK_JOB = 2_000_000_002
    }
}

/**
 * Runs after files somewhere on the device changed. Android does not say which in a way that
 * could be matched to the picked folders, so this looks which pairs have something to send.
 */
@SuppressLint("SpecifyJobSchedulerIdRange") // See FileWatcher.
class WatchService : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    override fun onStartJob(params: JobParameters): Boolean {
        val app = application as FolderSyncApp
        scope.launch {
            val wanted = syncChangedPairs(app)
            // Android keeps the changes made while this ran for the job with the same id.
            if (wanted && (params.jobId == FileWatcher.WATCH_JOB || !app.watcher.isWatching)) {
                app.watcher.watch()
            }
            jobFinished(params, false)
        }
        return true
    }

    /** Stopped too early: look again later. */
    override fun onStopJob(params: JobParameters) = true

    override fun onDestroy() = scope.cancel()

    /** Returns whether any pair wants to be synced after changes. */
    private suspend fun syncChangedPairs(app: FolderSyncApp): Boolean {
        val pairs = try {
            app.core.get().listPairs().filter { it.isInstant }
        } catch (e: NutException) {
            Log.w(TAG, "Cannot look for changes", e)
            return true
        }
        for (pair in pairs) {
            try {
                val local = app.folders.open(pair.localRoot)
                if (app.core.get().hasChangesToSend(pair.id, local)) app.background.syncInstantly(pair)
            } catch (e: NutException) {
                // The next scheduled sync tells the user what is wrong with the folder.
                Log.i(TAG, "Cannot look for changes in ${pair.id}", e)
            }
        }
        return pairs.isNotEmpty()
    }

    private companion object {
        const val TAG = "WatchService"
    }
}

/** Android forgets what to watch when it restarts, and may do so when the app is updated. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_BOOT_COMPLETED ||
            intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        ) {
            (context.applicationContext as FolderSyncApp).watcher.lookNow()
        }
    }
}
