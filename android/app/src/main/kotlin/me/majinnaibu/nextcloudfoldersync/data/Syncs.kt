package me.majinnaibu.nextcloudfoldersync.data

import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import me.majinnaibu.nextcloudfoldersync.background.BackgroundWork
import uniffi.mobile_ffi.Action
import uniffi.mobile_ffi.ConflictChoice
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.SyncEvent
import uniffi.mobile_ffi.SyncListener
import uniffi.mobile_ffi.SyncOptions

/** How far a running sync has come. */
data class SyncProgress(
    val stage: Stage = Stage.WAITING,
    /** The files, folders and deletions there are to do, and how many are done. */
    val steps: Long = 0,
    val stepsDone: Long = 0,
    val bytes: Long = 0,
    val bytesDone: Long = 0,
    /** The file last heard of. */
    val current: String? = null,
) {
    enum class Stage { WAITING, COMPARING, SYNCING, STOPPING }

    /** From 0 to 1, or null if it is not known yet. */
    val fraction: Float?
        get() = when {
            bytes > 0 -> (bytesDone.toFloat() / bytes).coerceIn(0f, 1f)
            steps > 0 -> (stepsDone.toFloat() / steps).coerceIn(0f, 1f)
            else -> null
        }
}

/**
 * The syncs that are running now. They belong to the app and not to a screen, so they go on
 * when the user looks at something else. Results are kept by the core; see `pairStatus`.
 */
