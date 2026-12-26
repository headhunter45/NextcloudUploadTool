package me.majinnaibu.nextcloudfoldersync.background

import android.app.ActivityManager
import android.app.Notification
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.work.CoroutineWorker
import androidx.work.ForegroundInfo
import androidx.work.WorkerParameters
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.FolderSyncApp
import uniffi.mobile_ffi.FailureKind
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.OpenConflict
import uniffi.mobile_ffi.PairStatus
import uniffi.mobile_ffi.SyncRun

/**
 * Syncs a pair on schedule, or if [INSTANT], because its files changed. If [MANUAL], the user has already started the sync, and this only
 * keeps the app alive until it is done.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val app = context.applicationContext as FolderSyncApp
    private val notifications = app.notifications

    override suspend fun doWork(): Result {
        val pairId = inputData.getString(PAIR_ID) ?: return Result.failure()
        val manual = inputData.getBoolean(MANUAL, false)
        val instant = inputData.getBoolean(INSTANT, false)
        try {
            val core = app.core.get()
            // Deleted since; its schedule goes the next time the app is opened, at the latest.
            val pair = core.getPair(pairId) ?: return Result.success()
            val name = app.folders.name(pair.localRoot) ?: pair.remoteRoot
            if (instant) {
                // A sync running now may have started before the change, or be sending it.
                app.syncs.progress.first { pairId !in it }
                if (!core.hasChangesToSend(pairId, app.folders.open(pair.localRoot))) {
                    return Result.success()
                }
            }
            val before = core.pairStatus(pairId)

            val synced = coroutineScope {
                val progress = launch { showProgress(pairId, name, manual) }
                try {
                    if (manual) {
                        app.syncs.progress.first { pairId !in it }
                        true
                    } else {
                        // Android may be stopping this because the Wi-Fi is gone. Asking which
                        // network is in use would not tell yet, and nothing may go over another.
                        app.syncs.run(pairId, stopAtOnce = pair.wifiOnly)
                    }
                } finally {
                    progress.cancel()
                    notifications.hideProgress(pairId)
                }
            }
            // The user started it at the same time, and sees what comes of it.
            if (!synced) return if (instant) Result.retry() else Result.success()

            val after = core.pairStatus(pairId)
            val run = after.lastRun
            if (run == null || run.id == before.lastRun?.id && !manual) return Result.success()
            if (!manual && shouldRetry(run, runAttemptCount)) return Result.retry()
            // Someone who started a sync looks at its result in the app.
            val notify = !manual && app.settings.notifyProblems.first()
            if (!run.hasFailed) notifications.hideFailure(pairId)
            if (after.openConflicts.isEmpty()) notifications.hideConflicts(pairId)
            if (notify && run.hasFailed) notifications.showFailure(pairId, name, run)
            if (notify && newConflicts(before, after).isNotEmpty()) {
                notifications.showConflicts(pairId, name, after.openConflicts.size)
            }
            return Result.success()
        } catch (e: NutException) {
            Log.w(TAG, "Cannot sync $pairId", e)
            return if (manual || instant) Result.success() else Result.retry()
        }
    }

    /** Before Android 12, urgent work runs in the foreground from the start. */
    override suspend fun getForegroundInfo(): ForegroundInfo {
        val pairId = inputData.getString(PAIR_ID).orEmpty()
        val pair = try {
            app.core.get().getPair(pairId)
        } catch (_: NutException) {
            null
        }
        val name = pair?.let { app.folders.name(it.localRoot) ?: it.remoteRoot }.orEmpty()
        return foregroundInfo(pairId, notifications.progress(pairId, name, null))
    }

    private fun foregroundInfo(pairId: String, notification: Notification) = ForegroundInfo(
        notifications.progressId(pairId),
        notification,
        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
    )

    private suspend fun showProgress(pairId: String, name: String, manual: Boolean) {
        // Most scheduled syncs are over before anyone needs to know.
        if (!manual) delay(PROMOTE_AFTER_MILLIS)
        val foreground = mayStartForeground(manual)
        while (true) {
            val progress = app.syncs.progress.value[pairId]
            val notification = notifications.progress(pairId, name, progress)
            if (foreground) {
                try {
                    setForeground(foregroundInfo(pairId, notification))
                } catch (e: IllegalStateException) {
                    // It goes on as ordinary work, which Android limits to ten minutes.
                    Log.i(TAG, "Not allowed to run in the foreground", e)
                    return
                }
            } else {
                notifications.showProgress(notifications.progressId(pairId), notification)
            }
            delay(UPDATE_MILLIS)
        }
    }

    /**
     * Since Android 12, an app in the background may start a foreground service only if the
     * user exempted it from battery optimization.
     */
    private fun mayStartForeground(manual: Boolean): Boolean {
        if (manual || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return true
        val state = ActivityManager.RunningAppProcessInfo()
        ActivityManager.getMyMemoryState(state)
        return state.importance == ActivityManager.RunningAppProcessInfo.IMPORTANCE_FOREGROUND ||
            app.isExemptFromBatteryOptimization()
    }

    companion object {
        const val PAIR_ID = "pair"
        const val MANUAL = "manual"
        const val INSTANT = "instant"
        private const val TAG = "SyncWorker"
        private const val PROMOTE_AFTER_MILLIS = 5_000L
        private const val UPDATE_MILLIS = 1_000L
    }
}

fun Context.isExemptFromBatteryOptimization(): Boolean =
    getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)

/** After this many tries, a sync waits for its next scheduled time. */
private const val MAX_ATTEMPTS = 5

/** Whether what went wrong may be over in a few minutes. [attempt] counts from 0. */
fun shouldRetry(run: SyncRun, attempt: Int): Boolean = attempt + 1 < MAX_ATTEMPTS &&
    (run.failure?.kind == FailureKind.NETWORK || run.failure?.kind == FailureKind.SERVER)

/** The conflicts the user has not been told about yet. */
fun newConflicts(before: PairStatus, after: PairStatus): List<OpenConflict> {
    val known = before.openConflicts.map { it.path }.toSet()
    return after.openConflicts.filter { it.path !in known }
}

/** Whether the user should know: the sync failed, or some of its files did. */
val SyncRun.hasFailed get() = failure != null || errorCount > 0uL
