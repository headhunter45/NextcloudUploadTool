package me.majinnaibu.nextcloudfoldersync.ui

import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import me.majinnaibu.nextcloudfoldersync.data.ThemeMode

private val LightColors = lightColorScheme(primary = Color(0xFF2E7D6B))
private val DarkColors = darkColorScheme(primary = Color(0xFF8FD5C1))

/** Uses the wallpaper's colors where Android provides them (12 and later). */
@Composable
fun FolderSyncTheme(mode: ThemeMode, content: @Composable () -> Unit) {
    val dark = when (mode) {
        ThemeMode.SYSTEM -> isSystemInDarkTheme()
        ThemeMode.LIGHT -> false
        ThemeMode.DARK -> true
    }
    val context = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> DarkColors
        else -> LightColors
    }

    // The status bar icons must contrast with the app's theme, not the device's.
    val activity = LocalActivity.current as? ComponentActivity
    LaunchedEffect(dark, activity) {
        val clear = Color.Transparent.toArgb()
        activity?.enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(clear, clear) { dark },
        )
    }

    MaterialTheme(colorScheme = colors, content = content)
}
