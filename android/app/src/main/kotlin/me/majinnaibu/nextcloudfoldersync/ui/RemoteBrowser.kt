package me.majinnaibu.nextcloudfoldersync.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.RemoteEntryKind

/** Walks through the folders of an account to choose one. */
class RemoteBrowser(
    private val core: SyncCore,
    private val accountId: String,
    private val scope: CoroutineScope,
) {
    /** The folder shown, with a leading `/`. */
    var path by mutableStateOf("/")
        private set

    /** The names of the folders in it. */
    var folders: ListState<String> by mutableStateOf(ListState.Loading)
        private set

    /** Why a folder could not be created. */
    var createError: ErrorText? by mutableStateOf(null)
        private set

    private var work: Job? = null

    fun open(folder: String) {
        path = folder
        folders = ListState.Loading
        createError = null
        work?.cancel()
        work = scope.launch {
            folders = try {
                ListState.Loaded(list(folder))
            } catch (_: NutException.NotFound) {
                ListState.Failed(ErrorText(R.string.error_remote_folder_missing))
            } catch (e: NutException) {
                ListState.Failed(e.toPairErrorText())
            }
        }
    }

    private suspend fun list(folder: String): List<String> =
        core.get().listRemoteFolder(accountId, folder)
            .filter { it.kind == RemoteEntryKind.FOLDER }
            .map { it.path.trimEnd('/').substringAfterLast('/') }
            .sortedWith(String.CASE_INSENSITIVE_ORDER)

    fun openChild(name: String) = open(child(name))

    /** Goes to the parent folder; false if this is the top one. */
    fun up(): Boolean {
        if (path == "/") return false
        open(path.substringBeforeLast('/').ifEmpty { "/" })
        return true
    }

    /** Creates a folder in the current one and opens it. */
    fun create(name: String) {
        val folder = child(name.trim())
        createError = null
        work?.cancel()
        work = scope.launch {
            try {
                core.get().createRemoteFolder(accountId, folder)
                open(folder)
            } catch (e: NutException) {
                createError = e.toPairErrorText()
            }
        }
    }

    fun dismissError() {
        createError = null
    }

    private fun child(name: String) = "${path.trimEnd('/')}/$name"

    companion object {
        fun isValidName(name: String) =
            name.isNotBlank() && '/' !in name && name.trim() != "." && name.trim() != ".."
    }
}
