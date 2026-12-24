package me.majinnaibu.nextcloudfoldersync.ui

import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.path
import uniffi.mobile_ffi.Action

@Composable
fun PreviewScreen(
    onSync: () -> Unit,
    viewModel: PreviewViewModel = viewModel(factory = AppViewModelFactory),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    ListContent(state, R.string.preview_empty) { actions ->
        Column(Modifier.fillMaxSize()) {
            LazyColumn(Modifier.weight(1f)) {
                items(actions) { ActionRow(it) }
            }
            Button(
                {
                    viewModel.sync()
                    onSync()
                },
                Modifier.fillMaxWidth().padding(16.dp),
            ) { Text(stringResource(R.string.sync_now)) }
        }
    }
}

@Composable
private fun ActionRow(action: Action) {
    val size = when (action) {
        is Action.Upload -> action.size
        is Action.Download -> action.size
        else -> null
    }?.let { Formatter.formatShortFileSize(LocalContext.current, it.toLong()) }
    val deletes = action is Action.DeleteLocal || action is Action.DeleteRemote
    ListItem(
        headlineContent = { Text(action.path) },
        supportingContent = {
            Text(
                listOfNotNull(stringResource(action.label), size).joinToString(" · "),
                color = if (deletes) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        },
    )
}

private val Action.label: Int
    @StringRes get() = when (this) {
        is Action.CreateLocalFolder -> R.string.action_create_local
        is Action.CreateRemoteFolder -> R.string.action_create_remote
        is Action.Upload -> R.string.action_upload
        is Action.Download -> R.string.action_download
        is Action.DeleteLocal -> R.string.action_delete_local
        is Action.DeleteRemote -> R.string.action_delete_remote
        is Action.Conflict -> R.string.action_conflict
        is Action.RecordState, is Action.ForgetState -> R.string.preview_empty
    }
