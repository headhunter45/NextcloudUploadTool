package me.majinnaibu.nextcloudfoldersync.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import me.majinnaibu.nextcloudfoldersync.R
import me.majinnaibu.nextcloudfoldersync.background.isInstant
import me.majinnaibu.nextcloudfoldersync.data.SyncProgress
import uniffi.mobile_ffi.SyncRun

@Composable
fun PairDetailsScreen(
    onEdit: () -> Unit,
    onPreview: () -> Unit,
    onConflicts: () -> Unit,
    viewModel: PairDetailsViewModel = viewModel(factory = AppViewModelFactory),
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    val details by viewModel.details.collectAsStateWithLifecycle()
    val progress by viewModel.progress.collectAsStateWithLifecycle(null)
    val error by viewModel.error.collectAsStateWithLifecycle()

    error?.let {
        Text(it.text(), Modifier.padding(16.dp), color = MaterialTheme.colorScheme.error)
        return
    }
    val (item, runs) = details ?: return
    LazyColumn(Modifier.fillMaxSize()) {
        item {
            Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp)) {
                Text(item.title(), style = MaterialTheme.typography.headlineSmall)
                Text("${remoteFolderName(item.pair.remoteRoot)} · ${item.pair.accountId}")
                Text(stringResource(item.pair.mode.label))
                Text(
                    if (item.pair.enabled) {
                        stringResource(
                            if (item.pair.isInstant) R.string.automatic_instant else R.string.automatic,
                            intervalText(item.pair.intervalMinutes.toInt()),
                        )
                    } else {
                        stringResource(R.string.folder_paused)
                    },
                )
                PairProblems(item)
                progress?.let { ProgressText(it) } ?: StatusText(item.status)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val running = progress
                    if (running != null) {
                        OutlinedButton(
                            viewModel::cancel,
                            enabled = running.stage != SyncProgress.Stage.STOPPING,
                        ) { Text(stringResource(R.string.cancel_sync)) }
                    } else {
                        Button(viewModel::sync) { Text(stringResource(R.string.sync_now)) }
                        OutlinedButton(onPreview) { Text(stringResource(R.string.preview)) }
                    }
                    TextButton(onEdit) { Text(stringResource(R.string.edit)) }
                }
                if (item.status.openConflicts.isNotEmpty()) {
                    Button(onConflicts) { Text(stringResource(R.string.conflicts_resolve)) }
                }
            }
            HorizontalDivider()
            Text(
                stringResource(R.string.history),
                Modifier.padding(start = 16.dp, top = 16.dp, end = 16.dp),
                color = MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.titleSmall,
            )
            if (runs.isEmpty()) Text(stringResource(R.string.never_synced), Modifier.padding(16.dp))
        }
        items(runs, key = { it.id }) { RunRow(it) }
    }
}

/** A past sync; tapping one with more to say shows the details. */
@Composable
private fun RunRow(run: SyncRun) {
    var open by rememberSaveable { mutableStateOf(false) }
    val hasDetails = run.failure != null || run.errors.isNotEmpty() || run.skipped.isNotEmpty() ||
        run.conflictCopies.isNotEmpty()
    ListItem(
        headlineContent = {
            Text(
                run.result(),
                color = if (run.hasProblem) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        },
        supportingContent = {
            Column(Modifier.fillMaxWidth()) {
                Text(dateTime(LocalContext.current, run.startedAt))
                run.changes()?.let { Text(it) }
                if (open) {
                    RunDetails(run)
                } else if (hasDetails) {
                    Text(stringResource(R.string.show_details), color = MaterialTheme.colorScheme.primary)
                }
            }
        },
        modifier = if (hasDetails) Modifier.clickable { open = !open } else Modifier,
    )
}

@Composable
private fun RunDetails(run: SyncRun) {
    Column(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
        run.failure?.let { Text(it.message) }
        for (error in run.errors) Text("${error.path}\n${error.message}")
        val hidden = run.errorCount.toInt() - run.errors.size
        if (hidden > 0) Text(stringResource(R.string.run_more_errors, hidden))
        if (run.skipped.isNotEmpty()) {
            Text(stringResource(R.string.run_skipped, run.skipped.joinToString("\n") { it.path }))
        }
        if (run.conflictCopies.isNotEmpty()) {
            Text(stringResource(R.string.run_copies, run.conflictCopies.joinToString("\n")))
        }
    }
}
