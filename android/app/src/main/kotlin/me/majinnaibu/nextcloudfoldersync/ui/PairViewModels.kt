package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import me.majinnaibu.nextcloudfoldersync.data.Syncs
import uniffi.mobile_ffi.Action
import uniffi.mobile_ffi.ConflictChoice
import uniffi.mobile_ffi.ConflictKind
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.OpenConflict
import uniffi.mobile_ffi.Resolution
import uniffi.mobile_ffi.SyncOptions
import uniffi.mobile_ffi.SyncRun

/** The key under which the screens about one pair get its id. */
const val PAIR_ID = "id"

/** One pair with its past syncs, latest first. */
class PairDetailsViewModel(
    private val core: SyncCore,
    private val folders: DeviceFolders,
    private val syncs: Syncs,
    saved: SavedStateHandle,
) : ViewModel() {
    data class Details(val item: PairItem, val runs: List<SyncRun>)

    private val id: String = saved.get<String>(PAIR_ID).orEmpty()

    private val _details = MutableStateFlow<Details?>(null)

    /** Null until it has been loaded. */
    val details: StateFlow<Details?> = _details.asStateFlow()

    private val _error = MutableStateFlow<ErrorText?>(null)
    val error: StateFlow<ErrorText?> = _error.asStateFlow()

    /** Null while the pair is not being synced. */
    val progress: Flow<SyncProgress?> = syncs.progress.map { it[id] }

    private val loading = Mutex()

    init {
        viewModelScope.launch { syncs.finished.filter { it == id }.collect { load() } }
    }

    fun refresh() {
        viewModelScope.launch { load() }
    }

    fun sync() = syncs.start(id)

    fun cancel() = syncs.cancel(id)

    private suspend fun load() = loading.withLock {
        try {
            val core = core.get()
            val pair = core.getPair(id) ?: throw NutException.UnknownPair(id)
            _details.value = Details(core.pairItem(pair, folders), core.listRuns(id, MAX_RUNS))
            _error.value = null
        } catch (e: NutException) {
            _error.value = e.toPairErrorText()
        }
    }

    private companion object {
        const val MAX_RUNS = 100u
    }
}

/** Lets the user decide about the conflicts of a pair. */
class ConflictsViewModel(
    private val core: SyncCore,
    private val syncs: Syncs,
    saved: SavedStateHandle,
) : ViewModel() {
    private val id: String = saved.get<String>(PAIR_ID).orEmpty()

    private val _state = MutableStateFlow<ListState<OpenConflict>>(ListState.Loading)
    val state: StateFlow<ListState<OpenConflict>> = _state.asStateFlow()

    private val _choices = MutableStateFlow<Map<OpenConflict, Resolution>>(emptyMap())
    val choices: StateFlow<Map<OpenConflict, Resolution>> = _choices.asStateFlow()

    init {
        viewModelScope.launch { syncs.finished.filter { it == id }.collect { load() } }
    }

    fun refresh() {
        viewModelScope.launch { load() }
    }

    private suspend fun load() {
        _state.value = try {
            val conflicts = core.get().pairStatus(id).openConflicts
            // A choice about versions that are gone means nothing any more.
            _choices.update { it.filterKeys(conflicts::contains) }
            ListState.Loaded(conflicts)
        } catch (e: NutException) {
            ListState.Failed(e.toPairErrorText())
        }
    }

    fun choose(conflict: OpenConflict, resolution: Resolution) =
        _choices.update { it + (conflict to resolution) }

    /** Syncs the pair, settling the conflicts that have been decided. */
    fun apply() = syncs.start(id, choices.value.map { (conflict, how) -> ConflictChoice(conflict, how) })
}

/** What the user can do about a conflict. */
val ConflictKind.resolutions: List<Resolution>
    get() = when (this) {
        ConflictKind.BOTH_CREATED, ConflictKind.BOTH_MODIFIED ->
            listOf(Resolution.USE_LOCAL, Resolution.USE_REMOTE, Resolution.KEEP_BOTH)
        ConflictKind.LOCAL_MODIFIED_REMOTE_DELETED, ConflictKind.LOCAL_DELETED_REMOTE_MODIFIED ->
            listOf(Resolution.USE_LOCAL, Resolution.USE_REMOTE)
        ConflictKind.TYPE_MISMATCH -> listOf(Resolution.KEEP_BOTH)
    }

/** Shows what a sync would do, without doing it. */
class PreviewViewModel(
    private val core: SyncCore,
    private val folders: DeviceFolders,
    private val syncs: Syncs,
    saved: SavedStateHandle,
) : ViewModel() {
    private val id: String = saved.get<String>(PAIR_ID).orEmpty()

    private val _state = MutableStateFlow<ListState<Action>>(ListState.Loading)
    val state: StateFlow<ListState<Action>> = _state.asStateFlow()

    init {
        viewModelScope.launch { load() }
    }

    private suspend fun load() {
        _state.value = try {
            val core = core.get()
            val pair = core.getPair(id) ?: throw NutException.UnknownPair(id)
            val local = folders.open(pair.localRoot)
            val planned = core.syncPair(id, local, SyncOptions(dryRun = true), null).planned
            ListState.Loaded(planned.filter { it !is Action.RecordState && it !is Action.ForgetState })
        } catch (e: NutException) {
            ListState.Failed(e.toPairErrorText())
        }
    }

    fun sync() = syncs.start(id)
}
