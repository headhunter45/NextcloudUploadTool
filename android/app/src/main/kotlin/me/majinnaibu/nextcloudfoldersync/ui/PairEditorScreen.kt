package me.majinnaibu.nextcloudfoldersync.ui

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.background.uploads
import uniffi.mobile_ffi.ConflictPolicy
import uniffi.mobile_ffi.SyncMode

@Composable
fun PairEditorScreen(
    onAddAccount: () -> Unit,
    onSaved: () -> Unit,
    viewModel: PairEditorViewModel = viewModel(factory = AppViewModelFactory),
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    LaunchedEffect(viewModel) { viewModel.done.collect { onSaved() } }

    var noPicker by rememberSaveable { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(OpenDocumentTree()) { uri: Uri? ->
        uri?.let { viewModel.chooseLocalFolder(it.toString()) }
    }

    val form = viewModel.form
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).imePadding()) {
        if (form != null && viewModel.accounts.isEmpty() && viewModel.error == null) {
            Column(Modifier.padding(16.dp), Arrangement.spacedBy(16.dp)) {
                Text(stringResource(R.string.pair_no_account))
                Button(onAddAccount) { Text(stringResource(R.string.add_account)) }
            }
        } else if (form != null) {
            Form(
                viewModel,
                form,
                onPickLocal = {
                    try {
                        picker.launch(form.localRoot.takeIf { it.isNotEmpty() }?.let(Uri::parse))
                    } catch (_: ActivityNotFoundException) {
                        noPicker = true
                    }
                },
            )
        }
        val error = viewModel.error ?: if (noPicker) ErrorText(R.string.error_no_picker) else null
        error?.let {
            Text(it.text(), Modifier.padding(16.dp), color = MaterialTheme.colorScheme.error)
        }
        if (form != null && viewModel.accounts.isNotEmpty()) {
            Button(
                viewModel::save,
                Modifier.padding(16.dp),
                enabled = form.isComplete && !viewModel.saving,
            ) { Text(stringResource(R.string.save)) }
        }
    }

    viewModel.browser?.let {
        RemoteBrowserDialog(it, onChoose = viewModel::chooseRemoteFolder, onDismiss = viewModel::closeBrowser)
    }
}

@Composable
private fun Form(viewModel: PairEditorViewModel, form: PairForm, onPickLocal: () -> Unit) {
    val choose = stringResource(R.string.pair_choose)
    if (viewModel.accounts.size > 1 || viewModel.accounts.none { it.id == form.accountId }) {
        ChoiceRow(
            R.string.pair_account,
            viewModel.accounts.map { it.id },
            form.accountId,
            { it.ifEmpty { choose } },
            onSelect = viewModel::chooseAccount,
        )
    }
    Setting(
        R.string.pair_local,
        when {
            form.localRoot.isEmpty() -> choose
            else -> viewModel.localName ?: stringResource(R.string.error_folder_access)
        },
        onPickLocal,
    )
    Setting(
        R.string.pair_remote,
        if (form.remoteRoot.isEmpty()) choose else remoteFolderName(form.remoteRoot),
        viewModel::browseRemote,
    )
    ChoiceRow(
        R.string.pair_mode,
        SyncMode.entries,
        form.mode,
        { stringResource(it.label) },
        { stringResource(it.description) },
    ) { viewModel.change(form.copy(mode = it)) }
    SwitchRow(R.string.pair_deletes, form.propagateDeletes, stringResource(form.mode.deletes)) {
        viewModel.change(form.copy(propagateDeletes = it))
    }
    // The mirror modes have a side that always wins.
    if (form.mode != SyncMode.UPLOAD_MIRROR && form.mode != SyncMode.DOWNLOAD_MIRROR) {
        ChoiceRow(
            R.string.pair_conflicts,
            ConflictPolicy.entries,
            form.conflictPolicy,
            { stringResource(it.label) },
        ) { viewModel.change(form.copy(conflictPolicy = it)) }
    }
    SwitchRow(R.string.pair_enabled, form.enabled) { viewModel.change(form.copy(enabled = it)) }
    if (form.enabled) {
        ChoiceRow(
            R.string.pair_interval,
            (INTERVALS + form.intervalMinutes).distinct().sorted(),
            form.intervalMinutes,
            { intervalText(it) },
        ) { viewModel.change(form.copy(intervalMinutes = it)) }
        if (form.mode.uploads) {
            SwitchRow(R.string.pair_instant, form.instant, stringResource(R.string.pair_instant_text)) {
                viewModel.change(form.copy(instant = it))
            }
        }
        SwitchRow(R.string.pair_wifi, form.wifiOnly) { viewModel.change(form.copy(wifiOnly = it)) }
        SwitchRow(R.string.pair_charging, form.chargingOnly) {
            viewModel.change(form.copy(chargingOnly = it))
        }
    }
    SwitchRow(
        R.string.pair_default_filters,
        form.useDefaultFilters,
        stringResource(R.string.pair_default_filters_text),
    ) { viewModel.change(form.copy(useDefaultFilters = it)) }
    OutlinedTextField(
        form.filters,
        { viewModel.change(form.copy(filters = it)) },
        Modifier.fillMaxWidth().padding(16.dp),
        label = { Text(stringResource(R.string.pair_filters)) },
        supportingText = { Text(stringResource(R.string.pair_filters_help)) },
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
        ),
    )
}

