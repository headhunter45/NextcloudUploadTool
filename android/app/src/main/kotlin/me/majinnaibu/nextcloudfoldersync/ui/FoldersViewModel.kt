package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException

/** [localName] is null if the device folder is gone or may no longer be used. */
data class PairItem(val pair: FolderPair, val localName: String?, val accountExists: Boolean)

class FoldersViewModel(
    private val core: SyncCore,
    private val folders: DeviceFolders,
) : ViewModel() {
    private val _state = MutableStateFlow<ListState<PairItem>>(ListState.Loading)
    val state: StateFlow<ListState<PairItem>> = _state.asStateFlow()

    private val _error = MutableStateFlow<ErrorText?>(null)

    /** Why the last deletion failed. */
    val error: StateFlow<ErrorText?> = _error.asStateFlow()

    fun refresh() {
        viewModelScope.launch { load() }
    }

    /** Deletes the pair and what is known about its last sync, but no files. */
    fun delete(id: String) {
        viewModelScope.launch {
            try {
                val core = core.get()
                core.deletePair(id)
                folders.releaseUnused(core)
            } catch (e: NutException) {
                _error.value = e.toPairErrorText()
            }
            load()
        }
    }

    fun dismissError() {
        _error.value = null
    }

    private suspend fun load() {
        _state.value = try {
            ListState.Loaded(core.get().items())
        } catch (e: NutException) {
            ListState.Failed(e.toPairErrorText())
        }
    }

    private suspend fun NutCore.items(): List<PairItem> {
        val accounts = listAccounts().map { it.id }.toSet()
        return listPairs()
            .map { PairItem(it, folders.name(it.localRoot), it.accountId in accounts) }
            .sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.pair.remoteRoot })
    }
}
