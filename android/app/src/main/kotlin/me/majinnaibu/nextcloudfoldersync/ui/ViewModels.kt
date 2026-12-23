package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.CreationExtras
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.FolderSyncApp
import me.majinnaibu.nextcloudfoldersync.data.Settings
import me.majinnaibu.nextcloudfoldersync.data.SyncCore
import me.majinnaibu.nextcloudfoldersync.data.ThemeMode
import uniffi.mobile_ffi.Account
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.NutCore
import uniffi.mobile_ffi.NutException

/** A list that is loaded from the core. */
sealed interface ListState<out T> {
    data object Loading : ListState<Nothing>
    data class Loaded<T>(val items: List<T>) : ListState<T>
    data class Failed(val message: String) : ListState<Nothing>
}

abstract class ListViewModel<T>(
    private val core: SyncCore,
    private val load: suspend NutCore.() -> List<T>,
) : ViewModel() {
    private val _state = MutableStateFlow<ListState<T>>(ListState.Loading)
    val state: StateFlow<ListState<T>> = _state.asStateFlow()

    fun refresh() {
        viewModelScope.launch {
            _state.value = try {
                ListState.Loaded(core.get().load())
            } catch (e: NutException) {
                ListState.Failed(e.message.orEmpty())
            }
        }
    }
}

class FoldersViewModel(core: SyncCore) : ListViewModel<FolderPair>(core, { listPairs() })

class AccountsViewModel(core: SyncCore) : ListViewModel<Account>(core, { listAccounts() })

class SettingsViewModel(private val settings: Settings) : ViewModel() {
    /** Null until it has been read. */
    val themeMode: StateFlow<ThemeMode?> =
        settings.themeMode.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    fun setThemeMode(mode: ThemeMode) {
        viewModelScope.launch { settings.setThemeMode(mode) }
    }
}

val AppViewModelFactory = viewModelFactory {
    initializer { FoldersViewModel(app().core) }
    initializer { AccountsViewModel(app().core) }
    initializer { SettingsViewModel(app().settings) }
}

private fun CreationExtras.app() = this[APPLICATION_KEY] as FolderSyncApp
