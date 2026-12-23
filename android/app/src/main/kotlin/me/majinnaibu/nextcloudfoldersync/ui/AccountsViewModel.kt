package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import uniffi.mobile_ffi.Account
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException

/** Whether an account can be used right now. */
enum class Connection { CHECKING, CONNECTED, MAINTENANCE, OFFLINE, LOGIN_NEEDED, ERROR }

data class AccountItem(val account: Account, val connection: Connection)

class AccountsViewModel(private val core: SyncCore) : ViewModel() {
    private val _state = MutableStateFlow<ListState<AccountItem>>(ListState.Loading)
    val state: StateFlow<ListState<AccountItem>> = _state.asStateFlow()

    private var work: Job? = null
    private var checks: Job? = null

    /** Reloads the accounts and checks each one's connection. */
    fun refresh() = change {}

    fun setDefault(id: String) = change { setDefaultAccount(id) }

    fun remove(id: String) = change { removeAccount(id) }

    private fun change(action: suspend NutCore.() -> Unit) {
        val previous = work
        work = viewModelScope.launch {
            // An earlier check is out of date, but an earlier change must finish.
            checks?.cancel()
            previous?.join()
            try {
                val core = core.get()
                core.action()
                show(core.listAccounts())
                checks = viewModelScope.launch { checkAll(core) }
            } catch (e: NutException) {
                _state.value = ListState.Failed(e.toErrorText())
            }
        }
    }

    /** Keeps the known connection of accounts that were listed before. */
    private fun show(accounts: List<Account>) {
        val known = (_state.value as? ListState.Loaded)?.items.orEmpty()
            .associate { it.account.id to it.connection }
        _state.value = ListState.Loaded(
            accounts.map { AccountItem(it, known[it.id] ?: Connection.CHECKING) },
        )
    }

    private suspend fun checkAll(core: NutCore) = coroutineScope {
        for (item in (_state.value as? ListState.Loaded)?.items.orEmpty()) {
            launch {
                val connection = core.check(item.account.id)
                _state.update { state ->
                    if (state !is ListState.Loaded) return@update state
                    ListState.Loaded(
                        state.items.map {
                            if (it.account.id == item.account.id) it.copy(connection = connection) else it
                        },
                    )
                }
            }
        }
    }

    private suspend fun NutCore.check(id: String): Connection = try {
        if (testAccount(id).maintenance) Connection.MAINTENANCE else Connection.CONNECTED
    } catch (_: NutException.Network) {
        Connection.OFFLINE
    } catch (_: NutException.Unauthorized) {
        Connection.LOGIN_NEEDED
    } catch (_: NutException.SecretStore) {
        // The password is gone or unreadable; logging in stores a new one.
        Connection.LOGIN_NEEDED
    } catch (_: NutException) {
        Connection.ERROR
    }
}
