package me.majinnaibu.nextcloudfoldersync.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress

/** [onEdit] gets the id of the pair to edit, or null for a new one. */
@Composable
fun FoldersScreen(
    onOpen: (id: String) -> Unit,
    onEdit: (id: String?) -> Unit,
    viewModel: FoldersViewModel = viewModel(factory = AppViewModelFactory),
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    val state by viewModel.state.collectAsStateWithLifecycle()
    val progress by viewModel.progress.collectAsStateWithLifecycle()
    val error by viewModel.error.collectAsStateWithLifecycle()
    var deleting by rememberSaveable { mutableStateOf<String?>(null) }

    if ((state as? ListState.Loaded)?.items.orEmpty().any { it.pair.enabled }) AskToNotify()

    Box(Modifier.fillMaxSize()) {
        ListContent(state, R.string.folders_empty) { items ->
            // Room to scroll the last folder out from under the button.
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                if (items.any { it.pair.enabled }) {
                    item {
                        TextButton(viewModel::syncAll, Modifier.padding(horizontal = 4.dp)) {
                            Text(stringResource(R.string.sync_all))
                        }
                    }
                }
                items(items, key = { it.pair.id }) { item ->
                    PairRow(
                        item,
                        progress[item.pair.id],
                        onOpen = { onOpen(item.pair.id) },
                        onSync = { viewModel.sync(item.pair.id) },
                        onCancel = { viewModel.cancel(item.pair.id) },
                        onEdit = { onEdit(item.pair.id) },
                        onDelete = { deleting = item.pair.id },
                    )
                }
            }
        }
        ExtendedFloatingActionButton(
            text = { Text(stringResource(R.string.add_folder)) },
            // Screen readers skip this button's text, so the icon carries the description.
            icon = { Icon(painterResource(R.drawable.ic_add), stringResource(R.string.add_folder)) },
            onClick = { onEdit(null) },
            modifier = Modifier.align(Alignment.BottomEnd).padding(16.dp),
        )
    }

    val item = (state as? ListState.Loaded)?.items?.find { it.pair.id == deleting }
    if (item != null) {
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(stringResource(R.string.delete_folder_title)) },
            text = { Text(stringResource(R.string.delete_folder_text, item.title())) },
            confirmButton = {
                TextButton({
                    viewModel.delete(item.pair.id)
                    deleting = null
                }) { Text(stringResource(R.string.stop_syncing)) }
            },
            dismissButton = {
                TextButton({ deleting = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
    error?.let {
        AlertDialog(
            onDismissRequest = viewModel::dismissError,
            text = { Text(it.text()) },
            confirmButton = {
                TextButton(viewModel::dismissError) { Text(stringResource(R.string.ok)) }
            },
        )
    }
}

@Composable
fun PairItem.title() = localName ?: remoteFolderName(pair.remoteRoot)

@Composable
fun remoteFolderName(path: String) =
    if (path == "/") stringResource(R.string.pair_all_files) else path.trim('/')

@Composable
private fun PairRow(
    item: PairItem,
    progress: SyncProgress?,
    onOpen: () -> Unit,
    onSync: () -> Unit,
    onCancel: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    val pair = item.pair
    var menuOpen by remember { mutableStateOf(false) }
    ListItem(
        overlineContent = if (pair.enabled) {
            null
        } else {
            { Text(stringResource(R.string.folder_paused)) }
        },
        headlineContent = { Text(item.title()) },
        supportingContent = {
            Column {
                Text("${remoteFolderName(pair.remoteRoot)} · ${pair.accountId}")
                PairProblems(item)
                if (progress != null) ProgressText(progress) else StatusText(item.status)
            }
        },
        trailingContent = {
            IconButton({ menuOpen = true }) {
                Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more_actions))
            }
            DropdownMenu(menuOpen, { menuOpen = false }) {
                DropdownMenuItem(
                    { Text(stringResource(if (progress == null) R.string.sync_now else R.string.cancel_sync)) },
                    onClick = {
                        menuOpen = false
                        if (progress == null) onSync() else onCancel()
                    },
                )
                DropdownMenuItem(
                    { Text(stringResource(R.string.edit)) },
                    onClick = {
                        menuOpen = false
                        onEdit()
                    },
                )
                DropdownMenuItem(
                    { Text(stringResource(R.string.stop_syncing)) },
                    onClick = {
                        menuOpen = false
                        onDelete()
                    },
                )
            }
        },
        modifier = Modifier.clickable(onClick = onOpen),
    )
}

/** What the user has to repair before the pair can be synced. */
@Composable
fun PairProblems(item: PairItem) {
    if (!item.accountExists) Problem(R.string.folder_account_missing)
    if (item.localName == null) Problem(R.string.folder_access_missing)
}

@Composable
private fun Problem(text: Int) = Text(stringResource(text), color = MaterialTheme.colorScheme.error)
