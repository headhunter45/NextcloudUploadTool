package me.majinnaibu.nextcloudfoldersync.data

import android.content.Context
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

    private companion object {
        val THEME_MODE = stringPreferencesKey("theme_mode")
    }
}
