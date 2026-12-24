package me.majinnaibu.nextcloudfoldersync.background

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.PeriodicWorkRequest
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.await
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.SyncMode

/** Syncing while the app is not on screen. */
interface BackgroundWork {
    /** Syncs these pairs, and no others, automatically as they ask for. */
    suspend fun schedule(pairs: List<FolderPair>)

    /** Lets a sync the user just started go on when they leave the app. */
    fun keepRunning(pairId: String)
}

/** WorkManager keeps the schedule over restarts of the device and updates of the app. */
class WorkManagerBackground(
    context: Context,
    private val watcher: FileWatcher,
) : BackgroundWork {
    private val workManager by lazy { WorkManager.getInstance(context) }

    override suspend fun schedule(pairs: List<FolderPair>) {
        val automatic = pairs.filter { it.enabled }
        scheduleInstant(automatic.filter { it.isInstant })
        val wanted = automatic.map { scheduledName(it.id) }.toSet()
        for (work in workManager.getWorkInfosByTagFlow(SCHEDULED).first()) {
            if (!work.state.isFinished && work.tags.none { it in wanted }) {
                workManager.cancelWorkById(work.id)
            }
        }
        for (pair in automatic) {
            workManager.enqueueUniquePeriodicWork(
                scheduledName(pair.id),
                // Keeps the time of the next sync if nothing changed.
                ExistingPeriodicWorkPolicy.UPDATE,
                request(pair),
            )
        }
    }

    /** Changes to the instant syncs, one after another. */
    private val instantChanges = Mutex()

    private suspend fun scheduleInstant(pairs: List<FolderPair>) = instantChanges.withLock {
        val wanted = pairs.associateBy { instantName(it.id) }
        for (work in workManager.getWorkInfosByTagFlow(INSTANT).first()) {
            val pair = work.tags.firstNotNullOfOrNull { wanted[it] }
            if (pair == null) {
                workManager.cancelWorkById(work.id)
            } else if (work.state.isPending) {
                // The pair may have other conditions now.
                enqueueInstant(pair, ExistingWorkPolicy.REPLACE)
            }
        }
        if (wanted.isEmpty()) {
            watcher.stop()
        } else if (!watcher.isWatching) {
            watcher.watch()
        }
    }

    /** Syncs a pair as soon as its conditions are met. */
    suspend fun syncInstantly(pair: FolderPair) = instantChanges.withLock {
        val name = instantName(pair.id)
        val waiting = workManager.getWorkInfosForUniqueWorkFlow(name).first()
        // One that is running may have missed the change, so that needs another after it.
        if (waiting.none { it.state.isPending }) enqueueInstant(pair, ExistingWorkPolicy.APPEND_OR_REPLACE)
    }

    private suspend fun enqueueInstant(pair: FolderPair, policy: ExistingWorkPolicy) {
        workManager.enqueueUniqueWork(instantName(pair.id), policy, instantRequest(pair)).await()
    }

    override fun keepRunning(pairId: String) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setInputData(workDataOf(SyncWorker.PAIR_ID to pairId, SyncWorker.MANUAL to true))
            .build()
        workManager.enqueueUniqueWork("manual:$pairId", ExistingWorkPolicy.REPLACE, request)
    }

    companion object {
        const val SCHEDULED = "scheduled"
        const val INSTANT = "instant"

        /** Time to look at the preview of a new pair before it is synced by itself. */
        private const val FIRST_DELAY_MINUTES = 15L

        fun scheduledName(pairId: String) = "scheduled:$pairId"

        fun instantName(pairId: String) = "instant:$pairId"

        private val WorkInfo.State.isPending
            get() = this == WorkInfo.State.ENQUEUED || this == WorkInfo.State.BLOCKED

        private fun instantRequest(pair: FolderPair): OneTimeWorkRequest {
            val constraints = Constraints.Builder()
                .setRequiredNetworkType(network(pair))
                .setRequiresCharging(pair.chargingOnly)
                .build()
            return OneTimeWorkRequestBuilder<SyncWorker>()
                .setConstraints(constraints)
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                .setInputData(workDataOf(SyncWorker.PAIR_ID to pair.id, SyncWorker.INSTANT to true))
                .addTag(INSTANT)
                .addTag(instantName(pair.id))
                .apply {
                    // Android does not expedite work that waits for a charger. That the battery
                    // is not low has been seen to by the watcher.
                    if (!pair.chargingOnly) {
                        setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                    }
                }
                .build()
        }

        private fun network(pair: FolderPair) =
            if (pair.wifiOnly) NetworkType.UNMETERED else NetworkType.CONNECTED

        fun request(pair: FolderPair): PeriodicWorkRequest {
            val constraints = Constraints.Builder()
                .setRequiredNetworkType(network(pair))
                .setRequiresCharging(pair.chargingOnly)
                // While charging, a low battery is no reason to wait.
                .setRequiresBatteryNotLow(!pair.chargingOnly)
                .build()
            return PeriodicWorkRequestBuilder<SyncWorker>(
                pair.intervalMinutes.toLong(),
                TimeUnit.MINUTES,
            )
                .setInitialDelay(FIRST_DELAY_MINUTES, TimeUnit.MINUTES)
                .setConstraints(constraints)
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                .setInputData(workDataOf(SyncWorker.PAIR_ID to pair.id))
                .addTag(SCHEDULED)
                .addTag(scheduledName(pair.id))
                .build()
        }
    }
}

/** Whether syncing in this direction sends anything to the server. */
val SyncMode.uploads
    get() = this != SyncMode.DOWNLOAD_ONLY && this != SyncMode.DOWNLOAD_MIRROR

/** Whether to sync the pair soon after its files on the device change. */
val FolderPair.isInstant get() = enabled && instant && mode.uploads
