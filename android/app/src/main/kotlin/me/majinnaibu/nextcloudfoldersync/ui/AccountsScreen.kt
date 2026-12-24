package me.majinnaibu.nextcloudfoldersync.ui

import androidx.annotation.StringRes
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

/** [onAddAccount] gets the server to log in to again, or null for a new account. */
@Composable
fun AccountsScreen(
    onAddAccount: (server: String?) -> Unit,
    viewModel: AccountsViewModel = viewModel(factory = AppViewModelFactory),
) {
    LifecycleStartEffect(viewModel) {
        viewModel.refresh()
        onStopOrDispose {}
    }
    val state by viewModel.state.collectAsStateWithLifecycle()
    var removing by rememberSaveable { mutableStateOf<String?>(null) }

    Box(Modifier.fillMaxSize()) {
        ListContent(state, R.string.accounts_empty) { items ->
            // Room to scroll the last account out from under the button.
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                items(items, key = { it.account.id }) { item ->
                    AccountRow(
                        item,
                        onLogIn = { onAddAccount(item.account.serverUrl) },
                        onSetDefault = { viewModel.setDefault(item.account.id) },
                        onRemove = { removing = item.account.id },
                    )
                }
            }
        }
        ExtendedFloatingActionButton(
            text = { Text(stringResource(R.string.add_account)) },
            // Screen readers skip this button's text, so the icon carries the description.
            icon = { Icon(painterResource(R.drawable.ic_add), stringResource(R.string.add_account)) },
            onClick = { onAddAccount(null) },
            modifier = Modifier.align(Alignment.BottomEnd).padding(16.dp),
        )
    }

    removing?.let { id ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.remove_account_title)) },
            text = { Text(stringResource(R.string.remove_account_text, id)) },
            confirmButton = {
                TextButton({
                    viewModel.remove(id)
                    removing = null
                }) { Text(stringResource(R.string.remove)) }
            },
            dismissButton = {
                TextButton({ removing = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
}

@Composable
private fun AccountRow(
    item: AccountItem,
    onLogIn: () -> Unit,
    onSetDefault: () -> Unit,
    onRemove: () -> Unit,
) {
    val account = item.account
    var menuOpen by remember { mutableStateOf(false) }
    ListItem(
        overlineContent = if (account.isDefault) {
            { Text(stringResource(R.string.default_account)) }
        } else {
            null
        },
        headlineContent = { Text(account.label ?: account.username) },
        supportingContent = {
            Column {
                Text(account.serverUrl)
                val problem = item.connection in PROBLEMS
                Text(
                    stringResource(item.connection.label),
                    color = if (problem) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                )
                if (item.connection == Connection.LOGIN_NEEDED) {
                    TextButton(onLogIn, contentPadding = PaddingValues()) {
                        Text(stringResource(R.string.log_in_again))
                    }
                }
            }
        },
        trailingContent = {
            IconButton({ menuOpen = true }) {
                Icon(painterResource(R.drawable.ic_more), stringResource(R.string.more_actions))
            }
            DropdownMenu(menuOpen, { menuOpen = false }) {
                if (!account.isDefault) {
                    DropdownMenuItem(
                        { Text(stringResource(R.string.set_default)) },
                        onClick = {
                            menuOpen = false
                            onSetDefault()
                        },
                    )
                }
                DropdownMenuItem(
                    { Text(stringResource(R.string.remove)) },
                    onClick = {
                        menuOpen = false
                        onRemove()
                    },
                )
            }
        },
    )
}

private val PROBLEMS =
    setOf(Connection.OFFLINE, Connection.LOGIN_NEEDED, Connection.MAINTENANCE, Connection.ERROR)

private val Connection.label: Int
    @StringRes get() = when (this) {
        Connection.CHECKING -> R.string.connection_checking
        Connection.CONNECTED -> R.string.connection_connected
        Connection.MAINTENANCE -> R.string.connection_maintenance
        Connection.OFFLINE -> R.string.connection_offline
        Connection.LOGIN_NEEDED -> R.string.connection_login_needed
        Connection.ERROR -> R.string.connection_error
    }
