package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import me.majinnaibu.nextcloudfoldersync.background.BackgroundWork
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import me.majinnaibu.nextcloudfoldersync.data.Syncs
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.PairStatus

/** [localName] is null if the device folder is gone or may no longer be used. */
data class PairItem(
    val pair: FolderPair,
    val localName: String?,
    val accountExists: Boolean,
    val status: PairStatus,
)

suspend fun NutCore.pairItem(pair: FolderPair, folders: DeviceFolders) = PairItem(
    pair,
    localName = folders.name(pair.localRoot),
    accountExists = listAccounts().any { it.id == pair.accountId },
    status = pairStatus(pair.id),
)

class FoldersViewModel(
    private val core: SyncCore,
    private val folders: DeviceFolders,
    private val syncs: Syncs,
    private val background: BackgroundWork,
) : ViewModel() {
    private val _state = MutableStateFlow<ListState<PairItem>>(ListState.Loading)
    val state: StateFlow<ListState<PairItem>> = _state.asStateFlow()

    /** The syncs running now, by pair id. */
    val progress: StateFlow<Map<String, SyncProgress>> = syncs.progress

    private val _error = MutableStateFlow<ErrorText?>(null)

    /** Why the last deletion failed. */
    val error: StateFlow<ErrorText?> = _error.asStateFlow()

    private val loading = Mutex()

    init {
        viewModelScope.launch { syncs.finished.collect { load() } }
    }

    fun refresh() {
        viewModelScope.launch { load() }
    }

    fun sync(id: String) = syncs.start(id)

    fun cancel(id: String) = syncs.cancel(id)

    /** Syncs all pairs but the paused ones. */
    fun syncAll() {
        for (item in (state.value as? ListState.Loaded)?.items.orEmpty()) {
            if (item.pair.enabled) syncs.start(item.pair.id)
        }
    }

    /** Deletes the pair and what is known about its past syncs, but no files. */
    fun delete(id: String) {
        viewModelScope.launch {
            try {
                val core = core.get()
                core.deletePair(id)
                folders.releaseUnused(core)
                background.schedule(core.listPairs())
            } catch (e: NutException) {
                _error.value = e.toPairErrorText()
            }
            load()
        }
    }

    fun dismissError() {
        _error.value = null
    }

    private suspend fun load() = loading.withLock {
        _state.value = try {
            val core = core.get()
            ListState.Loaded(
                core.listPairs().map { core.pairItem(it, folders) }
                    .sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.pair.remoteRoot }),
            )
        } catch (e: NutException) {
            ListState.Failed(e.toPairErrorText())
        }
    }
}
