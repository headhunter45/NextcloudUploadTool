package me.majinnaibu.nextcloudfoldersync.ui

import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import uniffi.mobile_ffi.ConflictKind
import uniffi.mobile_ffi.FileVersion
import uniffi.mobile_ffi.OpenConflict
import uniffi.mobile_ffi.Resolution

@Composable
fun ConflictsScreen(
    onApplied: () -> Unit,
    viewModel: ConflictsViewModel = viewModel(factory = AppViewModelFactory),
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    val state by viewModel.state.collectAsStateWithLifecycle()
    val choices by viewModel.choices.collectAsStateWithLifecycle()

    ListContent(state, R.string.conflicts_empty) { conflicts ->
        Column(Modifier.fillMaxSize()) {
            LazyColumn(Modifier.weight(1f)) {
                items(conflicts, key = { it.path }) { conflict ->
                    ConflictItem(conflict, choices[conflict]) { viewModel.choose(conflict, it) }
                    HorizontalDivider()
                }
            }
            Button(
                {
                    viewModel.apply()
                    onApplied()
                },
                Modifier.fillMaxWidth().padding(16.dp),
                enabled = choices.isNotEmpty(),
            ) { Text(stringResource(R.string.conflicts_apply)) }
        }
    }
}

@Composable
private fun ConflictItem(
    conflict: OpenConflict,
    choice: Resolution?,
    onChoose: (Resolution) -> Unit,
) {
    Column(Modifier.padding(16.dp).selectableGroup(), Arrangement.spacedBy(4.dp)) {
        Text(conflict.path, style = MaterialTheme.typography.titleMedium)
        Text(stringResource(conflict.kind.label))
        if (conflict.kind != ConflictKind.TYPE_MISMATCH) {
            Text(stringResource(R.string.conflict_local_version, version(conflict.local)))
            Text(stringResource(R.string.conflict_remote_version, version(conflict.remote)))
        }
        for (resolution in conflict.kind.resolutions) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .selectable(
                        selected = resolution == choice,
                        role = Role.RadioButton,
                        onClick = { onChoose(resolution) },
                    )
                    .padding(vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = resolution == choice, onClick = null)
                Text(stringResource(resolution.label(conflict.kind)), Modifier.padding(start = 16.dp))
            }
        }
    }
}

@Composable
private fun version(version: FileVersion?): String {
    if (version == null) return stringResource(R.string.conflict_deleted)
    val context = LocalContext.current
    val size = Formatter.formatShortFileSize(context, version.size.toLong())
    return listOfNotNull(size, version.mtime?.let { dateTime(context, it) }).joinToString(", ")
}

private val ConflictKind.label: Int
    @StringRes get() = when (this) {
        ConflictKind.BOTH_CREATED -> R.string.conflict_both_created
        ConflictKind.BOTH_MODIFIED -> R.string.conflict_both_modified
        ConflictKind.LOCAL_MODIFIED_REMOTE_DELETED -> R.string.conflict_remote_deleted
        ConflictKind.LOCAL_DELETED_REMOTE_MODIFIED -> R.string.conflict_local_deleted
        ConflictKind.TYPE_MISMATCH -> R.string.conflict_type_mismatch
    }

@StringRes
private fun Resolution.label(kind: ConflictKind): Int = when {
    kind == ConflictKind.LOCAL_MODIFIED_REMOTE_DELETED && this == Resolution.USE_REMOTE ->
        R.string.resolve_delete_local
    kind == ConflictKind.LOCAL_DELETED_REMOTE_MODIFIED && this == Resolution.USE_LOCAL ->
        R.string.resolve_delete_remote
    kind == ConflictKind.LOCAL_MODIFIED_REMOTE_DELETED -> R.string.resolve_upload_again
    kind == ConflictKind.LOCAL_DELETED_REMOTE_MODIFIED -> R.string.resolve_download_again
    this == Resolution.USE_LOCAL -> R.string.conflict_prefer_local
    this == Resolution.USE_REMOTE -> R.string.conflict_prefer_remote
    else -> R.string.conflict_keep_both
}
