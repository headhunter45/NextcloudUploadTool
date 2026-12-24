package me.majinnaibu.nextcloudfoldersync.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import me.majinnaibu.nextcloudfoldersync.R

/** Lets the user choose a folder in Nextcloud. Going back leads up, and finally out. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteBrowserDialog(
    browser: RemoteBrowser,
    onChoose: (path: String) -> Unit,
    onDismiss: () -> Unit,
) {
    var creating by rememberSaveable { mutableStateOf(false) }
    val back = { if (!browser.up()) onDismiss() }

    Dialog(back, DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false)) {
        Scaffold(
            topBar = {
                TopAppBar(
                    title = {
                        Column {
                            Text(stringResource(R.string.browser_title))
                            Text(
                                remoteFolderName(browser.path),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                    },
                    navigationIcon = {
                        IconButton(back) {
                            val label = if (browser.path == "/") R.string.back else R.string.browser_up
                            Icon(painterResource(R.drawable.ic_back), stringResource(label))
                        }
                    },
                )
            },
            bottomBar = {
                Row(
                    Modifier.fillMaxWidth().padding(16.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    val loaded = browser.folders is ListState.Loaded
                    TextButton({ creating = true }, enabled = loaded) {
                        Text(stringResource(R.string.new_folder))
                    }
                    TextButton(onDismiss) { Text(stringResource(R.string.cancel)) }
                    Button({ onChoose(browser.path) }, enabled = loaded) {
                        Text(stringResource(R.string.browser_choose))
                    }
                }
            },
        ) { padding ->
            Box(Modifier.fillMaxSize().padding(padding)) {
                ListContent(browser.folders, R.string.browser_empty) { names ->
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(names) { name ->
                            ListItem(
                                headlineContent = { Text(name) },
                                leadingContent = { Icon(painterResource(R.drawable.ic_folder), null) },
                                modifier = Modifier.clickable { browser.openChild(name) },
                            )
                        }
                    }
                }
            }
        }
    }

    if (creating) {
        NewFolderDialog(
            onCreate = {
                browser.create(it)
                creating = false
            },
            onDismiss = { creating = false },
        )
    }
    browser.createError?.let {
        AlertDialog(
            onDismissRequest = browser::dismissError,
            text = { Text(it.text()) },
            confirmButton = {
                TextButton(browser::dismissError) { Text(stringResource(R.string.ok)) }
            },
        )
    }
}

@Composable
private fun NewFolderDialog(onCreate: (String) -> Unit, onDismiss: () -> Unit) {
    var name by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.new_folder)) },
        text = {
            OutlinedTextField(
                name,
                { name = it },
                label = { Text(stringResource(R.string.folder_name)) },
                singleLine = true,
            )
        },
        confirmButton = {
            TextButton({ onCreate(name) }, enabled = RemoteBrowser.isValidName(name)) {
                Text(stringResource(R.string.create))
            }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
