package me.majinnaibu.nextcloudfoldersync.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.clickable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.background.isExemptFromBatteryOptimization
import me.majinnaibu.nextcloudfoldersync.background.mayNotify

/** Asks once for the permission to show notifications, when there is something to tell. */
@Composable
fun AskToNotify(settings: SettingsViewModel = viewModel(factory = AppViewModelFactory)) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val context = LocalContext.current
    val asked by settings.askedToNotify.collectAsStateWithLifecycle()
    val request = rememberLauncherForActivityResult(RequestPermission()) { settings.setAskedToNotify() }
    LaunchedEffect(asked) {
        if (asked == false && !context.mayNotify()) {
            request.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

@Composable
fun NotificationSetting(settings: SettingsViewModel) {
    val context = LocalContext.current
    val wanted by settings.notifyProblems.collectAsStateWithLifecycle()
    var allowed by remember { mutableStateOf(context.mayNotify()) }
    LifecycleResumeEffect(Unit) {
        allowed = context.mayNotify()
        onPauseOrDispose {}
    }
    val request = rememberLauncherForActivityResult(RequestPermission()) { granted ->
        allowed = granted
        // Android does not ask again once the user has refused twice.
        if (!granted) context.openNotificationSettings()
    }
    SwitchRow(
        R.string.settings_notify,
        checked = wanted == true && allowed,
        description = stringResource(if (allowed) R.string.settings_notify_text else R.string.settings_notify_denied),
    ) { on ->
        settings.setNotifyProblems(on)
        if (on && !allowed && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            request.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

private fun Context.openNotificationSettings() = startActivity(
    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
)

/** Explains what an exemption from battery optimization is for before asking for it. */
@Composable
fun BatterySetting() {
    val context = LocalContext.current
    var exempt by remember { mutableStateOf(context.isExemptFromBatteryOptimization()) }
    var explaining by rememberSaveable { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        exempt = context.isExemptFromBatteryOptimization()
        onPauseOrDispose {}
    }
    ListItem(
        headlineContent = { Text(stringResource(R.string.settings_battery)) },
        supportingContent = {
            Text(stringResource(if (exempt) R.string.settings_battery_on else R.string.settings_battery_off))
        },
        modifier = Modifier.clickable { if (exempt) context.openBatterySettings() else explaining = true },
    )
    if (explaining) {
        AlertDialog(
            onDismissRequest = { explaining = false },
            title = { Text(stringResource(R.string.settings_battery)) },
            text = { Text(stringResource(R.string.settings_battery_explanation)) },
            confirmButton = {
                TextButton({
                    explaining = false
                    context.requestBatteryExemption()
                }) { Text(stringResource(R.string.continue_button)) }
            },
            dismissButton = {
                TextButton({ explaining = false }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
}

// Google Play allows this request only to apps whose main purpose suffers without it.
@SuppressLint("BatteryLife")
private fun Context.requestBatteryExemption() = try {
    startActivity(
        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", packageName, null)),
    )
} catch (_: ActivityNotFoundException) {
    openBatterySettings()
}

private fun Context.openBatterySettings() = try {
    startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
} catch (_: ActivityNotFoundException) {
    // Some devices have no such screen.
}