class Syncs(
    private val core: SyncCore,
    private val folders: DeviceFolders,
    private val background: BackgroundWork,
    private val scope: CoroutineScope,
) {
    private val _progress = MutableStateFlow<Map<String, SyncProgress>>(emptyMap())

    /** By pair id; a pair that is not being synced is not in it. */
    val progress: StateFlow<Map<String, SyncProgress>> = _progress.asStateFlow()

    private val _finished = MutableSharedFlow<String>(extraBufferCapacity = 64)

    /** The ids of pairs whose sync just ended, whether it worked or not. */
    val finished: SharedFlow<String> = _finished.asSharedFlow()

    private val jobs = ConcurrentHashMap<String, Job>()
    private val slots = Semaphore(MAX_RUNNING)

    /** Syncs a pair for the user, unless that is already happening. */
    fun start(pairId: String, choices: List<ConflictChoice> = emptyList()) {
        if (launch(pairId, choices) != null) background.keepRunning(pairId)
    }

    /**
     * Syncs a pair and waits for the end. Returns false if it was already being synced. When
     * the caller is cancelled, the sync is too; [stopAtOnce] says whether even the files being
     * transferred are to be abandoned.
     */
    suspend fun run(pairId: String, stopAtOnce: Boolean): Boolean {
        val job = launch(pairId, emptyList()) ?: return false
        try {
            job.join()
        } catch (e: CancellationException) {
            cancel(pairId, stopAtOnce)
            throw e
        }
        return true
    }

    private fun launch(pairId: String, choices: List<ConflictChoice>): Job? {
        val job = scope.launch(start = CoroutineStart.LAZY) {
            slots.withPermit { sync(pairId, choices) }
        }
        if (jobs.putIfAbsent(pairId, job) != null) {
            job.cancel()
            return null
        }
        _progress.update { it + (pairId to SyncProgress()) }
        // Unlike a finally block, this also runs if the job is cancelled before it begins.
        job.invokeOnCompletion {
            jobs.remove(pairId)
            _progress.update { it - pairId }
            _finished.tryEmit(pairId)
        }
        job.start()
        return job
    }

    /** Asks a sync to stop. Files that are being transferred are finished first. */
    fun cancel(pairId: String) = cancel(pairId, atOnce = false)

    private fun cancel(pairId: String, atOnce: Boolean) {
        val waiting = _progress.value[pairId]?.stage == SyncProgress.Stage.WAITING
        change(pairId) { it.copy(stage = SyncProgress.Stage.STOPPING) }
        if (waiting) {
            jobs[pairId]?.cancel()
        } else {
            scope.launch {
                val core = core.get()
                if (atOnce) core.interruptSync(pairId) else core.cancelSync(pairId)
            }
        }
    }

    private suspend fun sync(pairId: String, choices: List<ConflictChoice>) {
        change(pairId) { it.copy(stage = SyncProgress.Stage.COMPARING) }
        try {
            val core = core.get()
            val pair = core.getPair(pairId) ?: return
            val listener = Listener { update ->
                val stopping = change(pairId, update)
                // In case the user cancelled just before the sync had really started.
                if (stopping) core.cancelSync(pairId)
            }
            core.syncPair(pairId, folders.open(pair.localRoot), SyncOptions(choices = choices), listener)
        } catch (_: NutException) {
            // The core remembers why, as the result of this sync.
        }
    }

    /** Applies [update], but keeps saying that a sync is stopping. Returns whether it is. */
    private fun change(pairId: String, update: (SyncProgress) -> SyncProgress): Boolean {
        var stopping = false
        _progress.update { all ->
            val old = all[pairId] ?: return@update all
            stopping = old.stage == SyncProgress.Stage.STOPPING
            val new = update(old)
            all + (pairId to if (stopping) new.copy(stage = SyncProgress.Stage.STOPPING) else new)
        }
        return stopping
    }

    /** Adds up the events of one sync. They come from several threads. */
    private class Listener(
        private val report: ((SyncProgress) -> SyncProgress) -> Unit,
    ) : SyncListener {
        private val transferring = HashMap<String, Long>()
        private var finishedBytes = 0L
        private var stepsDone = 0L
        private var lastReport = 0L

        @Synchronized
        override fun onEvent(event: SyncEvent) {
            when (event) {
                is SyncEvent.Planned -> {
                    val counts = event.counts
                    val steps = counts.createFolders + counts.uploads + counts.downloads +
                        counts.deleteLocal + counts.deleteRemote + counts.conflicts
                    val bytes = counts.uploadBytes + counts.downloadBytes
                    report {
                        it.copy(
                            stage = SyncProgress.Stage.SYNCING,
                            steps = steps.toLong(),
                            bytes = bytes.toLong(),
                        )
                    }
                }
                is SyncEvent.Transfer -> {
                    transferring[event.path] = event.bytes.toLong()
                    // This arrives for every block, far more often than anyone can see.
                    val now = System.nanoTime()
                    if (now - lastReport < REPORT_INTERVAL_NANOS) return
                    lastReport = now
                    reportTotals(event.path)
                }
                is SyncEvent.ActionFinished -> {
                    val action = event.action
                    if (action is Action.RecordState || action is Action.ForgetState) return
                    stepsDone++
                    transferring.remove(action.path)
                    finishedBytes += when (action) {
                        is Action.Upload -> action.size.toLong()
                        is Action.Download -> action.size.toLong()
                        else -> 0
                    }
                    reportTotals(action.path)
                }
                is SyncEvent.ActionStarted, is SyncEvent.Finished -> Unit
            }
        }

        private fun reportTotals(path: String) {
            val bytes = finishedBytes + transferring.values.sum()
            val steps = stepsDone
            report { it.copy(stepsDone = steps, bytesDone = bytes, current = path) }
        }
    }

    private companion object {
        const val MAX_RUNNING = 2
        const val REPORT_INTERVAL_NANOS = 100_000_000L
    }
}

val Action.path: String
    get() = when (this) {
        is Action.CreateLocalFolder -> path
        is Action.CreateRemoteFolder -> path
        is Action.Upload -> path
        is Action.Download -> path
        is Action.DeleteLocal -> path
        is Action.DeleteRemote -> path
        is Action.RecordState -> path
        is Action.ForgetState -> path
        is Action.Conflict -> path
    }