@Composable
private fun Setting(@StringRes title: Int, value: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = { Text(value) },
        modifier = Modifier.clickable(onClick = onClick),
    )
}

/** In minutes. Android allows no less than a quarter of an hour. */
private val INTERVALS = listOf(15, 30, 60, 3 * 60, 6 * 60, 12 * 60, 24 * 60)

@Composable
fun SwitchRow(
    @StringRes title: Int,
    checked: Boolean,
    description: String? = null,
    onChange: (Boolean) -> Unit,
) {
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = description?.let { { Text(it) } },
        trailingContent = { Switch(checked, onCheckedChange = null) },
        modifier = Modifier.toggleable(checked, role = Role.Switch, onValueChange = onChange),
    )
}

/** Shows the selected option, and all of them in a dialog when tapped. */
@Composable
private fun <T> ChoiceRow(
    @StringRes title: Int,
    options: List<T>,
    selected: T,
    label: @Composable (T) -> String,
    description: (@Composable (T) -> String)? = null,
    onSelect: (T) -> Unit,
) {
    var open by rememberSaveable { mutableStateOf(false) }
    Setting(title, label(selected)) { open = true }
    if (!open) return
    AlertDialog(
        onDismissRequest = { open = false },
        title = { Text(stringResource(title)) },
        text = {
            Column(Modifier.selectableGroup().verticalScroll(rememberScrollState())) {
                for (option in options) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .selectable(
                                selected = option == selected,
                                role = Role.RadioButton,
                                onClick = {
                                    open = false
                                    onSelect(option)
                                },
                            )
                            .padding(vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = option == selected, onClick = null)
                        Column(Modifier.padding(start = 16.dp)) {
                            Text(label(option), style = MaterialTheme.typography.bodyLarge)
                            description?.let {
                                Text(it(option), style = MaterialTheme.typography.bodyMedium)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton({ open = false }) { Text(stringResource(R.string.cancel)) }
        },
    )
}

val SyncMode.label: Int
    @StringRes get() = when (this) {
        SyncMode.TWO_WAY -> R.string.mode_two_way
        SyncMode.UPLOAD_ONLY -> R.string.mode_upload
        SyncMode.DOWNLOAD_ONLY -> R.string.mode_download
        SyncMode.UPLOAD_MIRROR -> R.string.mode_upload_mirror
        SyncMode.DOWNLOAD_MIRROR -> R.string.mode_download_mirror
    }

private val SyncMode.description: Int
    @StringRes get() = when (this) {
        SyncMode.TWO_WAY -> R.string.mode_two_way_text
        SyncMode.UPLOAD_ONLY -> R.string.mode_upload_text
        SyncMode.DOWNLOAD_ONLY -> R.string.mode_download_text
        SyncMode.UPLOAD_MIRROR -> R.string.mode_upload_mirror_text
        SyncMode.DOWNLOAD_MIRROR -> R.string.mode_download_mirror_text
    }

private val SyncMode.deletes: Int
    @StringRes get() = when (this) {
        SyncMode.TWO_WAY -> R.string.deletes_two_way
        SyncMode.UPLOAD_ONLY -> R.string.deletes_upload
        SyncMode.DOWNLOAD_ONLY -> R.string.deletes_download
        SyncMode.UPLOAD_MIRROR -> R.string.deletes_upload_mirror
        SyncMode.DOWNLOAD_MIRROR -> R.string.deletes_download_mirror
    }

private val ConflictPolicy.label: Int
    @StringRes get() = when (this) {
        ConflictPolicy.KEEP_BOTH -> R.string.conflict_keep_both
        ConflictPolicy.PREFER_LOCAL -> R.string.conflict_prefer_local
        ConflictPolicy.PREFER_REMOTE -> R.string.conflict_prefer_remote
        ConflictPolicy.NEWEST_WINS -> R.string.conflict_newest
        ConflictPolicy.DEFER -> R.string.conflict_ask
    }
