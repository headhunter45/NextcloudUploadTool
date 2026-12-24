package me.majinnaibu.nextcloudfoldersync.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.createSavedStateHandle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.CreationExtras
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import me.majinnaibu.nextcloudfoldersync.FolderSyncApp
import me.majinnaibu.nextcloudfoldersync.data.Settings
import me.majinnaibu.nextcloudfoldersync.data.ThemeMode

/** A list that is loaded from the core. */
sealed interface ListState<out T> {
    data object Loading : ListState<Nothing>
    data class Loaded<T>(val items: List<T>) : ListState<T>
    data class Failed(val error: ErrorText) : ListState<Nothing>
}

class SettingsViewModel(private val settings: Settings) : ViewModel() {
    /** Null until it has been read. */
    val themeMode: StateFlow<ThemeMode?> =
        settings.themeMode.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    fun setThemeMode(mode: ThemeMode) {
        viewModelScope.launch { settings.setThemeMode(mode) }
    }

    /** Null until it has been read. */
    val notifyProblems: StateFlow<Boolean?> =
        settings.notifyProblems.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    fun setNotifyProblems(notify: Boolean) {
        viewModelScope.launch { settings.setNotifyProblems(notify) }
    }

    /** Null until it has been read. */
    val askedToNotify: StateFlow<Boolean?> =
        settings.askedToNotify.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    fun setAskedToNotify() {
        viewModelScope.launch { settings.setAskedToNotify() }
    }
}

val AppViewModelFactory = viewModelFactory {
    initializer { FoldersViewModel(app().core, app().folders, app().syncs, app().background) }
    initializer {
        PairDetailsViewModel(app().core, app().folders, app().syncs, createSavedStateHandle())
    }
    initializer { ConflictsViewModel(app().core, app().syncs, createSavedStateHandle()) }
    initializer { PreviewViewModel(app().core, app().folders, app().syncs, createSavedStateHandle()) }
    initializer {
        PairEditorViewModel(app().core, app().folders, app().background, createSavedStateHandle())
    }
    initializer { AccountsViewModel(app().core) }
    initializer { AddAccountViewModel(app().core, createSavedStateHandle()) }
    initializer { SettingsViewModel(app().settings) }
}

private fun CreationExtras.app() = this[APPLICATION_KEY] as FolderSyncApp
