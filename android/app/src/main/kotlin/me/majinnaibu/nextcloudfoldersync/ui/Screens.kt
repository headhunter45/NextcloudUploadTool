package me.majinnaibu.nextcloudfoldersync.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.ThemeMode

@Composable
fun FoldersScreen(viewModel: FoldersViewModel = viewModel(factory = AppViewModelFactory)) {
    ListScreen(viewModel, R.string.folders_empty) { pair ->
        ListItem(headlineContent = { Text(pair.remoteRoot) }, supportingContent = { Text(pair.accountId) })
    }
}

@Composable
fun AccountsScreen(viewModel: AccountsViewModel = viewModel(factory = AppViewModelFactory)) {
    ListScreen(viewModel, R.string.accounts_empty) { account ->
        ListItem(
            headlineContent = { Text(account.label ?: account.username) },
            supportingContent = { Text(account.serverUrl) },
        )
    }
}

@Composable
private fun <T> ListScreen(
    viewModel: ListViewModel<T>,
    @StringRes emptyText: Int,
    item: @Composable (T) -> Unit,
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    val state by viewModel.state.collectAsStateWithLifecycle()
    when (val current = state) {
        ListState.Loading -> Centered { CircularProgressIndicator() }
        is ListState.Failed -> Message(stringResource(R.string.error_loading, current.message))
        is ListState.Loaded ->
            if (current.items.isEmpty()) {
                Message(stringResource(emptyText))
            } else {
                LazyColumn(Modifier.fillMaxSize()) { items(current.items) { item(it) } }
            }
    }
}

@Composable
private fun Message(text: String) = Centered { Text(text, textAlign = TextAlign.Center) }

@Composable
private fun Centered(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) { content() }
}

@Composable
fun SettingsScreen(viewModel: SettingsViewModel) {
    val selected by viewModel.themeMode.collectAsStateWithLifecycle()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Text(
            stringResource(R.string.settings_theme),
            Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            color = MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.titleSmall,
        )
        Column(Modifier.selectableGroup()) {
            for (mode in ThemeMode.entries) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .selectable(
                            selected = mode == selected,
                            role = Role.RadioButton,
                            onClick = { viewModel.setThemeMode(mode) },
                        )
                        .padding(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = mode == selected, onClick = null)
                    Text(stringResource(mode.label), Modifier.padding(start = 16.dp))
                }
            }
        }
        Text(
            stringResource(R.string.settings_version, appVersion()),
            Modifier.padding(16.dp),
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

private val ThemeMode.label: Int
    @StringRes get() = when (this) {
        ThemeMode.SYSTEM -> R.string.theme_system
        ThemeMode.LIGHT -> R.string.theme_light
        ThemeMode.DARK -> R.string.theme_dark
    }

@Composable
private fun appVersion(): String {
    val context = LocalContext.current
    return context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
}
