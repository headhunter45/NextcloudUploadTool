package me.majinnaibu.nextcloudfoldersync.background

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequest
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import uniffi.mobile_ffi.FolderPair

/** Syncing while the app is not on screen. */
interface BackgroundWork {
    /** Syncs these pairs, and no others, automatically as they ask for. */
    suspend fun schedule(pairs: List<FolderPair>)

    /** Lets a sync the user just started go on when they leave the app. */
    fun keepRunning(pairId: String)
}

/** WorkManager keeps the schedule over restarts of the device and updates of the app. */
class WorkManagerBackground(context: Context) : BackgroundWork {
    private val workManager by lazy { WorkManager.getInstance(context) }

    override suspend fun schedule(pairs: List<FolderPair>) {
        val automatic = pairs.filter { it.enabled }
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

    override fun keepRunning(pairId: String) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setInputData(workDataOf(SyncWorker.PAIR_ID to pairId, SyncWorker.MANUAL to true))
            .build()
        workManager.enqueueUniqueWork("manual:$pairId", ExistingWorkPolicy.REPLACE, request)
    }

    companion object {
        const val SCHEDULED = "scheduled"

        /** Time to look at the preview of a new pair before it is synced by itself. */
        private const val FIRST_DELAY_MINUTES = 15L

        fun scheduledName(pairId: String) = "scheduled:$pairId"

        fun request(pair: FolderPair): PeriodicWorkRequest {
            val constraints = Constraints.Builder()
                .setRequiredNetworkType(
                    if (pair.wifiOnly) NetworkType.UNMETERED else NetworkType.CONNECTED,
                )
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
