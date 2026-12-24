package me.majinnaibu.nextcloudfoldersync.data

import android.content.Context
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

private val Context.dataStore by preferencesDataStore("settings")

enum class ThemeMode {
    SYSTEM, LIGHT, DARK;

    companion object {
        /** The mode saved as [name]; [SYSTEM] if there is none or it is unknown. */
        fun parse(name: String?): ThemeMode = entries.find { it.name == name } ?: SYSTEM
    }
}

/** The user's settings. Never put secrets here. */
class Settings(private val context: Context) {
    val themeMode: Flow<ThemeMode> = context.dataStore.data.map { ThemeMode.parse(it[THEME_MODE]) }

    suspend fun setThemeMode(mode: ThemeMode) {
        context.dataStore.edit { it[THEME_MODE] = mode.name }
    }

    /** Whether to notify about failed syncs and conflicts. */
    val notifyProblems: Flow<Boolean> = context.dataStore.data.map { it[NOTIFY_PROBLEMS] ?: true }

    suspend fun setNotifyProblems(notify: Boolean) {
        context.dataStore.edit { it[NOTIFY_PROBLEMS] = notify }
    }

    /** Whether the user has been asked for the permission to show notifications. */
    val askedToNotify: Flow<Boolean> = context.dataStore.data.map { it[ASKED_TO_NOTIFY] ?: false }

    suspend fun setAskedToNotify() {
        context.dataStore.edit { it[ASKED_TO_NOTIFY] = true }
    }

    private companion object {
        val NOTIFY_PROBLEMS = booleanPreferencesKey("notify_problems")
        val ASKED_TO_NOTIFY = booleanPreferencesKey("asked_to_notify")
        val THEME_MODE = stringPreferencesKey("theme_mode")
    }
}
