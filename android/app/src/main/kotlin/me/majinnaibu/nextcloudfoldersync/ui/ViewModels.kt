package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.createSavedStateHandle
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
import uniffi.mobile_ffi.FolderPair
import uniffi.mobile_ffi.NutException

/** A list that is loaded from the core. */
sealed interface ListState<out T> {
    data object Loading : ListState<Nothing>
    data class Loaded<T>(val items: List<T>) : ListState<T>
    data class Failed(val error: ErrorText) : ListState<Nothing>
}

class FoldersViewModel(private val core: SyncCore) : ViewModel() {
    private val _state = MutableStateFlow<ListState<FolderPair>>(ListState.Loading)
    val state: StateFlow<ListState<FolderPair>> = _state.asStateFlow()

    fun refresh() {
        viewModelScope.launch {
            _state.value = try {
                ListState.Loaded(core.get().listPairs())
            } catch (e: NutException) {
                ListState.Failed(e.toErrorText())
            }
        }
    }
}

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
    initializer { AddAccountViewModel(app().core, createSavedStateHandle()) }
    initializer { SettingsViewModel(app().settings) }
}

private fun CreationExtras.app() = this[APPLICATION_KEY] as FolderSyncApp
