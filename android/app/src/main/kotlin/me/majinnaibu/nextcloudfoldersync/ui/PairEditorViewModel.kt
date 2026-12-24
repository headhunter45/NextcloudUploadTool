package me.majinnaibu.nextcloudfoldersync.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import java.io.Serializable
import java.util.UUID
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.background.BackgroundWork
import me.majinnaibu.nextcloudfoldersync.data.DeviceFolders
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.formatFilters
import me.majinnaibu.nextcloudfoldersync.data.parseFilters
import uniffi.mobile_ffi.Account
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.DeletePolicy
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException
import uniffi.mobile_ffi.SyncMode

/** What the user has entered. Serializable, so that it outlives the app's process. */
data class PairForm(
    val id: String = UUID.randomUUID().toString(),
    /** Empty until chosen, like the two folders. */
    val accountId: String = "",
    val localRoot: String = "",
    val remoteRoot: String = "",
    val mode: SyncMode = SyncMode.TWO_WAY,
    val propagateDeletes: Boolean = true,
    val conflictPolicy: ConflictPolicy = ConflictPolicy.KEEP_BOTH,
    val filters: String = "",
    val useDefaultFilters: Boolean = true,
    val enabled: Boolean = true,
    val intervalMinutes: Int = 60,
    val instant: Boolean = false,
    val wifiOnly: Boolean = true,
    val chargingOnly: Boolean = false,
) : Serializable {
    constructor(pair: FolderPair) : this(
        id = pair.id,
        accountId = pair.accountId,
        localRoot = pair.localRoot,
        remoteRoot = pair.remoteRoot,
        mode = pair.mode,
        propagateDeletes = pair.deletePolicy == DeletePolicy.PROPAGATE,
        conflictPolicy = pair.conflictPolicy,
        filters = formatFilters(pair.filters),
        useDefaultFilters = pair.useDefaultFilters,
        enabled = pair.enabled,
        intervalMinutes = pair.intervalMinutes.toInt(),
        instant = pair.instant,
        wifiOnly = pair.wifiOnly,
        chargingOnly = pair.chargingOnly,
    )

    val isComplete get() = accountId.isNotEmpty() && localRoot.isNotEmpty() && remoteRoot.isNotEmpty()

    fun toPair() = FolderPair(
        id = id,
        accountId = accountId,
        localRoot = localRoot,
        remoteRoot = remoteRoot,
        mode = mode,
        deletePolicy = if (propagateDeletes) DeletePolicy.PROPAGATE else DeletePolicy.NEVER,
        conflictPolicy = conflictPolicy,
        filters = parseFilters(filters),
        useDefaultFilters = useDefaultFilters,
        enabled = enabled,
        intervalMinutes = intervalMinutes.toUInt(),
        instant = instant,
        wifiOnly = wifiOnly,
        chargingOnly = chargingOnly,
    )
}

/** Adds a folder pair, or edits the one whose id is saved as [PAIR_ID]. */
class PairEditorViewModel(
    private val core: SyncCore,
    private val folders: DeviceFolders,
    private val background: BackgroundWork,
    private val saved: SavedStateHandle,
) : ViewModel() {
    /** Null until it has been loaded. */
    var form: PairForm? by mutableStateOf(saved[FORM])
        private set
    var accounts: List<Account> by mutableStateOf(emptyList())
        private set

    /** What to call the chosen device folder; null if it cannot be used. */
    var localName: String? by mutableStateOf(null)
        private set
    var saving by mutableStateOf(false)
        private set
    var error: ErrorText? by mutableStateOf(null)
        private set

    /** The Nextcloud folder being chosen, while the user is doing that. */
    var browser: RemoteBrowser? by mutableStateOf(null)
        private set

    private val _done = Channel<Unit>(Channel.BUFFERED)

    /** Emits when the pair has been saved. */
    val done: Flow<Unit> = _done.receiveAsFlow()

    /** Loads the accounts, again when the user returns from adding one. */
    fun refresh() {
        viewModelScope.launch {
            try {
                val core = core.get()
                accounts = core.listAccounts()
                val current = form ?: load(core)
                val preferred = accounts.find { it.isDefault } ?: accounts.firstOrNull()
                if (current.accountId.isEmpty() && preferred != null) {
                    change(current.copy(accountId = preferred.id))
                } else {
                    change(current)
                }
                if (current.accountId.isNotEmpty() && accounts.none { it.id == current.accountId }) {
                    error = ErrorText(R.string.error_account_missing)
                }
                updateLocalName()
            } catch (e: NutException) {
                error = e.toPairErrorText()
            }
        }
    }

    private suspend fun load(core: NutCore): PairForm {
        val id = saved.get<String>(PAIR_ID).orEmpty()
        return if (id.isEmpty()) {
            PairForm()
        } else {
            PairForm(core.getPair(id) ?: throw NutException.UnknownPair(id))
        }
    }

    fun change(value: PairForm) {
        form = value
        saved[FORM] = value
        error = null
    }

    fun chooseAccount(id: String) {
        val form = form ?: return
        // A folder on one server means nothing on another.
        if (id != form.accountId) change(form.copy(accountId = id, remoteRoot = ""))
    }

    fun chooseLocalFolder(uri: String) {
        try {
            folders.keepAccess(uri)
        } catch (e: SecurityException) {
            error = ErrorText(R.string.error_folder_access, e.message)
            return
        }
        change((form ?: return).copy(localRoot = uri))
        viewModelScope.launch { updateLocalName() }
    }

    private suspend fun updateLocalName() {
        val uri = form?.localRoot.orEmpty()
        localName = if (uri.isEmpty()) null else folders.name(uri)
    }

    fun browseRemote() {
        val form = form ?: return
        if (form.accountId.isEmpty()) return
        browser = RemoteBrowser(core, form.accountId, viewModelScope).also {
            it.open(form.remoteRoot.ifEmpty { "/" })
        }
    }

    fun chooseRemoteFolder(path: String) {
        change((form ?: return).copy(remoteRoot = path))
        closeBrowser()
    }

    fun closeBrowser() {
        browser = null
    }

    fun save() {
        val form = form ?: return
        if (saving || !form.isComplete) return
        saving = true
        error = null
        viewModelScope.launch {
            try {
                val core = core.get()
                core.savePair(form.toPair())
                folders.releaseUnused(core)
                background.schedule(core.listPairs())
                _done.send(Unit)
            } catch (e: NutException) {
                error = e.toPairErrorText()
            } finally {
                saving = false
            }
        }
    }

    private companion object {
        const val FORM = "form"
    }
}

/** Gives up access to folders that no pair uses any more. */
suspend fun DeviceFolders.releaseUnused(core: NutCore) =
    releaseAllExcept(core.listPairs().map { it.localRoot }.toSet())
